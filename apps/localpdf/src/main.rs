//! LocalPDF desktop app.
//!
//! Usage: `localpdf [options] [files…]` (`-h` / `--help` prints a short version of this, [`USAGE`]).
//! `--create-images [images…]` stages the images in one PDF and asks for the page DPI.
//!
//! View options (applied after the files open; also the seed of the UI control channel):
//! `--page N  --zoom 150  --layout single|continuous|two-up|two-page  --continuous on|off  --panel comments|bookmarks|pages|fields|layers|attachments|none
//!  --theme light|dark|system  --language auto|<code>  --mode all|read|edit|convert|sign  --tool <catalogue id>  --left open|closed
//!  --organize on  --fields on  --dialog properties|shortcuts|about  --palette <query>  --home on
//!  --cover on|off  --default-layout single|continuous|two-up|two-page  --default-continuous on|off  --default-zoom fit-width|fit-page|<percent>  --always-default-view on|off
//!  --page-gaps on|off  --default-page-gaps on|off
//!  --combine-view grid|list  --combine-zoom 60..200`
//!
//! `--new-window` opens a window of its own. Without it, on Windows, a launch that only names files
//! hands them to the LocalPDF already running, where they open as tabs (`single_instance`).
//!
//! `--control <file>` enables the UI control channel (off by default): the app listens on a random
//! loopback port and writes `{"port", "token", "pid"}` to `<file>` (owner-only permissions). The
//! app doesn't start if it can't.
//! Agents then drive it with `localpdf-cli ui --control <file> <method> …`.

// Release builds on Windows are GUI-subsystem programs, so launching the app doesn't open a console
// window next to it (#57). `--version` and diagnostics then go nowhere when started from a terminal
// (std ignores the missing console handles, so nothing fails); debug builds keep the console.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::cell::Cell;
use std::process::ExitCode;
use std::rc::Rc;

use craft_platform::graphics::{FailureText, Launch, OpenGlProbe};
use localpdf_ui_egui::LocalPDFApp;

#[cfg(target_os = "macos")]
mod apple_events;
mod compositor_gpu;
mod decorations;
mod language;
mod logging;
#[cfg(target_os = "windows")]
mod motion;
mod reopen;
mod settings;
mod single_instance;
mod text_scale;
#[cfg(test)]
#[path = "windows_manifest.rs"]
mod windows_manifest;

/// Freedesktop app id: the `.desktop` file name and the hicolor icon name.
const APP_ID: &str = "com.local.localpdf";

/// The app icon (assets/app-icon/README.md). macOS gets the version on Apple's icon grid, with a
/// transparent margin; Windows and Linux get the full-bleed tile.
#[cfg(target_os = "macos")]
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app-icon/localpdf-1024.png");
#[cfg(not(target_os = "macos"))]
const APP_ICON_PNG: &[u8] = include_bytes!("../../../assets/app-icon/hicolor/256x256/apps/com.local.localpdf.png");

/// What `-h` / `--help` prints (#4076): a hint, not the full option list (that is this file's
/// doc comment and the README). Scripts want `localpdf-cli`, which never opens a window.
const USAGE: &str = "\
Usage: localpdf [options] [files…]

Opens the files in the Local PDF desktop app.

Options:
  --new-window                open a window of its own instead of passing the files to a running Local PDF
  --create-images [images…]   put the images in one PDF and ask for the page DPI
  --control <file>            enable the UI control channel (localpdf-cli ui --control <file> …)
  --page N, --zoom 150, --layout continuous, --theme dark, …
                              view settings applied once the files are open
  -h, --help                  print this and exit
  --version                   print the version and exit

To inspect, convert or edit PDFs from a script, use localpdf-cli (localpdf-cli --help).";

/// Print `text` for `--help` and `--version`. `println!` would panic on a full or closed
/// standard output; this exits normally instead.
fn print_and_exit(text: &str) -> ExitCode {
    use std::io::Write;
    let _ = writeln!(std::io::stdout().lock(), "{text}");
    ExitCode::SUCCESS
}

/// The view option that `flag` sets, with the argument after it as its value; `None` when the app has no such option.
/// Dashes alone (`--`) name none: they and the argument after them set nothing, which the log says once the app is open.
fn view_option(flag: &str, args: &mut impl Iterator<Item = String>) -> Option<(String, String)> {
    let name = flag.trim_start_matches("--");
    (name.is_empty() || localpdf_ui_egui::OPTIONS.contains(&name)).then(|| (name.to_string(), args.next().unwrap_or_default()))
}

/// Turn down an option the app doesn't know, before anything with an effect: taken for a view option, it would swallow
/// the argument after it and open a window. Only its name is said, never what is stuck to it (`--opton=secret`).
fn refuse_option(flag: &str) -> ExitCode {
    let name = craft_mcp::control_auth::option_name(flag);
    // Not `eprintln!`, which panics on a broken pipe.
    let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("localpdf: unknown option {name} (localpdf --help lists them)\n"));
    ExitCode::from(2)
}

/// The app was called PrintCraft before; settings saved then are under this key.
const LEGACY_STORAGE_KEY: &str = "printcraft";

/// The preferences folder (`app.ron`, docs/development.md). It is the folder of `LOCALPDF_CONFIG_DIR`
/// when that is set, and in portable mode `LocalPDFData` beside the executable (#157). XDG desktops use the configuration base;
/// other platforms retain eframe's LocalPDF folder. Logs and recovery stay in the data folder.
fn settings_dir() -> Option<std::path::PathBuf> {
    let legacy = eframe::storage_dir("LocalPDF");
    match settings::directory(
        cfg!(all(unix, not(target_os = "macos"))),
        localpdf_ui_egui::portable::data_dir(),
        legacy.clone(),
        std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from),
        std::env::home_dir(),
    ) {
        Ok(dir) => dir,
        Err(e) => {
            log::warn!("could not migrate preferences to the XDG configuration folder; using the original location: {e}");
            legacy
        }
    }
}

/// Move the settings and crash-recovery folders of the app's former name, PrintCraft, to the new
/// name once, so an upgrade keeps recent files, preferences and unsaved work. Best effort: a
/// folder is left alone when the new one already exists or the move fails. A portable copy, or one with
/// `LOCALPDF_CONFIG_DIR`, leaves the per-user folders alone.
fn migrate_legacy_folders() {
    if localpdf_ui_egui::portable::data_dir().is_some() {
        return;
    }
    let mut moves = vec![(eframe::storage_dir("PrintCraft"), eframe::storage_dir("LocalPDF"))];
    // Recovery lives in the settings folder except on Windows, where it is under %LOCALAPPDATA%.
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
        moves.push((local.as_ref().map(|d| d.join("PrintCraft")), local.map(|d| d.join("LocalPDF"))));
    }
    for (old, new) in moves {
        let (Some(old), Some(new)) = (old, new) else { continue };
        if !old.is_dir() || new.exists() {
            continue;
        }
        if let Some(parent) = new.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::rename(&old, &new) {
            Ok(()) => log::info!("moved {} to {}", old.display(), new.display()),
            Err(e) => log::warn!("moving {} to {}: {e}", old.display(), new.display()),
        }
    }
}

/// Desktop launchers (GNOME Files, KDE Dolphin…) only recognise an app as the default handler for a
/// mime type if its `Exec` takes URIs (`%u`/`%U`), not just paths (`%F`); the packaged `.desktop`
/// file uses `%U` accordingly (packaging/linux/com.local.localpdf.desktop). Decode a local
/// `file://` argument (`file:///path` or `file://localhost/path`) to a plain path here so the rest
/// of the app, which only ever opens paths, is unaffected. Other schemes (`http://`, `mailto:`…),
/// URIs naming another host, and plain paths pass through untouched.
fn path_from_arg(arg: String) -> String {
    let Some(rest) = arg.strip_prefix("file://") else { return arg };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return arg;
    }
    // `file:///C:/x.pdf` on Windows names `C:/x.pdf`. `rest` starts with the one-byte '/', so
    // byte 1 is a char boundary.
    let rest = if cfg!(windows) && rest.as_bytes().get(2) == Some(&b':') { &rest[1..] } else { rest };
    let mut out = Vec::with_capacity(rest.len());
    let mut bytes = rest.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = bytes.clone().take(2).collect::<Vec<u8>>();
            if let Some(byte) = std::str::from_utf8(&hex).ok().filter(|h| h.len() == 2).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                bytes.nth(1);
                continue;
            }
        }
        out.push(b);
    }
    String::from_utf8(out).unwrap_or(arg)
}

/// Some programs start the PDF reader with the path unquoted (`localpdf.exe P:\Docs\01 Contract.PDF`),
/// so a path with spaces arrives split into several arguments (Acrobat accepts this). When an
/// argument names no file but it and the ones after it, joined with one space, do, rejoin them
/// (the longest such run). Anything else is kept as given. Runs of several spaces can't be recovered: the split has lost them.
fn rejoin_split_paths(args: Vec<String>, exists: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while let Some(first) = args.get(i) {
        if exists(first) {
            out.push(first.clone());
            i += 1;
            continue;
        }
        // The longest run starting here that names a file; capped so a long list stays cheap.
        let end = (i + 2..=args.len().min(i + 32)).rev().find(|&j| args.get(i..j).is_some_and(|run| exists(&run.join(" "))));
        match end.and_then(|j| Some((j, args.get(i..j)?.join(" ")))) {
            Some((j, joined)) => {
                out.push(joined);
                i = j;
            }
            None => {
                out.push(first.clone());
                i += 1;
            }
        }
    }
    out
}

/// The data folder: the logs, and the record of the window's graphics.
fn data_dir() -> Option<std::path::PathBuf> {
    localpdf_ui_egui::portable::data_dir().map(std::path::Path::to_path_buf).or_else(|| eframe::storage_dir("LocalPDF"))
}

fn main() -> ExitCode {
    // First of all. Windows: `Launch` may start a copy of this program just to see whether the OpenGL driver loads; in
    // that copy this ends the process. Whatever came before would run in the copy too: the update helper's arguments, the
    // log, the move of the old folders, and the hand-over of files to the window already open.
    let opengl = craft_platform::graphics::answer_opengl_probe();

    // Windows: the update helper is a copy of this program started with `--finish-update`.
    #[cfg(windows)]
    if let Some(result) = craft_update::self_update::finish(&craft_update::suite::LOCALPDF, &std::env::args_os().skip(1).collect::<Vec<_>>()) {
        std::process::exit(i32::from(result.is_err()));
    }
    // Before the rest, so the panic hook and every start-up warning are recorded (`logging`).
    let logger = logging::install();
    // Last-resort guard (AGENTS.md §4): commands, edits, opens and saves catch panics and report
    // them; this hook logs every panic, caught or not, with a backtrace when RUST_BACKTRACE is set.
    std::panic::set_hook(Box::new(|info| {
        let trace = std::backtrace::Backtrace::capture();
        let report = if trace.status() == std::backtrace::BacktraceStatus::Captured {
            format!("internal error: {info}\n{trace}")
        } else {
            format!("internal error: {info}")
        };
        // Standard error and the log file; standard error alone when RUST_LOG turned errors off.
        if log::log_enabled!(log::Level::Error) {
            log::error!("{report}");
        } else {
            // `eprintln!` panics on a broken stderr pipe, and a panic inside the panic hook aborts.
            let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("localpdf: {report}\n"));
        }
    }));
    let mut files = Vec::new();
    let mut options: Vec<(String, String)> = Vec::new();
    let mut control_file: Option<String> = None;
    let mut create_images = false;
    let mut new_window = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--version" => return print_and_exit(&format!("localpdf {}", localpdf_engine::build_info::version())),
            // Before any window or log file, so a scripted call returns (#4076).
            "-h" | "--help" => return print_and_exit(USAGE),
            "--control" => control_file = args.next(),
            "--create-images" => create_images = true,
            "--new-window" => new_window = true,
            flag if flag.starts_with("--") => {
                let Some(option) = view_option(flag, &mut args) else { return refuse_option(flag) };
                options.push(option);
            }
            _ => files.push(path_from_arg(a)),
        }
    }
    let files = rejoin_split_paths(files, |p| std::path::Path::new(p).is_file());
    let integrated = cfg!(target_os = "macos");
    // GNOME on Wayland leaves the window frame to the app (src/decorations.rs).
    let window_controls = if cfg!(any(target_os = "macos", target_os = "windows")) { None } else { decorations::app_drawn() };
    migrate_legacy_folders();
    // The log file stays in the data folder; opened after the arguments (so `--version` leaves
    // no file behind) and after the PrintCraft migration (which a fresh folder would block).
    // Records logged until now are written to it first.
    if let (Some(logger), Some(dir)) = (logger, data_dir()) {
        match logger.attach_dir(&dir.join("logs")) {
            Ok(path) => log::info!("Local PDF {}, log file {}", localpdf_engine::build_info::version(), path.display()),
            // Standard error only by now (`attach_dir` gave up on the file); unlike `eprintln!`, never panics.
            Err(e) => log::warn!("no log file: {e}"),
        }
    }
    // Windows, Linux and the BSDs: a launch that only names files (an Outlook attachment, an
    // Explorer double-click, a file manager or `xdg-open`) hands them to the LocalPDF already
    // running and exits (#282, #317, #1726). Any option means the caller wants this launch's own
    // window.
    let may_hand_off = !new_window && !files.is_empty() && options.is_empty() && control_file.is_none() && !create_images;
    // Absolute for this instance too: links relative to a document resolve against its folder,
    // never the working directory.
    let files = single_instance::absolute(&files);
    let instance = match single_instance::claim(&files, may_hand_off) {
        single_instance::Claim::HandedOff => return ExitCode::SUCCESS,
        single_instance::Claim::Primary(server) => Some(server),
        single_instance::Claim::Alone => None,
    };
    let choice = renderer_choice(std::env::var("PDFCRAFT_RENDERER").ok().as_deref());
    let request = Request { files, options, control_file, create_images, integrated, window_controls };
    // Finder, Open With and the Dock deliver files as Apple events, not arguments; catch the one
    // that launched us as well as later ones. Lives until the event loop returns.
    #[cfg(target_os = "macos")]
    let apple_events = apple_events::AppleEvents::install();
    // Set once the app is created, which is after the renderer has started.
    let started = Rc::new(Cell::new(false));
    let first = if choice == RendererChoice::Gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu };
    // Asked for here alone: off Windows it can make the folder and copy the settings there, which no test may do.
    let settings = settings_dir();
    let options = native_options(settings.as_deref(), request.integrated, request.window_controls.is_some(), first);
    let creator = app_creator(
        request.clone(),
        Rc::clone(&started),
        instance.as_ref(),
        #[cfg(target_os = "macos")]
        &apple_events,
    );
    if cfg!(windows) && first == eframe::Renderer::Wgpu {
        // Said before there is an app to say it: in its language.
        localpdf_ui_egui::i18n::set_current(language::before_the_window(settings.as_deref(), &request.options));
        return graphics(opengl, request.control_file.is_some(), data_dir().as_deref())
            .last_start("OpenGL without wgpu", |last| {
                glow_comes_last(choice, last.opengl_refused).then(|| {
                    log::error!("wgpu found nothing to draw with: {}. Starting with eframe's OpenGL instead.", last.error);
                    let window = (request.integrated, request.window_controls.is_some());
                    eframe::run_native("Local PDF", native_options(settings.as_deref(), window.0, window.1, eframe::Renderer::Glow), last.creator)
                })
            })
            .run_to_exit_code(options, creator);
    }
    let result = eframe::run_native("Local PDF", options, creator);
    let result = match result {
        // Only a renderer that couldn't start: without a window or display at all, OpenGL can't
        // help either, and winit's own error says more.
        Err(e @ eframe::Error::Wgpu(_)) if retry_with_gl(choice, started.get()) => {
            // Old or unusual GPUs and drivers (#461, #435, #392) can't give wgpu a device; OpenGL
            // usually still works there, so that's better than quitting.
            log::error!("the GPU renderer (wgpu) didn't start: {e}. Starting with OpenGL instead; set PDFCRAFT_RENDERER=gl to skip wgpu.");
            eframe::run_native(
                "Local PDF",
                native_options(settings.as_deref(), request.integrated, request.window_controls.is_some(), eframe::Renderer::Glow),
                app_creator(
                    request,
                    started,
                    instance.as_ref(),
                    #[cfg(target_os = "macos")]
                    &apple_events,
                ),
            )
        }
        other => other,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            // Not `eprintln!`, which panics on a broken pipe.
            let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("Error: {e}\n"));
            ExitCode::FAILURE
        }
    }
}

/// How the window opens on Windows with wgpu (`craft_platform::graphics`): never Vulkan, OpenGL only where DirectX 12 has
/// no usable GPU and its driver loads in a copy of the app, and a second start when the first finds no graphics: after a GPU
/// that fails with DirectX 12, what else there is (OpenGL, another GPU, the CPU), without the adapter that failed, in the
/// order of [`pick_adapter`]. After both, eframe's own OpenGL renderer ([`glow_comes_last`]).
///
/// When nothing opens, a message says so in the current language, unless a program drives the app (`automated`). The
/// record of the start goes to `graphics.log` in `data`.
fn graphics(opengl: OpenGlProbe, automated: bool, data: Option<&std::path::Path>) -> Launch {
    // A relative folder (no profile in the environment) would leave the file wherever the app was started from.
    let record = data.filter(|dir| dir.is_absolute()).map(|dir| dir.join("graphics.log"));
    let text = FailureText::default().translated(|source| localpdf_ui_egui::i18n::t(source).to_owned());
    Launch::new("Local PDF").probe_opengl(opengl).automated(automated).record_in(record).failure_text(text)
}

/// Which renderer to start with, from `PDFCRAFT_RENDERER`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RendererChoice {
    /// wgpu (unset, or anything unrecognised). If it can't start: on Windows, what [`graphics`] tries; elsewhere,
    /// eframe's own OpenGL renderer.
    Auto,
    /// wgpu only (`wgpu`). Off Windows a failure is reported, not worked around; on Windows there is still the second start
    /// of [`graphics`], which is wgpu's too, but not eframe's OpenGL after it.
    Wgpu,
    /// eframe's own OpenGL renderer only (`gl`, `opengl` or `glow`): for drivers where wgpu starts but misbehaves.
    Gl,
}

fn renderer_choice(value: Option<&str>) -> RendererChoice {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("wgpu") => RendererChoice::Wgpu,
        Some("gl" | "opengl" | "glow") => RendererChoice::Gl,
        _ => RendererChoice::Auto,
    }
}

/// Whether a failed run should be retried with OpenGL (not on Windows, where [`graphics`] has a second start of its own):
/// only when wgpu was tried first by choice of nobody, and it failed before the app was created (so while starting the
/// renderer, not later).
fn retry_with_gl(choice: RendererChoice, app_started: bool) -> bool {
    choice == RendererChoice::Auto && !app_started
}

/// Whether eframe's own OpenGL renderer is tried on Windows when no start of [`graphics`] opened the window: old GPUs and
/// drivers that give wgpu no device often still draw that way (#519, #461, #435, #392). Not for who asked for wgpu, and
/// never with a driver that ended the copy of the app that tried it (`opengl_refused`): it would end this one too.
/// (`WGPU_BACKEND` rules it out before this: `Launch` then makes no other start.)
fn glow_comes_last(choice: RendererChoice, opengl_refused: bool) -> bool {
    choice == RendererChoice::Auto && !opengl_refused
}

/// The window and renderer settings for one run, with the preferences kept in the folder `settings`.
fn native_options(settings: Option<&std::path::Path>, integrated: bool, app_frame: bool, renderer: eframe::Renderer) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Local PDF")
        .with_inner_size([1440.0, 920.0])
        .with_min_inner_size([820.0, 520.0])
        .with_drag_and_drop(true)
        // Wayland app id: matches packaging/linux/com.local.localpdf.desktop.
        .with_app_id(APP_ID);
    // Dock, taskbar, Alt-Tab and launcher icon when running unbundled.
    match eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => log::warn!("app icon: {e}"),
    }
    if integrated {
        viewport = viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false);
    }
    if app_frame {
        // The tab strip is the title bar (localpdf_ui_egui::window_controls).
        viewport = viewport.with_decorations(false);
    }
    let persistence_path = settings.map(|d| d.join("app.ron"));
    // Set explicitly, so the renderer never depends on which one eframe defaults to.
    let mut native = eframe::NativeOptions { viewport, persistence_path, renderer, ..Default::default() };
    // LocalPDF installs its own last-resort system face (`PDFCRAFT_SYSTEM_FONTS`); eframe's
    // provider would read every installed face, including proprietary ones, into every UI pass.
    native.system_font_fallback = false;
    if renderer == eframe::Renderer::Wgpu {
        configure_gpu(&mut native);
    }
    native
}

/// What the command line asked for, kept so a second run (with OpenGL) can start the same way.
#[derive(Clone)]
struct Request {
    files: Vec<String>,
    options: Vec<(String, String)>,
    control_file: Option<String>,
    create_images: bool,
    integrated: bool,
    /// The window buttons the app draws, when the desktop leaves the frame to it.
    window_controls: Option<localpdf_ui_egui::window_controls::Layout>,
}

/// Whether the window is a native Wayland one (not X11 or XWayland).
#[cfg(all(unix, not(target_os = "macos")))]
fn native_wayland(cc: &eframe::CreationContext<'_>) -> bool {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    cc.display_handle().is_ok_and(|handle| matches!(handle.as_raw(), RawDisplayHandle::Wayland(_)))
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn native_wayland(_: &eframe::CreationContext<'_>) -> bool {
    false
}

fn app_creator<'a>(
    request: Request,
    started: Rc<Cell<bool>>,
    instance: Option<&'a single_instance::Server>,
    #[cfg(target_os = "macos")] apple_events: &'a apple_events::AppleEvents,
) -> eframe::AppCreator<'a> {
    let Request { files, options, control_file, create_images, integrated, window_controls } = request;
    Box::new(move |cc| {
        started.set(true);
        let mut app = LocalPDFApp::new();
        // The window is the person's: their clipboard, printers, file dialogs, certificates, AI connection and updates
        // (an app built by a test has none of them).
        app.use_system();
        // First start (or settings from before Units existed): the region's unit.
        app.units = localpdf_ui_egui::units::Unit::system();
        // Linux: the desktop's light/dark choice, which winit does not report.
        craft_desktop_theme::follow(&cc.egui_ctx);
        // The system's reopen-windows choice (macOS) starts the preference; a saved choice replaces it.
        app.reopen_last_session = reopen::system_default();
        if let Some(json) = cc.storage.and_then(|s| s.get_string("localpdf").or_else(|| s.get_string(LEGACY_STORAGE_KEY))) {
            app.restore(&json);
        }
        app.window_state = localpdf_ui_egui::window_state::WindowState::started_with(cc.storage);
        app.integrated_titlebar = integrated;
        app.window_controls = window_controls;
        app.system_text_scale = text_scale::system();
        // Windows' Animation effects setting, which Preferences ▸ Animation effects follows unless
        // it is set to On or Off.
        #[cfg(target_os = "windows")]
        {
            app.motion.source = Some(motion::source());
        }
        #[cfg(target_os = "macos")]
        {
            app.os_events = Some(apple_events.connect(&cc.egui_ctx));
            // The native menu bar. Its Quit (⌘Q) closes the window rather than ending the process as
            // winit's does (#1136), so `guard_quit` asks about unsaved changes, as for the close
            // button.
            if !app.install_native_menu(&cc.egui_ctx) {
                log::warn!("couldn't install the macOS menu bar; the menus stay in the window");
            }
        }
        if let Some(server) = instance {
            app.os_events = Some(server.connect(&cc.egui_ctx, native_wayland(cc)));
        }
        if let Some(file) = &control_file {
            let client = app.attach_control(&cc.egui_ctx);
            open_control_channel(file, localpdf_ui_egui::control::serve(client))?;
        }
        // Autosave unsaved changes; offer to recover documents a crashed session left behind.
        if let Some(dir) = localpdf_ui_egui::RecoveryStore::default_dir() {
            app.enable_recovery(localpdf_ui_egui::RecoveryStore::new(dir));
        }
        if let Some(state) = &cc.wgpu_render_state {
            let adapter = state.adapter.get_info();
            let max_texture_dimension_2d = state.device.limits().max_texture_dimension_2d;
            log::info!(
                "renderer: wgpu; adapter: {} ({:?}, {:?}); max_texture_dimension_2d: {max_texture_dimension_2d}",
                adapter.name,
                adapter.device_type,
                adapter.backend
            );
            notify_software_renderer(&mut app, adapter.device_type);
        } else {
            log::info!("renderer: OpenGL (glow)");
        }
        // A portable marker whose data folder can't be written (#157): say where settings went.
        if let Some(w) = &localpdf_ui_egui::portable::current().unwritable {
            app.notify_fmt(
                "Portable mode is off: {folder} can't be written ({error}). Settings are kept in your user folder instead.",
                &[("folder", &w.folder.display().to_string()), ("error", &w.error)],
            );
        }
        if create_images {
            if let Err(e) = app.begin_image_import_paths(&files) {
                app.notify(e);
            }
        } else {
            // With the preference on, last session's files come back first; files named on
            // the command line open after them, in front (#442).
            app.reopen_last_files(&files);
            for f in files {
                app.open_path(&f);
            }
        }
        for (k, v) in options {
            if let Err(e) = app.set_option(&k, &v) {
                log::warn!("--{k} {v}: {e}");
            }
        }
        Ok(Box::new(app))
    })
}

/// Tell the user when wgpu draws on the processor (WARP on Windows, llvmpipe on Linux) rather than
/// a GPU, which makes everything slower. egui-wgpu only logs it, so the reporter of #519 had to find
/// it in localpdf.log. The OpenGL fallback isn't covered: glow only reports its renderer through
/// `unsafe` calls.
fn notify_software_renderer(app: &mut LocalPDFApp, device_type: eframe::wgpu::DeviceType) {
    if device_type == eframe::wgpu::DeviceType::Cpu {
        app.notify_tr("Local PDF is drawing without a graphics processor, so it may be slow. Updating the graphics driver may help.");
    }
}

/// Publish a started control channel in `file`.
///
/// A failure stops the app. `--control` was asked for, so carrying on without it would leave a
/// script driving nothing, and the file that couldn't be replaced may be another user's, planted
/// at a shared path such as `/tmp/pc.json` to receive the commands. This runs before any document
/// opens, so nothing is lost.
fn open_control_channel(file: &str, endpoint: std::io::Result<localpdf_ui_egui::control::Endpoint>) -> Result<(), String> {
    match endpoint.and_then(|ep| write_control_file(file, ep.port, &ep.token).map(|()| ep.port)) {
        // Never the token (AGENTS.md §3): it stays in the owner-only file.
        Ok(port) => {
            log::info!("UI control channel on 127.0.0.1:{port} (connection details in {file})");
            Ok(())
        }
        Err(e) => {
            let message = format!("--control {file}: {e}. Use a control file in a folder only you can write, such as ~/.localpdf-control.json");
            log::error!("{message}");
            Err(message)
        }
    }
}

/// Write the control endpoint so that only the current user can read the token.
///
/// The JSON goes to a new file next to `path`, created fresh (owner-only on Unix), which then
/// replaces `path`. Opening `path` itself would follow a link planted there and truncate whatever
/// it points at; a rename replaces the link and leaves its target alone. A reader polling for the
/// file also never sees it half-written.
fn write_control_file(path: &str, port: u16, token: &str) -> std::io::Result<()> {
    use std::io::{ErrorKind, Write};
    let json = serde_json::json!({ "port": port, "token": token, "pid": std::process::id() }).to_string();
    let path = std::path::Path::new(path);
    let name = path.file_name().ok_or_else(|| std::io::Error::new(ErrorKind::InvalidInput, "not a file name"))?;
    // Unpredictable suffixes, so the name can't be planted in advance. `RandomState` is keyed from
    // the operating system's random source.
    let random = std::hash::RandomState::new();
    for i in 0..16u32 {
        let mut staged = std::ffi::OsString::from(".");
        staged.push(name);
        staged.push(format!(".{:016x}.tmp", std::hash::BuildHasher::hash_one(&random, i)));
        let staged = path.with_file_name(staged);
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let file = match opts.open(&staged) {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            // Windows refuses `create_new` on a folder with "access denied"; the name is taken all
            // the same. A folder we can't write to, with nothing at the name, still fails here.
            Err(e) if e.kind() == ErrorKind::PermissionDenied && staged.symlink_metadata().is_ok() => continue,
            Err(e) => return Err(e),
        };
        // The block closes the file before it is renamed.
        let written = {
            let mut file = file;
            file.write_all(json.as_bytes())
        };
        let done = written.and_then(|()| std::fs::rename(&staged, path));
        if done.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        return done;
    }
    Err(std::io::Error::new(ErrorKind::AlreadyExists, "no free name for the control file's temporary copy"))
}

/// How wgpu finds a GPU. Each choice yields to its wgpu environment variable.
///
/// - Draw on the integrated GPU unless `WGPU_POWER_PREF` says otherwise. A PDF viewer has no use
///   for a discrete GPU, and on hybrid-graphics laptops (NVIDIA Optimus) the discrete one can lose
///   or corrupt its memory across suspend and screen lock, leaving the window illegible (issue #8).
///   It also saves battery. Machines with one GPU are unaffected.
/// - Draw on a GPU that a monitor is plugged into. Drawing on another one means every frame is
///   handed to the GPU that drives the display, and that path fails: on a desktop whose monitors
///   all hang off the discrete GPU, the integrated one leaves the window black under Wayland
///   compositors on NVIDIA, and on Windows an AMD Ryzen integrated GPU takes the display driver
///   down with it, blacking out every monitor for minutes (issue #378). When several GPUs drive a
///   display, the one driving the display the user most likely looks at wins: a built-in panel on
///   Linux (a hybrid laptop, issue #8), the primary display on Windows. Without either (a Linux
///   desktop with a monitor on each GPU, issue #445) the discrete one wins, as the integrated one
///   may fail to present there. Where the system doesn't say which GPU drives a display (macOS,
///   containers, remote sessions) the power preference alone decides. On Windows a DirectX 12 GPU
///   without a monitor, where another has one, comes after everything else, OpenGL and the CPU
///   included: it is what is left to pick when the GPU of the monitors has just failed.
/// - Under Wayland, the GPU the compositor draws with comes before all of that: the compositor
///   says which one it is ([`compositor_gpu::compositor_gpu`]), and frames from another GPU may
///   never reach the screen, even from the GPU behind the built-in panel when the compositor runs
///   on the discrete one.
/// - Which backends those GPUs are looked for on is not decided here: on Windows [`graphics`] does it
///   (no Vulkan driver is ever loaded unless `WGPU_BACKEND` asks for it, issue #37), and may leave
///   OpenGL alone, so the choice among GPUs has to do with whatever is listed.
/// - On Windows, Direct3D 12 presents through a DirectComposition visual rather than a swap chain
///   on the window itself, unless `WGPU_DX12_PRESENTATION_SYSTEM` says otherwise. While the window
///   is being resized, Windows stretched the window's swap chain, still at the old size, to the
///   new one, so the text shimmered and the left panel's width bounced for as long as the drag
///   lasted (issue #2738). A visual's last frame is shown at its own size instead.
fn configure_gpu(native: &mut eframe::NativeOptions) {
    let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut native.wgpu_options.wgpu_setup else { return };
    // Nothing draws or dispatches indirectly, so wgpu's check of indirect arguments only costs a
    // compute shader when the device is created, one that Metal can't compile on an Intel Iris
    // Pro: the device is lost and the window falls back to OpenGL. `WGPU_VALIDATION_INDIRECT_CALL=1`
    // turns the check back on.
    setup.instance_descriptor.flags = setup.instance_descriptor.flags.difference(eframe::wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL).with_env();
    // egui-wgpu requests only 8192 pixels even when the adapter can render larger surfaces.
    // A restored 3440-point window at 250% DPI requests 8600 pixels and otherwise panics in
    // Surface::configure before the app starts. Keep the renderer's other compatible requirements,
    // but enable the adapter's actual 2D texture extent (also for smaller/downlevel adapters).
    let device_descriptor = std::sync::Arc::clone(&setup.device_descriptor);
    setup.device_descriptor = std::sync::Arc::new(move |adapter| {
        let mut descriptor = device_descriptor(adapter);
        descriptor.required_limits = surface_texture_limits(descriptor.required_limits, &adapter.limits());
        descriptor
    });
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        setup.power_preference = eframe::wgpu::PowerPreference::LowPower;
        let displays = display_gpus();
        let compositor = compositor_gpu::compositor_gpu();
        if !displays.is_empty() || compositor.is_some() {
            let first = std::sync::OnceLock::new();
            setup.native_adapter_selector = Some(std::sync::Arc::new(move |adapters, surface| {
                let listed = |a: &eframe::wgpu::Adapter| {
                    let info = a.get_info();
                    let dx12 = info.backend == eframe::wgpu::Backend::Dx12;
                    Listed { pci: (info.vendor, info.device), kind: kind_of(&info.name, info.device_type), dx12 }
                };
                let usable: Vec<&eframe::wgpu::Adapter> = adapters.iter().filter(|a| surface.is_none_or(|s| a.is_surface_supported(s))).collect();
                let all: Vec<Listed> = adapters.iter().map(listed).collect();
                let infos: Vec<Listed> = usable.iter().map(|a| listed(a)).collect();
                let picked = pick_in_start(&first, &all, &infos, &displays, compositor).and_then(|i| usable.get(i)).map(|a| (*a).clone());
                match &picked {
                    // Which GPU draws is the first question when a window stays black (#8, #378, #445).
                    Some(a) => {
                        let info = a.get_info();
                        log::info!("drawing on {} ({:?}, {:?})", info.name, info.device_type, info.backend);
                    }
                    None => log::warn!("no GPU can draw to this window; {} were considered", usable.len()),
                }
                picked.ok_or_else(|| "no GPU can draw to this window".to_string())
            }));
        }
    }
    if cfg!(target_os = "windows") {
        setup.instance_descriptor.backend_options.dx12.presentation_system = dx12_presentation(eframe::wgpu::Dx12SwapchainKind::from_env());
    }
}

/// How Direct3D 12 presents on Windows: through a DirectComposition visual (issue #2738), unless
/// `WGPU_DX12_PRESENTATION_SYSTEM` asked for something else (`asked`).
fn dx12_presentation(asked: Option<eframe::wgpu::Dx12SwapchainKind>) -> eframe::wgpu::Dx12SwapchainKind {
    asked.unwrap_or(eframe::wgpu::Dx12SwapchainKind::DxgiFromVisual)
}

/// Surface textures must fit the device's enabled limits, not just the physical GPU's limits.
/// Clamp egui-wgpu's backend-specific requirements before enabling the adapter's full 2D extent.
fn surface_texture_limits(mut required: eframe::wgpu::Limits, supported: &eframe::wgpu::Limits) -> eframe::wgpu::Limits {
    required = required.or_worse_values_from(supported);
    required.max_texture_dimension_2d = supported.max_texture_dimension_2d;
    required
}

/// A GPU with a connected monitor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DisplayGpu {
    /// PCI `(vendor, device)` ids.
    pci: (u32, u32),
    /// Whether it drives the display the user most likely looks at: on Linux a built-in panel
    /// (`eDP`, `LVDS` or `DSI`), on Windows the primary display.
    primary: bool,
}

/// The GPUs with a connected monitor, as far as the system says: Linux reads the DRM connectors
/// in sysfs, Windows asks for the display devices attached to the desktop. Empty elsewhere.
fn display_gpus() -> Vec<DisplayGpu> {
    #[cfg(target_os = "linux")]
    {
        linux_display_gpus(std::path::Path::new("/sys/class/drm"))
    }
    #[cfg(target_os = "windows")]
    {
        windows_display_gpus()
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        Vec::new()
    }
}

/// Records one display of GPU `pci`; a GPU driving several displays is one entry.
#[cfg_attr(not(any(target_os = "linux", target_os = "windows")), allow(dead_code))]
fn add_display_gpu(gpus: &mut Vec<DisplayGpu>, pci: (u32, u32), primary: bool) {
    match gpus.iter_mut().find(|g| g.pci == pci) {
        Some(gpu) => gpu.primary |= primary,
        None => gpus.push(DisplayGpu { pci, primary }),
    }
}

/// The GPUs driving a display attached to the desktop, from `EnumDisplayDevices`. Each entry it
/// lists is one display device of an adapter (`\\.\DISPLAY1`, "NVIDIA GeForce RTX 3090"), with the
/// adapter's PCI ids in its device id (`PCI\VEN_10DE&DEV_2204&SUBSYS_40421458&REV_A1`); a GPU with
/// no monitor lists its devices as not attached. Issue #378: a Ryzen desktop with the monitors on
/// an NVIDIA card, where the integrated GPU would otherwise be chosen.
#[cfg(target_os = "windows")]
fn windows_display_gpus() -> Vec<DisplayGpu> {
    use winsafe::co::DISPLAY_DEVICE as Flags;
    let mut gpus: Vec<DisplayGpu> = Vec::new();
    // A machine has a handful of display devices; the cap only bounds a runaway enumeration.
    for device in winsafe::EnumDisplayDevices(None, None).take(256) {
        let device = match device {
            Ok(d) => d,
            // The enumeration ends with "no more items" or, from a driver, with any error.
            Err(e) => {
                log::debug!("display devices: {e}");
                break;
            }
        };
        if !device.StateFlags.has(Flags::ATTACHED_TO_DESKTOP) {
            continue;
        }
        let Some(pci) = pci_ids(&device.DeviceID()) else { continue };
        add_display_gpu(&mut gpus, pci, device.StateFlags.has(Flags::PRIMARY_DEVICE));
    }
    gpus
}

/// The PCI `(vendor, device)` ids in a Windows device id such as
/// `PCI\VEN_10DE&DEV_2204&SUBSYS_40421458&REV_A1`; `None` for any other kind of device.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn pci_ids(device_id: &str) -> Option<(u32, u32)> {
    let field = |key: &str| {
        device_id.split(['\\', '&']).find_map(|part| {
            let (name, hex) = part.split_at_checked(key.len())?;
            if name.eq_ignore_ascii_case(key) { u32::from_str_radix(hex, 16).ok() } else { None }
        })
    };
    Some((field("VEN_")?, field("DEV_")?))
}

/// Whether a DRM connector name (`eDP-1`, `LVDS-1`, `DSI-1`) is a laptop's built-in panel.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn is_internal_panel(connector: &str) -> bool {
    ["eDP", "LVDS", "DSI"].iter().any(|kind| connector.starts_with(kind))
}

/// The GPUs with a connected monitor, read from the DRM connectors under `drm` (`card1-DP-3/status`
/// is `connected`, `card1/device/{vendor,device}` hold `0x10de`).
#[cfg(target_os = "linux")]
fn linux_display_gpus(drm: &std::path::Path) -> Vec<DisplayGpu> {
    let read_hex = |p: std::path::PathBuf| -> Option<u32> {
        let s = std::fs::read_to_string(p).ok()?;
        u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok()
    };
    let mut gpus: Vec<DisplayGpu> = Vec::new();
    let Ok(entries) = std::fs::read_dir(drm) else { return gpus };
    // A machine has a handful of connectors; the cap only bounds a pathological sysfs.
    for entry in entries.flatten().take(256) {
        let name = entry.file_name();
        let Some((card, connector)) = name.to_str().and_then(|n| n.split_once('-')) else { continue };
        let connected = std::fs::read_to_string(entry.path().join("status")).is_ok_and(|s| s.trim() == "connected");
        if !connected {
            continue;
        }
        let device = drm.join(card).join("device");
        let (Some(v), Some(d)) = (read_hex(device.join("vendor")), read_hex(device.join("device"))) else { continue };
        add_display_gpu(&mut gpus, (v, d), is_internal_panel(connector));
    }
    gpus
}

/// What kind of adapter this is. Windows' own OpenGL draws on the processor and says it is something else.
fn kind_of(name: &str, said: eframe::wgpu::DeviceType) -> eframe::wgpu::DeviceType {
    let software = ["microsoft basic render", "gdi generic"].iter().any(|known| name.to_ascii_lowercase().contains(known));
    if software { eframe::wgpu::DeviceType::Cpu } else { said }
}

/// What [`pick_adapter`] looks at in an adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listed {
    /// PCI `(vendor, device)` ids. OpenGL knows no device.
    pci: (u32, u32),
    kind: eframe::wgpu::DeviceType,
    dx12: bool,
}

/// [`pick_adapter`] among the `usable` of the adapters of a start. `first` is what the first start drew with, kept here for
/// the second, whose list (`all`) comes without it when it failed with DirectX 12: that is how the second start is known.
fn pick_in_start(
    first: &std::sync::OnceLock<Listed>,
    all: &[Listed],
    usable: &[Listed],
    displays: &[DisplayGpu],
    compositor: Option<(u32, u32)>,
) -> Option<usize> {
    let one_failed = first.get().is_some_and(|first| first.dx12 && !all.contains(first));
    let picked = pick_adapter(usable, displays, compositor, one_failed);
    if let Some(picked) = picked.and_then(|i| usable.get(i)) {
        first.get_or_init(|| *picked);
    }
    picked
}

/// Index of the adapter to draw with: the GPU the Wayland compositor draws with (`compositor`, by
/// PCI ids) first, then one that drives a display. Among several of those, the one driving the
/// primary display (a hybrid laptop's panel, #8; the primary display on Windows, #378), or else,
/// with no primary display known (a Linux desktop with a monitor on each GPU, #445), the discrete
/// one. Otherwise the most frugal kind: integrated, discrete, other, virtual, software.
///
/// With `one_failed`, after all of them, a DirectX 12 GPU that drives no display while another does: drawing on it took the
/// display driver down (#378), and it is what the second start of [`graphics`] would find first once the GPU of the monitors
/// failed. In the first start it keeps its place: the GPU of the monitors may have no DirectX 12 at all, and the processor
/// is no better than a GPU nobody saw fail.
fn pick_adapter(adapters: &[Listed], displays: &[DisplayGpu], compositor: Option<(u32, u32)>, one_failed: bool) -> Option<usize> {
    use eframe::wgpu::DeviceType;
    let display = |pci: (u32, u32)| displays.iter().find(|g| g.pci == pci);
    let multi_gpu_desktop = displays.len() > 1 && !displays.iter().any(|g| g.primary);
    adapters
        .iter()
        .enumerate()
        .min_by_key(|(_, Listed { pci, kind, dx12 })| {
            let shown = display(*pci);
            let drives_display = shown.is_some();
            let drives_primary = shown.is_some_and(|g| g.primary);
            let rank = match kind {
                // On a desktop with monitors on both, the integrated GPU can accept the window and
                // still fail to present to it (#445).
                DeviceType::DiscreteGpu if drives_display && multi_gpu_desktop => 0,
                DeviceType::IntegratedGpu => 1,
                DeviceType::DiscreteGpu => 2,
                DeviceType::Other => 3,
                DeviceType::VirtualGpu => 4,
                DeviceType::Cpu => 5,
            };
            let stranded = one_failed && *dx12 && *kind != DeviceType::Cpu && !drives_display && !displays.is_empty();
            (compositor != Some(*pci), stranded, !drives_display, !drives_primary, rank)
        })
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    /// Dashes alone name no option: as ever, they and the argument after them set nothing, and the window opens.
    #[test]
    fn only_a_name_the_app_does_not_know_is_refused() {
        let read = |flag: &str| {
            let mut args = ["3".to_string(), "a.pdf".to_string()].into_iter();
            (super::view_option(flag, &mut args), args.next())
        };
        let set = |name: &str| (Some((name.to_string(), "3".to_string())), Some("a.pdf".to_string()));
        assert_eq!(read("--page"), set("page"));
        assert_eq!(read("--"), set(""));
        // Refused before the argument after it is taken.
        for unknown in ["--pgae", "--page=2", "--probe-opengl-driver"] {
            assert_eq!(read(unknown), (None, Some("3".to_string())), "{unknown}");
        }
    }

    /// The copy of the app that tries the OpenGL driver runs `main` down to this line, so nothing may come before it:
    /// not the update helper, a log, a look at the arguments or the hand-over to a running window.
    #[test]
    fn main_answers_the_opengl_probe_first() {
        assert_eq!(craft_platform::graphics::main_answers_first(include_str!("main.rs")), Ok(()));
    }

    /// The message of a window that never opens exists in every language of the interface, with its holes.
    #[test]
    fn the_message_of_a_window_that_never_opens_is_translated() {
        use localpdf_ui_egui::i18n::{self, Lang};
        let missing = std::cell::RefCell::new(Vec::new());
        for lang in Lang::all().filter(|lang| *lang != Lang::EN) {
            let _ = craft_platform::graphics::FailureText::default().translated(|source| {
                let said = i18n::tr(lang, source);
                let holes = |text: &str| ["{app}", "{backends}", "WGPU_BACKEND"].map(|hole| text.contains(hole));
                if !i18n::has(lang, source) || said == source || holes(said) != holes(source) {
                    missing.borrow_mut().push(format!("{}: {source}", lang.code()));
                }
                String::new()
            });
        }
        let missing = missing.into_inner();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    /// The lockfile package block for `name`, or a panic naming the missing package.
    fn locked_package(root: &std::path::Path, name: &str) -> String {
        let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("Cargo.lock");
        lock.split("[[package]]")
            .find(|p| p.contains(&format!("\nname = \"{name}\"\n")))
            .map(str::to_owned)
            .unwrap_or_else(|| panic!("{name} is not in Cargo.lock"))
    }

    /// Graph check for the window stack. The vendored forks under `libs/` supply the reviewed
    /// worktrees as path sources. A git source is refused: the build must never depend on a
    /// remote host. Behaviour (surface fitting, error scopes, scroll phases) is tested directly
    /// elsewhere; the retained vendor copies keep provenance. No public revision is invented here.
    fn assert_window_stack_graph(root: &std::path::Path, name: &str, version: &str) -> String {
        let package = locked_package(root, name);
        assert!(package.contains(&format!("\nversion = \"{version}\"\n")), "{name} must resolve to {version}: {package}");
        if let Some(source) = package.lines().find_map(|line| line.strip_prefix("source = ")) {
            panic!("{name} must resolve from a local path source (vendored libs/), not {source}");
        }
        // A path patch has no `source =` in Cargo.lock. The local integration config is the only
        // allowed path source; a machine-local path must never be in the published manifest,
        // which the root-manifest assertion below checks. A path entry carries no remote identity
        // to verify, so this test does not claim the resolved code is the published fork.
        let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("root Cargo.toml");
        assert!(!manifest.contains(&format!("{name} = {{ path = \"vendor/")), "vendor/{name} must not be a published path patch");
        package
    }

    use localpdf_ui_egui::control::Endpoint;

    fn endpoint() -> std::io::Result<Endpoint> {
        Ok(Endpoint { port: 4321, token: "0123456789abcdef".into() })
    }

    /// Tests that open a real GPU device take this first, so only one of them is inside the
    /// graphics libraries at a time. The test threads otherwise run them together, and on
    /// FreeBSD's CI machine the test process then died with SIGSEGV, in about half the runs:
    /// the first device was still being set up when the second test began its own. The UI
    /// tests take turns the same way (`crates/ui-egui/tests/it/main.rs`). Hold it for the whole
    /// test (declared before the instance, so it's released after the device is dropped).
    static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn gpu() -> std::sync::MutexGuard<'static, ()> {
        // A test that panicked while holding it leaves nothing to clean up.
        GPU.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_control_channel_that_cant_be_published_stops_the_app() {
        let dir = std::env::temp_dir().join(format!("localpdf-app-control-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();

        // A folder in the way stands in for a file another user created first: the write fails.
        std::fs::create_dir(dir.join("taken.json")).unwrap();
        let err = super::open_control_channel(&path("taken.json"), endpoint()).unwrap_err();
        assert!(err.contains("--control") && err.contains("taken.json") && err.contains("only you can write"), "{err}");
        // No listener: nothing to publish.
        let err = super::open_control_channel(&path("pc.json"), Err(std::io::Error::other("no loopback"))).unwrap_err();
        assert!(err.contains("no loopback"), "{err}");
        assert!(!dir.join("pc.json").exists());

        super::open_control_channel(&path("pc.json"), endpoint()).unwrap();
        let written: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("pc.json")).unwrap()).unwrap();
        assert_eq!((written["port"].as_u64(), written["token"].as_str()), (Some(4321), Some("0123456789abcdef")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn path_from_arg_decodes_file_uris() {
        assert_eq!(super::path_from_arg("file:///home/alice/report.pdf".to_string()), "/home/alice/report.pdf");
        assert_eq!(super::path_from_arg("file:///home/alice/my%20report.pdf".to_string()), "/home/alice/my report.pdf");
        assert_eq!(super::path_from_arg("file://localhost/tmp/a%C3%A9.pdf".to_string()), "/tmp/aé.pdf");
        // Malformed or truncated escapes are kept as written; bytes that aren't UTF-8 keep the URI.
        assert_eq!(super::path_from_arg("file:///tmp/100%.pdf".to_string()), "/tmp/100%.pdf");
        assert_eq!(super::path_from_arg("file:///tmp/a%2".to_string()), "/tmp/a%2");
        assert_eq!(super::path_from_arg("file:///tmp/%zz%".to_string()), "/tmp/%zz%");
        assert_eq!(super::path_from_arg("file:///tmp/%FF.pdf".to_string()), "file:///tmp/%FF.pdf");
    }

    #[test]
    fn unquoted_paths_with_spaces_are_rejoined() {
        let have = ["P:\\Archive\\00042A26 Contract.PDF", "C:\\a b c.pdf", "C:\\a.pdf", "C:\\x y.pdf"];
        let exists = |p: &str| have.contains(&p);
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // The case an office program produced: one path, split at its space.
        assert_eq!(
            super::rejoin_split_paths(args(&["P:\\Archive\\00042A26", "Contract.PDF"]), exists),
            args(&["P:\\Archive\\00042A26 Contract.PDF"])
        );
        // The longest run wins; files that exist on their own are left alone.
        assert_eq!(super::rejoin_split_paths(args(&["C:\\a", "b", "c.pdf", "C:\\a.pdf"]), exists), args(&["C:\\a b c.pdf", "C:\\a.pdf"]));
        assert_eq!(super::rejoin_split_paths(args(&["C:\\a.pdf", "C:\\x", "y.pdf"]), exists), args(&["C:\\a.pdf", "C:\\x y.pdf"]));
        // Nothing to join: kept as given, so the missing file is still reported by name.
        assert_eq!(super::rejoin_split_paths(args(&["missing.pdf", "other"]), exists), args(&["missing.pdf", "other"]));
        assert!(super::rejoin_split_paths(Vec::new(), exists).is_empty());
    }

    #[test]
    fn path_from_arg_leaves_plain_paths_and_other_schemes_alone() {
        assert_eq!(super::path_from_arg("report.pdf".to_string()), "report.pdf");
        assert_eq!(super::path_from_arg("/home/alice/report.pdf".to_string()), "/home/alice/report.pdf");
        assert_eq!(super::path_from_arg("https://example.com/report.pdf".to_string()), "https://example.com/report.pdf");
        assert_eq!(super::path_from_arg("file://server/share/a.pdf".to_string()), "file://server/share/a.pdf");
        assert_eq!(super::path_from_arg("file://".to_string()), "file://");
    }

    #[test]
    fn opengl_is_the_fallback_unless_a_renderer_was_chosen() {
        use super::{RendererChoice, native_options, renderer_choice, retry_with_gl};
        assert_eq!(renderer_choice(None), RendererChoice::Auto);
        assert_eq!(renderer_choice(Some("")), RendererChoice::Auto);
        assert_eq!(renderer_choice(Some("vulkan")), RendererChoice::Auto);
        assert_eq!(renderer_choice(Some(" WGPU ")), RendererChoice::Wgpu);
        for gl in ["gl", "OpenGL", "glow"] {
            assert_eq!(renderer_choice(Some(gl)), RendererChoice::Gl);
        }
        // Retried with OpenGL only when wgpu failed to start by default, never after the app ran.
        assert!(retry_with_gl(RendererChoice::Auto, false));
        assert!(!retry_with_gl(RendererChoice::Auto, true));
        assert!(!retry_with_gl(RendererChoice::Wgpu, false));
        assert!(!retry_with_gl(RendererChoice::Gl, false));
        // On Windows, after every start of wgpu: by choice of nobody, and never a driver that ended the copy that tried it.
        use super::glow_comes_last;
        assert!(glow_comes_last(RendererChoice::Auto, false));
        assert!(!glow_comes_last(RendererChoice::Auto, true));
        assert!(!glow_comes_last(RendererChoice::Wgpu, false));
        // Each run states its renderer rather than relying on eframe's default.
        assert_eq!(native_options(None, false, false, eframe::Renderer::Wgpu).renderer, eframe::Renderer::Wgpu);
        assert_eq!(native_options(None, false, false, eframe::Renderer::Glow).renderer, eframe::Renderer::Glow);
    }

    #[test]
    fn the_desktop_frame_is_turned_off_only_when_the_app_draws_one() {
        use super::native_options;
        assert_eq!(native_options(None, false, false, eframe::Renderer::Glow).viewport.decorations, None);
        assert_eq!(native_options(None, false, true, eframe::Renderer::Glow).viewport.decorations, Some(false));
    }

    #[test]
    fn a_software_renderer_is_shown_to_the_user() {
        use eframe::wgpu::DeviceType;
        // Issue #519: WARP or llvmpipe is announced in the app, not just in localpdf.log.
        let mut app = super::LocalPDFApp::new();
        super::notify_software_renderer(&mut app, DeviceType::Cpu);
        let notice = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or_default();
        assert!(notice.contains("without a graphics processor"), "{notice:?}");
        for gpu in [DeviceType::IntegratedGpu, DeviceType::DiscreteGpu, DeviceType::VirtualGpu, DeviceType::Other] {
            let mut app = super::LocalPDFApp::new();
            super::notify_software_renderer(&mut app, gpu);
            assert!(app.toast.is_none(), "{gpu:?}: {:?}", app.toast);
        }
    }

    #[test]
    fn the_window_never_loads_a_vulkan_driver_on_windows() {
        use eframe::wgpu::Backends;
        // Issue #37. Without this, wgpu's default lists every backend.
        let _gpu = gpu();
        let native = window_options();
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &native.wgpu_options.wgpu_setup else {
            panic!("default setup creates its own instance")
        };
        if cfg!(target_os = "windows") && std::env::var_os("WGPU_BACKEND").is_none() {
            let backends = setup.instance_descriptor.backends;
            assert!(backends.intersects(Backends::DX12 | Backends::GL) && !backends.contains(Backends::VULKAN), "{backends:?}");
        }
        // Nothing of the app goes back on it: the backends are `graphics`' to choose.
        let code = include_str!("main.rs").split("\n#[cfg(test)]\nmod tests {").next().unwrap();
        assert!(!code.contains("instance_descriptor.backends"), "main.rs chooses backends by itself");
    }

    /// The options of the window as it opens: the app's, with the backends `graphics` leaves in them.
    fn window_options() -> eframe::NativeOptions {
        let mut native = super::native_options(None, false, false, eframe::Renderer::Wgpu);
        let choice = craft_platform::graphics::configure(&mut native);
        assert_eq!(choice.is_some(), cfg!(target_os = "windows"));
        native
    }

    /// On a computer without DirectX 12 the instance lists OpenGL alone, whose adapters have no PCI ids to match with a
    /// display: the window opens on what there is.
    #[test]
    fn pick_adapter_takes_opengl_when_there_is_nothing_else() {
        use eframe::wgpu::DeviceType;
        let opengl = listed((0x10de, 0), DeviceType::Other);
        assert_eq!(super::pick_adapter(&[opengl], &[panel(NVIDIA)], None, false), Some(0));
        assert_eq!(super::pick_adapter(&[opengl], &[], None, false), Some(0));
        // Beside WARP, DirectX 12 on the processor, a real driver draws; not Windows' own OpenGL, which is no GPU.
        let warp = super::Listed { dx12: true, ..listed((0x1414, 0x8c), DeviceType::Cpu) };
        assert_eq!(super::pick_adapter(&[warp, opengl], &[panel(NVIDIA)], None, false), Some(1));
        assert_eq!(super::kind_of("GDI Generic", DeviceType::Other), DeviceType::Cpu);
        assert_eq!(super::kind_of("Microsoft Basic Render Driver", DeviceType::Other), DeviceType::Cpu);
        assert_eq!(super::kind_of("NVIDIA GeForce RTX 3060/PCIe/SSE2", DeviceType::Other), DeviceType::Other);
    }

    /// What [`super::graphics`] is given reaches the lib's `Launch`: the message in the language set, the record in an
    /// absolute folder only, and who drives the app.
    #[test]
    fn the_launch_speaks_the_language_set_and_keeps_its_record_in_the_data_folder() {
        use localpdf_ui_egui::i18n::{self, Lang};
        let folder = std::env::temp_dir();
        let said = |automated, data| format!("{:?}", super::graphics(craft_platform::graphics::answer_opengl_probe(), automated, data));
        for (code, title) in [("pt-br", "O {app} não abriu"), ("en", "{app} could not start")] {
            i18n::set_current(Lang::from_pref(code));
            let launch = said(false, Some(&folder));
            assert!(launch.contains(title) && launch.contains("\"Local PDF\""), "{code}: {launch}");
            assert!(launch.contains("graphics.log") && launch.contains("OpenGlProbe") && launch.contains("automated: false"), "{launch}");
        }
        assert!(said(true, None).contains("automated: true"));
        for nowhere in [None, Some(std::path::Path::new("LocalPDF"))] {
            assert!(!said(false, nowhere).contains("graphics.log"), "left wherever the app was started from");
        }
    }

    #[test]
    fn gpu_setup_avoids_stretched_resizes_on_windows_and_prefers_low_power() {
        let mut native = eframe::NativeOptions::default();
        super::configure_gpu(&mut native);
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &native.wgpu_options.wgpu_setup else {
            panic!("default setup creates its own instance")
        };
        if std::env::var_os("WGPU_POWER_PREF").is_none() {
            assert_eq!(setup.power_preference, eframe::wgpu::PowerPreference::LowPower);
        }
        if std::env::var_os("WGPU_VALIDATION_INDIRECT_CALL").is_none() {
            let flags = setup.instance_descriptor.flags;
            assert!(!flags.contains(eframe::wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL), "Intel Metal can't compile its shader: {flags:?}");
        }
        use eframe::wgpu::Dx12SwapchainKind::{DxgiFromHwnd, DxgiFromVisual};
        assert_eq!(super::dx12_presentation(None), DxgiFromVisual);
        assert_eq!(super::dx12_presentation(Some(DxgiFromHwnd)), DxgiFromHwnd, "WGPU_DX12_PRESENTATION_SYSTEM still decides");
        assert_eq!(super::dx12_presentation(Some(DxgiFromVisual)), DxgiFromVisual);
        let presentation = setup.instance_descriptor.backend_options.dx12.presentation_system;
        if cfg!(target_os = "windows") {
            // A composition visual unless WGPU_DX12_PRESENTATION_SYSTEM asks otherwise.
            let asked = eframe::wgpu::Dx12SwapchainKind::from_env();
            assert_eq!(presentation, asked.unwrap_or(DxgiFromVisual), "issue #2738: resizing stretches a window swap chain");
        } else {
            assert_eq!(presentation, eframe::wgpu::Dx12SwapchainKind::default().with_env(), "only Windows changes it");
        }
    }

    #[test]
    fn restored_hidpi_window_fits_the_adapters_surface_limit() {
        // The Outlook launch crash: 3440 x 1369 saved points at 250% DPI requested this surface.
        let (width, height) = (8600, 3423);
        let required = eframe::wgpu::Limits::default();
        assert!(width > required.max_texture_dimension_2d);
        let supported = eframe::wgpu::Limits { max_texture_dimension_2d: 16384, ..required.clone() };
        let enabled = super::surface_texture_limits(required, &supported);
        assert!(width <= enabled.max_texture_dimension_2d);
        assert!(height <= enabled.max_texture_dimension_2d);
    }

    #[test]
    fn surface_limits_preserve_other_requirements_and_never_overrequest() {
        for required in [eframe::wgpu::Limits::default(), eframe::wgpu::Limits::downlevel_webgl2_defaults()] {
            for extent in [4096, 8192, 16384] {
                let supported = eframe::wgpu::Limits {
                    max_texture_dimension_2d: extent,
                    max_bind_groups: 8,
                    min_uniform_buffer_offset_alignment: 128,
                    min_storage_buffer_offset_alignment: 128,
                    ..required.clone()
                };
                let enabled = super::surface_texture_limits(required.clone(), &supported);
                let mut expected = required.clone();
                expected.max_texture_dimension_2d = extent;
                assert_eq!(enabled, expected);
                assert_eq!(enabled.max_texture_dimension_2d, supported.max_texture_dimension_2d);
                assert!(enabled.check_limits(&supported));
            }
        }
    }

    #[test]
    fn surface_limits_fit_v3d_shader_variable_limit() {
        // Issue #2383: V3D supports 15 variables, below the default request of 16.
        let required = eframe::wgpu::Limits::default();
        let supported = eframe::wgpu::Limits { max_texture_dimension_2d: 7680, max_inter_stage_shader_variables: 15, ..required.clone() };
        let enabled = super::surface_texture_limits(required.clone(), &supported);
        assert!(enabled.check_limits(&supported), "unsupported device limits: {enabled:?}");
        let expected = eframe::wgpu::Limits { max_texture_dimension_2d: 7680, max_inter_stage_shader_variables: 15, ..required };
        assert_eq!(enabled, expected);
    }

    #[test]
    fn surface_limits_fit_downlevel_maxima_and_minimum_alignments() {
        let required = eframe::wgpu::Limits::downlevel_webgl2_defaults();
        let supported = eframe::wgpu::Limits {
            max_texture_dimension_2d: 2048,
            max_bind_groups: 2,
            max_vertex_attributes: 8,
            min_uniform_buffer_offset_alignment: 512,
            min_storage_buffer_offset_alignment: 512,
            ..required.clone()
        };
        let enabled = super::surface_texture_limits(required, &supported);
        assert!(enabled.check_limits(&supported), "unsupported device limits: {enabled:?}");
        // Larger minimum alignments are weaker capabilities, unlike maximum limits.
        assert_eq!(enabled, supported);
    }

    #[test]
    fn a_window_larger_than_the_gpu_limit_gets_a_surface_within_it() {
        use eframe::egui_wgpu::winit::surface_fit;
        // Issue #577: 3440 x 1369 points restored at 250% asked an 8192-pixel device for this.
        let (width, height, scale) = surface_fit(8600, 3423, 8192);
        assert_eq!((width, height), (8192, 3260));
        // Both sides shrink alike and egui draws at that factor: the whole window is drawn.
        assert!((8600.0 * scale - 8192.0).abs() < 0.01, "{scale}");
        assert!((3423.0 * scale - height as f32).abs() < 1.0, "{scale}");
        // Within the limit nothing changes, up to and including the limit itself.
        assert_eq!(surface_fit(8600, 3423, 16384), (8600, 3423, 1.0));
        assert_eq!(surface_fit(8192, 8192, 8192), (8192, 8192, 1.0));
        assert_eq!(surface_fit(0, 0, 8192), (0, 0, 1.0));
        // One side over the limit: the window as it would be stretched across monitors.
        assert_eq!(surface_fit(8193, 600, 8192).0, 8192);
        assert_eq!(surface_fit(600, 8193, 8192).1, 8192);
    }

    #[test]
    fn surface_fit_never_empties_or_overflows_a_surface() {
        use eframe::egui_wgpu::winit::surface_fit;
        for (w, h, max) in [
            (1, u32::MAX, 8192),
            (u32::MAX, 1, 2048),
            (u32::MAX, u32::MAX, 16384),
            (0, u32::MAX, 8192),
            (u32::MAX, 0, 8192),
            (5, 7, 0),
            (40_000, 3, 1),
        ] {
            let (fw, fh, scale) = surface_fit(w, h, max);
            assert!(fw <= max.max(1) && fh <= max.max(1), "{w} x {h} in {max}: {fw} x {fh}");
            // A side that wasn't zero stays non-zero (`Surface::configure` rejects an empty one),
            // and a zero side stays zero (egui-wgpu skips configuring it).
            assert_eq!((fw == 0, fh == 0), (w == 0, h == 0), "{w} x {h} in {max}: {fw} x {fh}");
            assert!(scale.is_finite() && scale > 0.0 && scale <= 1.0, "{w} x {h} in {max}: {scale}");
        }
        // The longer side lands exactly on the limit (rounding never leaves it a pixel short),
        // and the shorter side keeps the window's proportions to within a pixel.
        for max in [2048, 8192, 16384] {
            for long in (max + 1..=max * 5).step_by(997).chain([max * 2, max * 4, u32::MAX]) {
                for short in [1, 3, 600, max / 3, max - 1, max, long - 1, long] {
                    let (fw, fh, scale) = surface_fit(long, short, max);
                    assert_eq!(fw, max, "{long} x {short} in {max}");
                    let expected = f64::from(short) * f64::from(max) / f64::from(long);
                    assert!((f64::from(fh) - expected).abs() <= 1.0, "{long} x {short} in {max}: {fh}");
                    assert_eq!(surface_fit(short, long, max), (fh, fw, scale), "transposed");
                }
            }
        }
    }

    /// Regression test: the lockfile resolves egui-wgpu 0.37.0 through an allowed source, the root manifest
    /// does not path-patch the vendor copy, and that copy stays as provenance for the surface-fit patch.
    #[test]
    fn vendor_provenance_egui_wgpu_surface_fit_identity() {
        // Issue #577: egui-wgpu configured a window's surface at the window's size, and
        // `Surface::configure` panics when that's beyond the device's `max_texture_dimension_2d`
        // (emilk/egui#8361). The reviewed egui 0.37 worktree carries E2 (`surface_fit`); the
        // behavioural test above exercises it. The old 0.36 vendor copy is retained for
        // provenance only and is no longer a published path patch, so reading it would not prove
        // what the app runs.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_window_stack_graph(&root, "egui-wgpu", "0.37.0");
        assert!(root.join("vendor/egui-wgpu/src/winit.rs").exists(), "the vendor copy and its provenance stay until the fork revision is pinned");
    }

    #[test]
    fn a_gpu_error_while_a_window_is_set_up_is_returned_not_a_panic() {
        // Issue #519: on a 2015 Intel GPU, wgpu's GL backend couldn't configure the window's
        // surface (`GpuWaitTimeout`), and wgpu's default error handler panicked before the app was
        // created, so LocalPDF never got to retry with OpenGL. vendor/egui-wgpu configures a new
        // window's surface inside `catch_errors`. A real device on LocalPDF's own GPU settings,
        // and an error wgpu raises before anything reaches the driver: a texture one pixel wider
        // than the device allows.
        use eframe::wgpu;
        let _gpu = gpu();
        let native = window_options();
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &native.wgpu_options.wgpu_setup else {
            panic!("default setup creates its own instance")
        };
        let instance = pollster::block_on(native.wgpu_options.wgpu_setup.new_instance());
        let options = wgpu::RequestAdapterOptions { power_preference: setup.power_preference, ..Default::default() };
        // CI runners have a software adapter (WARP, llvmpipe); a machine without any skips.
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
            eprintln!("skipping: no GPU adapter on this machine");
            return;
        };
        let Ok((device, _queue)) = pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter))) else {
            eprintln!("skipping: the adapter gives no device");
            return;
        };
        let texture = |width: u32| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("issue-519"),
                size: wgpu::Extent3d { width, height: 1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let too_wide = device.limits().max_texture_dimension_2d.saturating_add(1);
        let caught = pollster::block_on(eframe::egui_wgpu::winit::catch_errors(&device, || texture(too_wide)));
        assert!(matches!(caught, Err(wgpu::Error::Validation { .. })), "{caught:?}");
        // The device stays usable, and nothing is left behind to catch later errors by mistake.
        let fine = pollster::block_on(eframe::egui_wgpu::winit::catch_errors(&device, || texture(16)));
        assert!(fine.is_ok(), "{fine:?}");
        assert_eq!(pollster::block_on(eframe::egui_wgpu::winit::catch_errors(&device, || 7)).ok(), Some(7));
        // Nested: the inner call keeps its own error, and the outer one still catches what follows.
        let caught = pollster::block_on(eframe::egui_wgpu::winit::catch_errors(&device, || {
            let inner = pollster::block_on(eframe::egui_wgpu::winit::catch_errors(&device, || texture(too_wide)));
            assert!(inner.is_err(), "inner: {inner:?}");
            texture(too_wide)
        }));
        assert!(matches!(caught, Err(wgpu::Error::Validation { .. })), "outer: {caught:?}");
    }

    /// Regression test: the lockfile resolves egui-wgpu 0.37.0 through an allowed source, the root manifest
    /// does not path-patch the vendor copy, and that copy stays as provenance for the catch-errors patch.
    #[test]
    fn vendor_provenance_egui_wgpu_catch_errors_identity() {
        // Issue #519: E3 (`catch_errors`) is tested above against a real device. The reviewed 0.37
        // worktree carries it around the first configure of every new window's surface, and its
        // error reaches eframe as `WgpuError` (eframe then returns `Error::Wgpu`, which `main`
        // retries with OpenGL). Without it a failed configure panics before the app is created.
        // `catch_errors` is exercised against a real device in the test above and below; the
        // graph check makes sure the app runs the reviewed 0.37 worktree (the retained vendor
        // copy is not read as proof of behaviour).
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_window_stack_graph(&root, "egui-wgpu", "0.37.0");
        assert!(root.join("vendor/egui-wgpu/src/winit.rs").exists(), "the vendor copy and its provenance stay until the fork revision is pinned");
    }

    #[test]
    fn pipeline_creation_error_is_returned_and_device_remains_usable() {
        use eframe::{egui_wgpu, wgpu};
        let _gpu = gpu();
        let mut native = window_options();
        let egui_wgpu::WgpuSetup::CreateNew(setup) = &native.wgpu_options.wgpu_setup else { panic!("default setup creates its own instance") };
        let instance = pollster::block_on(native.wgpu_options.wgpu_setup.new_instance());
        let options = wgpu::RequestAdapterOptions { power_preference: setup.power_preference, ..Default::default() };
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
            assert!(std::env::var_os("PDFCRAFT_TEST_REQUIRE_GPU").is_none(), "a GPU adapter is required for this run");
            eprintln!("skipping pipeline regression: no GPU adapter");
            return;
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&(setup.device_descriptor)(&adapter)))
            .expect("the selected adapter must provide a test device");
        native.wgpu_options.wgpu_setup =
            egui_wgpu::WgpuSetup::Existing(egui_wgpu::WgpuSetupExisting { instance: instance.clone(), adapter, device, queue });
        // Three samples is invalid on every backend, so this reproduces a pipeline error
        // without depending on a particular driver. The unpatched constructor panics.
        for samples in [3, 1, 3, 1] {
            let options = egui_wgpu::RendererOptions { msaa_samples: samples, ..Default::default() };
            let result = pollster::block_on(egui_wgpu::RenderState::create(&native.wgpu_options, &instance, None, options));
            if samples == 3 {
                let error = result.err().expect("invalid pipeline must return an error");
                assert!(error.to_string().contains("egui_pipeline"), "{error}");
            } else {
                assert!(result.is_ok(), "the device must remain usable: {:?}", result.err());
            }
        }
    }

    /// Regression test: winit resolves to 0.30.13 without a published vendor path patch, the retained copy
    /// still carries the W1 Windows 11 monitor-scale fix, and its upstream base is recorded.
    #[test]
    fn winit_carries_the_windows_11_monitor_scale_fix() {
        // Issue #324: winit 0.30.13 as released nudges a window dragged onto a monitor with another
        // scale factor back onto the one it is leaving, so on Windows 11 it ends up on the wrong
        // monitor, at the wrong size and scale. vendor/winit carries the fix from winit master. A
        // dependency bump that resolves winit from crates.io again, or a re-vendored copy without
        // the patch, would silently bring the bug back: re-apply the patch, or drop the copy once a
        // winit 0.30 release has the fix (vendor/README.md).
        // W1 (and W2–W13) were audited against the reviewed winit worktree: the vendor rows in
        // `vendor/README.md` match the fork's PATCHES.md entries W1–W13. The vendor source is no
        // longer a published path patch, so this checks the actual graph, not the old copy.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_window_stack_graph(&root, "winit", "0.30.13");
        let event_loop = std::fs::read_to_string(root.join("vendor/winit/src/platform_impl/windows/event_loop.rs")).unwrap();
        // The audited W1 hunk itself, not merely the file's presence: Windows 11 applies the
        // rect Windows suggests, while Windows 10 keeps the old adjustment.
        for marker in [
            "LocalPDF patch: from Windows 11 (build 22000) on, apply the rect Windows suggests",
            "if !WIN10_BUILD_VERSION.is_some_and(|build| build < 22000) {",
            "new_outer_rect = suggested_rect;",
        ] {
            assert!(event_loop.contains(marker), "vendor/winit lost the W1 monitor-scale patch: {marker}");
        }
        let provenance = std::fs::read_to_string(root.join("vendor/winit/.cargo_vcs_info.json")).unwrap();
        assert!(provenance.contains("e9809ef54b18499bb4f2cac945719ecc2a61061b"), "vendor/winit keeps its upstream base provenance");
    }

    const NVIDIA: (u32, u32) = (0x10de, 0x2684);
    const NVIDIA_3090: (u32, u32) = (0x10de, 0x2204);
    const AMD_IGPU: (u32, u32) = (0x1002, 0x164e);

    fn listed(pci: (u32, u32), kind: eframe::wgpu::DeviceType) -> super::Listed {
        super::Listed { pci, kind, dx12: false }
    }

    fn adapters() -> Vec<super::Listed> {
        use eframe::wgpu::DeviceType;
        vec![listed(NVIDIA, DeviceType::DiscreteGpu), listed(AMD_IGPU, DeviceType::IntegratedGpu), listed((0, 0), DeviceType::Cpu)]
    }

    /// Issue #378 again, by the second start: the GPU of the monitors failed with DirectX 12 and is not listed any more.
    #[test]
    fn pick_adapter_leaves_a_dx12_gpu_without_a_monitor_for_last() {
        use eframe::wgpu::DeviceType;
        let dx12 = |pci, kind| super::Listed { dx12: true, ..listed(pci, kind) };
        let integrated = dx12(AMD_IGPU, DeviceType::IntegratedGpu);
        let warp = dx12((0x1414, 0x8c), DeviceType::Cpu);
        let opengl = listed((0x10de, 0), DeviceType::Other);
        let pick = |adapters: &[super::Listed], displays: &[super::DisplayGpu]| super::pick_adapter(adapters, displays, None, true);
        assert_eq!(pick(&[integrated, warp, opengl], &[panel(NVIDIA)]), Some(2), "OpenGL first");
        assert_eq!(pick(&[integrated, warp], &[panel(NVIDIA)]), Some(1), "then the processor");
        assert_eq!(pick(&[integrated], &[panel(NVIDIA)]), Some(0), "alone, it is better than no window");
        // With a monitor of its own, or where nobody says who has one, it stays first.
        assert_eq!(pick(&[integrated, warp, opengl], &[panel(NVIDIA), monitor(AMD_IGPU)]), Some(0));
        assert_eq!(pick(&[integrated, warp, opengl], &[]), Some(0));
        let nvidia = dx12(NVIDIA, DeviceType::DiscreteGpu);
        assert_eq!(pick(&[integrated, warp, nvidia], &[panel(NVIDIA)]), Some(2));
    }

    /// A laptop whose panel is on a GPU without DirectX 12: the other GPU draws, and not the processor. Only when a GPU
    /// failed does the one without a monitor go last.
    #[test]
    fn only_the_second_start_leaves_a_gpu_without_a_monitor_for_last() {
        use eframe::wgpu::DeviceType;
        let dx12 = |pci, kind| super::Listed { dx12: true, ..listed(pci, kind) };
        let (nvidia, warp) = (dx12(NVIDIA, DeviceType::DiscreteGpu), dx12((0x1414, 0x8c), DeviceType::Cpu));
        let (amd, opengl) = (dx12(AMD_IGPU, DeviceType::IntegratedGpu), listed((0x8086, 0), DeviceType::Other));
        let first = std::sync::OnceLock::new();
        let start = |all: &[super::Listed], displays: &[super::DisplayGpu]| super::pick_in_start(&first, all, all, displays, None);
        let displays = [panel(INTEL_IGPU)];
        assert_eq!(start(&[nvidia, warp], &displays), Some(0), "the first start");
        assert_eq!(start(&[nvidia, warp], &displays), Some(0), "nothing was left out");
        assert_eq!(start(&[amd, warp, opengl], &displays), Some(2), "the second one, without the NVIDIA");
        assert_eq!(start(&[amd, warp], &displays), Some(1));
        // OpenGL that failed says nothing of a DirectX 12 GPU.
        let first = std::sync::OnceLock::new();
        assert_eq!(super::pick_in_start(&first, &[opengl], &[opengl], &displays, None), Some(0));
        assert_eq!(super::pick_in_start(&first, &[amd, warp], &[amd, warp], &displays, None), Some(0));
        // What can't draw to the window was not left out.
        let first = std::sync::OnceLock::new();
        assert_eq!(super::pick_in_start(&first, &[nvidia, amd, warp], &[nvidia, amd, warp], &[panel(NVIDIA)], None), Some(0));
        assert_eq!(super::pick_in_start(&first, &[nvidia, amd, warp], &[amd, warp], &[panel(NVIDIA)], None), Some(0));
    }

    const INTEL_IGPU: (u32, u32) = (0x8086, 0xa780);

    fn monitor(pci: (u32, u32)) -> super::DisplayGpu {
        super::DisplayGpu { pci, primary: false }
    }

    fn panel(pci: (u32, u32)) -> super::DisplayGpu {
        super::DisplayGpu { pci, primary: true }
    }

    #[test]
    fn pick_adapter_prefers_the_gpu_driving_the_monitors() {
        // A desktop whose monitors are all on the discrete GPU: the integrated one shows black.
        assert_eq!(super::pick_adapter(&adapters(), &[monitor(NVIDIA)], None, false), Some(0));
        // Issue #378: the same on Windows, where the Ryzen integrated GPU without a monitor crashed
        // the display driver. Windows also says which display is the primary one.
        assert_eq!(super::pick_adapter(&adapters(), &[panel(NVIDIA)], None, false), Some(0));
    }

    #[test]
    fn pick_adapter_prefers_the_gpu_driving_the_primary_display() {
        // A Windows desktop with a monitor on each GPU: the window opens on the primary display.
        assert_eq!(super::pick_adapter(&adapters(), &[monitor(AMD_IGPU), panel(NVIDIA)], None, false), Some(0));
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU), monitor(NVIDIA)], None, false), Some(1));
    }

    #[test]
    fn pci_ids_come_from_windows_device_ids() {
        assert_eq!(super::pci_ids("PCI\\VEN_10DE&DEV_2204&SUBSYS_40421458&REV_A1"), Some(NVIDIA_3090));
        assert_eq!(super::pci_ids("PCI\\VEN_1002&DEV_164E&SUBSYS_88771043&REV_C1"), Some(AMD_IGPU));
        assert_eq!(super::pci_ids("pci\\ven_1002&dev_164e"), Some(AMD_IGPU));
        // Remote Desktop and other non-PCI display devices, and malformed ids.
        assert_eq!(super::pci_ids("ROOT\\BasicDisplay\\0000"), None);
        assert_eq!(super::pci_ids("PCI\\VEN_10DE&SUBSYS_40421458"), None);
        assert_eq!(super::pci_ids("PCI\\VEN_10DE&DEV_ZZZZ"), None);
        assert_eq!(super::pci_ids("VEN_&DEV_"), None);
        assert_eq!(super::pci_ids(""), None);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_display_gpus_lists_pci_gpus_with_a_monitor() {
        // Whatever this machine has: every entry is a PCI GPU, at most one drives the primary
        // display, and no GPU is listed twice. (A headless CI runner may list none.)
        let gpus = super::windows_display_gpus();
        assert!(gpus.iter().filter(|g| g.primary).count() <= 1, "{gpus:?}");
        for (i, g) in gpus.iter().enumerate() {
            assert!(g.pci.0 != 0, "{gpus:?}");
            assert!(!gpus[..i].iter().any(|h| h.pci == g.pci), "{gpus:?}");
        }
    }

    #[test]
    fn pick_adapter_keeps_the_integrated_gpu_on_hybrid_laptops() {
        // Issue #8: the panel is on the integrated GPU, an external monitor on the discrete one.
        assert_eq!(super::pick_adapter(&adapters(), &[monitor(NVIDIA), panel(AMD_IGPU)], None, false), Some(1));
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU), monitor(NVIDIA)], None, false), Some(1));
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU)], None, false), Some(1));
        assert_eq!(super::pick_adapter(&adapters(), &[monitor(AMD_IGPU)], None, false), Some(1));
    }

    #[test]
    fn pick_adapter_prefers_the_discrete_gpu_on_desktops_with_a_monitor_on_each() {
        // Issue #445: one monitor on the Intel iGPU, one on the NVIDIA card, no built-in panel.
        use eframe::wgpu::DeviceType;
        let desktop = [listed(INTEL_IGPU, DeviceType::IntegratedGpu), listed(NVIDIA, DeviceType::DiscreteGpu), listed((0, 0), DeviceType::Cpu)];
        assert_eq!(super::pick_adapter(&desktop, &[monitor(INTEL_IGPU), monitor(NVIDIA)], None, false), Some(1));
        assert_eq!(super::pick_adapter(&desktop, &[monitor(NVIDIA), monitor(INTEL_IGPU)], None, false), Some(1));
        // A GPU driving no display still loses to one that does.
        assert_eq!(super::pick_adapter(&adapters(), &[monitor(AMD_IGPU), monitor(INTEL_IGPU)], None, false), Some(1));
    }

    #[test]
    fn pick_adapter_prefers_the_gpu_the_compositor_draws_with() {
        // A hybrid laptop whose Wayland compositor runs on the discrete GPU (Hyprland with
        // `AQ_DRM_DEVICES` naming it first): the integrated GPU drives the built-in panel, yet the
        // compositor shows nothing it draws, and reports no error either.
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU)], Some(NVIDIA), false), Some(0));
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU), monitor(NVIDIA)], Some(NVIDIA), false), Some(0));
        // The usual hybrid laptop, with the compositor on the integrated GPU: as before (#8).
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU), monitor(NVIDIA)], Some(AMD_IGPU), false), Some(1));
        // No GPU drives a display as far as sysfs says (a container), but the compositor knows.
        assert_eq!(super::pick_adapter(&adapters(), &[], Some(NVIDIA), false), Some(0));
        // A compositor GPU no adapter matches (a virtual one) leaves the displays in charge.
        assert_eq!(super::pick_adapter(&adapters(), &[panel(AMD_IGPU)], Some((0x1af4, 0x1050)), false), Some(1));
    }

    #[test]
    fn pick_adapter_falls_back_to_low_power_without_a_match() {
        assert_eq!(super::pick_adapter(&adapters(), &[monitor((0x8086, 0x1234))], None, false), Some(1));
        assert_eq!(super::pick_adapter(&adapters(), &[monitor((0x8086, 0x1234)), monitor((0x8086, 0x5678))], None, false), Some(1));
        assert_eq!(super::pick_adapter(&[], &[monitor(NVIDIA)], None, false), None);
    }

    #[test]
    fn internal_panels_are_edp_lvds_and_dsi_connectors() {
        for name in ["eDP-1", "LVDS-1", "DSI-1"] {
            assert!(super::is_internal_panel(name), "{name}");
        }
        for name in ["DP-3", "HDMI-A-1", "DVI-D-1", "VGA-1", "Writeback-1", ""] {
            assert!(!super::is_internal_panel(name), "{name}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_display_gpus_reads_connected_connectors() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("localpdf-drm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let card = |name: &str, (vendor, device): (u32, u32)| -> std::io::Result<()> {
            std::fs::create_dir_all(dir.join(name).join("device"))?;
            std::fs::write(dir.join(name).join("device/vendor"), format!("{vendor:#06x}\n"))?;
            std::fs::write(dir.join(name).join("device/device"), format!("{device:#06x}\n"))
        };
        let connector = |name: &str, status: &str| -> std::io::Result<()> {
            std::fs::create_dir_all(dir.join(name))?;
            std::fs::write(dir.join(name).join("status"), format!("{status}\n"))
        };
        card("card1", NVIDIA)?;
        card("card2", AMD_IGPU)?;
        connector("card1-DP-3", "connected")?;
        connector("card1-DP-4", "connected")?;
        connector("card2-HDMI-A-1", "disconnected")?;
        connector("card2-Writeback-1", "unknown")?;
        let desktop = super::linux_display_gpus(&dir);
        // Issue #445: a monitor on the integrated GPU too, still no built-in panel.
        connector("card2-HDMI-A-1", "connected")?;
        let mut both = super::linux_display_gpus(&dir);
        // A hybrid laptop: the integrated GPU drives the built-in panel as well.
        connector("card2-eDP-1", "connected")?;
        let mut laptop = super::linux_display_gpus(&dir);
        std::fs::remove_dir_all(&dir)?;
        assert_eq!(desktop, vec![monitor(NVIDIA)]);
        both.sort_by_key(|g| g.pci);
        assert_eq!(both, vec![monitor(AMD_IGPU), monitor(NVIDIA)]);
        laptop.sort_by_key(|g| g.pci);
        assert_eq!(laptop, vec![panel(AMD_IGPU), monitor(NVIDIA)]);
        assert!(super::linux_display_gpus(std::path::Path::new("/nonexistent/drm")).is_empty());
        Ok(())
    }

    /// A fresh folder per call: tests run in parallel.
    fn scratch() -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("localpdf-control-file-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The control file's port and token, and every name in its folder.
    fn written(dir: &std::path::Path) -> (serde_json::Value, Vec<String>) {
        let json = serde_json::from_str(&std::fs::read_to_string(dir.join("ctl.json")).unwrap()).unwrap();
        let mut names: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        (json, names)
    }

    #[test]
    fn the_control_file_replaces_a_hard_link_instead_of_writing_through_it() {
        // The file used to be opened with create + truncate, so a link planted at the path had its
        // target truncated and overwritten with the token.
        let dir = scratch();
        std::fs::write(dir.join("victim.txt"), "keep me").unwrap();
        std::fs::hard_link(dir.join("victim.txt"), dir.join("ctl.json")).unwrap();
        super::write_control_file(&dir.join("ctl.json").to_string_lossy(), 4242, "t0ken").unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("victim.txt")).unwrap(), "keep me");
        let (json, names) = written(&dir);
        assert_eq!((json["port"].as_u64(), json["token"].as_str()), (Some(4242), Some("t0ken")));
        assert_eq!(names, ["ctl.json", "victim.txt"], "no temporary file left behind");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_control_file_replaces_a_symlink_instead_of_writing_through_it() {
        let dir = scratch();
        let (link, target) = (dir.join("ctl.json"), dir.join("victim.txt"));
        std::fs::write(&target, "keep me").unwrap();
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link);
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&target, &link);
        if let Err(e) = made {
            // Windows needs Developer Mode (or admin) for symlinks.
            eprintln!("skipped: can't create a symlink here: {e}");
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        super::write_control_file(&link.to_string_lossy(), 4242, "t0ken").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep me");
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert_eq!(written(&dir).0["token"].as_str(), Some("t0ken"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_control_file_replaces_the_one_a_previous_run_left() {
        let dir = scratch();
        std::fs::write(dir.join("ctl.json"), r#"{"port":1,"token":"old"}"#).unwrap();
        super::write_control_file(&dir.join("ctl.json").to_string_lossy(), 4242, "t0ken").unwrap();
        let (json, names) = written(&dir);
        assert_eq!(json["token"].as_str(), Some("t0ken"));
        assert_eq!(names, ["ctl.json"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("ctl.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "only the owner can read the token: {mode:o}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// X11 startup notification and docks match a window to its launcher by `StartupWMClass`,
    /// so it has to be the class the window carries: the app id, on Wayland and X11 alike.
    #[test]
    fn the_desktop_entry_names_the_window_class() {
        let entry = include_str!("../../../packaging/linux/com.local.localpdf.desktop");
        let class = entry.lines().find_map(|line| line.strip_prefix("StartupWMClass="));
        assert_eq!(class, Some(super::APP_ID));
    }

    // Regression test for #246: `eprintln!` panics when standard error is a broken pipe (a GUI
    // launch on Windows), and a panic inside the panic hook aborts the process. The start-up
    // path and the hook must write to standard error without it.
    #[test]
    fn start_up_and_the_panic_hook_never_use_eprintln() {
        let source = include_str!("main.rs");
        // Everything before the top-level test module is product code.
        let product = source.split("\n#[cfg(test)]\nmod tests {").next().unwrap_or(source);
        assert!(product.len() < source.len(), "found the end of the product code");
        let offenders: Vec<_> = product
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim_start().starts_with("//") && line.contains("eprintln!"))
            .map(|(n, line)| format!("main.rs:{}: {}", n + 1, line.trim()))
            .collect();
        assert!(
            offenders.is_empty(),
            "`eprintln!` panics on a broken standard error pipe; use `log::warn!` or `write_fmt` on `stderr()` and ignore the error:\n{}",
            offenders.join("\n")
        );
    }
}
