//! No test touches the system of whoever runs it: the clipboard, the printers, the file dialogs, the certificate store,
//! the app's real folders (settings, recovery, digital IDs, the updater's `window.lock`), the AI's keychain.
//!
//! Said of the text of the sources, so nothing of the system is touched to prove it: a test that called the real thing
//! to see it refuse would erase what the person had copied on the day the refusal is gone.
//!
//! Known limits: only `apps` and `crates` are read, not `libs/` or `xtask/`; what a macro puts together is not seen; and a
//! test that calls a function of the app which itself reaches the system passes, unless `NOT_IN_TESTS` names it.

use std::path::{Path, PathBuf};

const SYSTEM: &str = "crates/ui-egui/src/system.rs";
const MAIN: &str = "apps/localpdf/src/main.rs";
const INSTANCE: &str = "apps/localpdf/src/single_instance.rs";

/// What reaches the system, as whole words of the Rust that says it, and the only files that may.
const REACHES: [(&str, &[&str]); 48] = [
    ("System(())", &[SYSTEM]),
    // The clipboard.
    ("arboard", &[SYSTEM]),
    ("clipboard_win", &[SYSTEM]),
    // The native file dialogs. `AsyncFileDialog::new` only describes one.
    (".pick_file()", &[SYSTEM]),
    (".pick_files()", &[SYSTEM]),
    (".pick_folder()", &[SYSTEM]),
    (".pick_folders()", &[]),
    (".save_file()", &[SYSTEM]),
    ("rfd::FileDialog", &[]),
    ("MessageDialog", &[]),
    ("AsyncMessageDialog", &[]),
    // The printers. The automation crate is the command line's, whose tests are its own.
    ("spool::printers", &[SYSTEM, "crates/automation/src/printing.rs"]),
    ("spool::submit", &["crates/automation/src/printing.rs"]),
    ("spool::submit_with_progress", &[SYSTEM]),
    ("spool::printer_options", &["crates/automation/src/printing.rs", "crates/print/src/tests.rs"]),
    ("spool::printer_options_in", &[SYSTEM]),
    ("spool::open_printer_preferences", &[SYSTEM]),
    ("craft_print", &["crates/print/src/spool.rs", "crates/print/src/lib.rs"]),
    // The certificate stores. Those of `sign` read the store of the machine (or are ignored); see AGENTS.md.
    ("windows::find", &[SYSTEM, "crates/automation/src/signing.rs", "crates/sign/tests/it/pdf.rs"]),
    ("windows::list", &[SYSTEM, "crates/automation/src/lib.rs", "crates/sign/tests/it/pdf.rs"]),
    ("windows::identities", &["crates/sign/tests/it/pdf.rs"]),
    ("keychain::find", &[SYSTEM, "crates/automation/src/signing.rs", "crates/sign/tests/it/pdf.rs"]),
    ("keychain::identities", &[SYSTEM, "crates/automation/src/lib.rs", "crates/sign/tests/it/pdf.rs"]),
    // The AI's connections and their keys.
    ("Connection::load_all", &["crates/ui-egui/src/ai_ui.rs", "crates/ai/src/lib.rs"]),
    ("Connection::save_all", &["crates/ui-egui/src/ai_ui.rs", "crates/ai/src/lib.rs"]),
    ("keyring", &[]),
    // The network.
    ("ureq", &[]),
    ("craft_update::Http", &[]),
    ("UdpSocket", &[]),
    (
        "TcpStream",
        &[
            "crates/ui-egui/src/control.rs",
            "crates/ui-egui/tests/it/control.rs",
            "apps/localpdf-cli/src/main.rs",
            "apps/localpdf-cli/src/live.rs",
            "apps/localpdf-cli/tests/it/ui_control.rs",
            "apps/localpdf-cli/tests/it/live_session.rs",
        ],
    ),
    (
        "TcpListener",
        &[
            "crates/ui-egui/src/control.rs",
            "crates/ai/src/lib.rs",
            "apps/localpdf-cli/tests/it/ui_control.rs",
            "apps/localpdf-cli/tests/it/live_session.rs",
        ],
    ),
    ("uds_windows", &[INSTANCE]),
    ("UnixListener", &[INSTANCE]),
    // Registry.
    ("HKEY", &["crates/ui-egui/src/units.rs"]),
    ("winreg", &[]),
    ("arg(\"reg\")", &[]),
    ("Command::new(\"reg\")", &[]),
    // The app's real folders.
    ("storage_dir", &[MAIN]),
    ("\"APPDATA\"", &["apps/localpdf/tests/opengl_probe_copy.rs"]),
    (
        "\"LOCALAPPDATA\"",
        &[
            MAIN,
            INSTANCE,
            "apps/localpdf/tests/opengl_probe_copy.rs",
            "crates/ui-egui/src/image_pick.rs",
            "crates/ui-egui/src/recovery.rs",
            // The fonts the person installed: read only.
            "crates/engine/src/text_fonts.rs",
        ],
    ),
    ("RecoveryStore::default_dir", &[MAIN, SYSTEM]),
    ("Paths::for_app", &[]),
    // The browser, the file manager and the window itself.
    ("ShellExecuteW", &[]),
    ("ShellExecuteExW", &[]),
    ("webbrowser", &[]),
    ("run_native", &[MAIN]),
    ("run_to_exit_code", &[MAIN]),
    // The desktop app is started by these alone, each with arguments that end before any window.
    ("env!(\"CARGO_BIN_EXE_localpdf\")", &["apps/localpdf/tests/help.rs", "apps/localpdf/tests/opengl_probe_copy.rs"]),
];

/// The programs that any file, test or not, may start.
const STARTS: [&str; 18] = [
    SYSTEM,
    // Itself again, for one test.
    "crates/ui-egui/src/closing_tests.rs",
    "apps/localpdf/src/reopen.rs",
    "apps/localpdf/src/text_scale.rs",
    "apps/localpdf/tests/help.rs",
    "apps/localpdf/tests/opengl_probe_copy.rs",
    "apps/localpdf-cli/src/main.rs",
    "crates/automation/tests/it/automation.rs",
    "crates/engine/src/links.rs",
    "crates/export/src/pptx.rs",
    "crates/oracle/src/lib.rs",
    "crates/print/src/spool.rs",
    "crates/print/src/tests.rs",
    "crates/sign/tests/it/pdf.rs",
    "crates/ui-egui/src/system_fonts/fontconfig.rs",
    "crates/ui-egui/src/units.rs",
    "crates/ui-egui/src/i18n/mod.rs",
    "crates/ui-egui/tests/perf.rs",
];

/// What no test may say, whatever would stop it further down.
const NOT_IN_TESTS: [&str; 9] = [
    "use_system(",
    "use_user_store(",
    "Store::User",
    "app_creator(",
    "single_instance::claim(",
    "migrate_legacy_folders(",
    "settings_dir(",
    "data_dir(",
    "RecoveryStore::default_dir(",
];

/// Said of the whole of a file named here: this list, which has every word in it.
const THIS: &str = "crates/ui-egui/src/system_tests.rs";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub(crate) fn source(name: &str) -> String {
    std::fs::read_to_string(root().join(name)).unwrap_or_default().replace('\r', "")
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust file of the app and of its own crates, by its path from the root of the repository.
pub(crate) fn sources() -> Vec<String> {
    let mut files = Vec::new();
    for folder in ["apps", "crates"] {
        rs_files(&root().join(folder), &mut files);
    }
    files.iter().map(|path| path.strip_prefix(root()).unwrap().to_string_lossy().replace('\\', "/")).filter(|name| name != THIS).collect()
}

/// `code` without its lines of comments, and with no space but between two words: a call broken over lines reads the same.
pub(crate) fn squeezed(code: &str) -> String {
    let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|line| [line, "\n"]).collect();
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = String::with_capacity(code.len());
    for part in code.split_whitespace() {
        if word(out.chars().next_back()) && word(part.chars().next()) {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

/// Whether `line` says `what` in whole words.
fn says(line: &str, what: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let (first, last) = (word(what.chars().next()), word(what.chars().next_back()));
    line.match_indices(what).any(|(at, _)| {
        let (before, after) = (line[..at].chars().next_back(), line[at + what.len()..].chars().next());
        !(first && word(before) || last && word(after))
    })
}

/// The names of what reaches the system that a `use` of `code` gives another name, or takes out of their module: under
/// either, nothing here would be recognised.
fn renamed(code: &str) -> Vec<String> {
    const WATCHED: [&str; 27] = [
        "arboard",
        "clipboard_win",
        "rfd",
        "spool",
        "craft_print",
        "keychain",
        "Connection",
        "ureq",
        "Http",
        "TcpStream",
        "TcpListener",
        "UnixListener",
        "uds_windows",
        "HKEY",
        "storage_dir",
        "RecoveryStore",
        "Paths",
        "Command",
        "process",
        "Updater",
        "System",
        "Store",
        "run_native",
        "Launch",
        "net",
        "single_instance",
        "AsyncFileDialog",
    ];
    const TAKEN_OUT: [&str; 8] = [
        "spool::submit",
        "spool::printers",
        "spool::{",
        "keychain::{",
        "windows::{list",
        "Connection::",
        "eframe::{run_native",
        "eframe::storage_dir",
    ];
    let mut found = Vec::new();
    for (at, _) in code.match_indices("use ") {
        // Only a statement: nothing before it on its line but a `pub`.
        let before = code[..at].rsplit('\n').next().unwrap_or_default().trim();
        if !(before.is_empty() || before.starts_with("pub")) {
            continue;
        }
        let statement = code[at + 4..].split(';').next().unwrap_or_default();
        for name in statement.split([',', '{', '}']).map(str::trim) {
            if let Some((from, _)) = name.split_once(" as ")
                && !name.ends_with(" as _")
                && from.split("::").any(|part| WATCHED.contains(&part.trim()))
            {
                found.push(name.to_string());
            }
        }
        let plain: String = statement.split_whitespace().collect();
        found.extend(TAKEN_OUT.iter().filter(|what| plain.contains(*what)).map(|_| plain.clone()));
    }
    found
}

/// The part of `text`, the source of `name`, that is tests: all of a file of tests, and what follows the first test
/// module of the others.
pub(crate) fn tests_of<'a>(name: &str, text: &'a str) -> &'a str {
    let file = name.rsplit('/').next().unwrap_or(name);
    if name.contains("/tests/") || file == "tests.rs" || file.ends_with("_tests.rs") {
        return text;
    }
    text.match_indices("#[cfg(test)]\n")
        .find(|(at, all)| {
            let next = text[at + all.len()..].trim_start();
            next.starts_with("mod ") && next.lines().next().is_some_and(|line| line.ends_with('{'))
        })
        .map_or("", |(at, _)| &text[at..])
}

/// What `text`, the source of `name`, reaches that it may not.
fn reached(name: &str, text: &str) -> Vec<String> {
    let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|line| [line, "\n"]).collect();
    let all = squeezed(text);
    let mut found: Vec<String> = Vec::new();
    // The files that may do the thing may also name it their way.
    if !REACHES.iter().any(|(_, by)| by.contains(&name)) || name == MAIN {
        found.extend(renamed(&code).iter().map(|names| format!("{name}: another name, {names}")));
    }
    let may_not = REACHES.iter().filter(|(what, by)| !by.contains(&name) && says(&all, &squeezed(what)));
    found.extend(may_not.map(|(what, _)| format!("{name}: {what}")));
    // A command line's own tests run the command line, never the app with the window.
    let own = name.starts_with("apps/localpdf-cli/tests/");
    if says(&all, "Command::new") && !own && !STARTS.contains(&name) {
        found.push(format!("{name}: starts a program"));
    }
    let tests = squeezed(tests_of(name, text));
    found.extend(NOT_IN_TESTS.iter().filter(|what| tests.contains(**what)).map(|what| format!("the tests of {name}: {what}")));
    found
}

#[test]
fn only_these_files_reach_the_system_and_no_test_calls_them() {
    let names = sources();
    assert!(names.len() > 250, "the scan found only {} files", names.len());
    let found: Vec<_> = names.iter().flat_map(|name| reached(name, &source(name))).collect();
    assert!(found.is_empty(), "reaches the system:\n{}", found.join("\n"));
}

/// The scan itself: another name for a crate, or a test file without a `mod tests`, does not get past it.
#[test]
fn the_scan_sees_other_names_and_every_test_file() {
    let missed: Vec<_> = [
        ("crates/ui-egui/src/view.rs", "let mut c = arboard::Clipboard::new();"),
        ("crates/ui-egui/src/view.rs", "use arboard as paste;"),
        ("crates/ui-egui/src/view.rs", "use {arboard as paste};"),
        ("crates/ui-egui/src/view.rs", "let n = clipboard_win::raw::seq_num();"),
        ("crates/ui-egui/src/view.rs", "use clipboard_win as board;"),
        ("crates/ui-egui/src/view.rs", "use rfd::{AsyncFileDialog as Panel};"),
        ("crates/ui-egui/src/view.rs", "let pick = dialog.pick_file().await;"),
        ("crates/ui-egui/src/view.rs", "use localpdf_engine::print::spool as jobs;"),
        ("crates/ui-egui/src/view.rs", "use localpdf_engine::print::spool::{\n    submit,\n};"),
        ("crates/ui-egui/src/view.rs", "let access = System(());"),
        ("crates/ui-egui/src/view.rs", "std::process::Command::new(\"explorer.exe\")"),
        ("crates/ui-egui/src/view.rs", "use std::process::Command as Run;"),
        ("crates/ui-egui/src/view.rs", "#[cfg(test)]\nmod tests {\n    app.use_system();"),
        ("crates/ui-egui/src/view.rs", "#[cfg(test)]\nmod more_tests {\n    app.ai.use_user_store();"),
        ("crates/ui-egui/src/view_tests.rs", "app.use_system();"),
        ("crates/ui-egui/tests/it/any.rs", "app.use_system();"),
        ("crates/ui-egui/tests/it/any.rs", "let dir = localpdf_ui_egui::RecoveryStore::default_dir();"),
        ("apps/localpdf/tests/any.rs", "Command::new(env!(\"CARGO_BIN_EXE_localpdf\"))"),
        ("apps/localpdf/src/main.rs", "#[cfg(test)]\nmod tests {\n    let dir = settings_dir();"),
        ("apps/localpdf-cli/tests/it/any.rs", "eframe::storage_dir(\"LocalPDF\")"),
        ("crates/ui-egui/src/view.rs", "let pick = dialog\n    .pick_file\n    ();"),
        ("crates/ui-egui/src/view.rs", "let list = spool ::\n    printers();"),
        ("crates/ui-egui/src/view.rs", "std::process::Command::\n    // The browser.\n    new(\"explorer.exe\")"),
        ("crates/ui-egui/tests/it/any.rs", "app.use_system\n    ();"),
        ("apps/localpdf/src/main.rs", "#[cfg(test)]\nmod tests {\n    let dir = data_dir();"),
    ]
    .into_iter()
    .filter(|(name, text)| reached(name, text).is_empty())
    .collect();
    assert!(missed.is_empty(), "not seen: {missed:#?}");
    let clean = "use std::fmt::Write as _;\n// arboard::\nlet clipboards = rfd::AsyncFileDialog::new();\nlet a = spool::printers_parsed(q);";
    assert_eq!(reached("crates/ui-egui/src/view.rs", clean), Vec::<String>::new());
}

/// The access to the system is made in one place, which only the desktop app's start calls.
#[test]
fn only_the_start_of_the_desktop_app_turns_the_system_on() {
    let system = source(SYSTEM);
    // The type itself, and the one that is made.
    assert_eq!((system.matches("System(())").count(), system.matches("struct System(())").count()), (2, 1), "made more than once");
    assert!(!system.contains("Self(())"), "made under another name");
    let body =
        system.split_once("pub fn use_system(&mut self) {\n").map_or("", |(_, body)| body.split_once("\n    }\n").map_or("", |(body, _)| body));
    assert!(body.contains("Some(System(()))"), "made outside `use_system`");
    let callers: Vec<_> = sources().into_iter().filter(|name| name != SYSTEM && squeezed(&source(name)).contains(".use_system()")).collect();
    assert_eq!(callers, [MAIN]);
}

/// Off Windows, asking for the folder of the settings can make it and copy the person's settings there: `main` asks, and
/// hands the answer to what a test may call.
#[test]
fn only_main_asks_for_the_real_folders() {
    let text = source(MAIN);
    let (before, main) = text.split_once("\nfn main() -> ExitCode {\n").unwrap();
    let (main, after) = main.split_once("\n}\n").unwrap();
    assert!(squeezed(main).contains("settings_dir()") && squeezed(main).contains("data_dir()"));
    for asks in ["settings_dir(", "data_dir("] {
        let rest = squeezed(&format!("{before}\n{after}")).replace("portable::data_dir(", "");
        let elsewhere: Vec<_> = rest.match_indices(asks).filter(|(at, _)| !rest[..*at].ends_with("fn ")).collect();
        assert!(elsewhere.is_empty(), "{asks} is called outside `main`: {elsewhere:?}");
    }
}

/// With `LOCALPDF_CONFIG_DIR` a window on test must find nothing of the person's: whatever names one of their folders
/// asks first for the one folder of the app, and the move of the old name's folders does not run.
#[test]
fn whatever_names_a_folder_of_the_person_asks_first_for_the_one_of_the_variable() {
    for (file, function, folders) in [
        (MAIN, "fn settings_dir()", "Err(e)"),
        (MAIN, "fn migrate_legacy_folders()", "storage_dir("),
        (MAIN, "fn data_dir()", "storage_dir("),
        (INSTANCE, "fn socket_path()", "\n}\n"),
        ("crates/ui-egui/src/recovery.rs", "pub fn default_dir()", "\"LOCALAPPDATA\""),
        ("crates/ui-egui/src/image_pick.rs", "fn clipboard_dir()", "\"LOCALAPPDATA\""),
    ] {
        let text = source(file);
        let before = text.split_once(function).and_then(|(_, body)| body.split_once(folders)).map_or("", |(before, _)| before);
        assert!(before.contains("portable::data_dir()") || before.contains("portable::current()"), "{file}: {function}");
    }
}

/// An updater with neither a stand-in for the network nor its own folders takes the person's `window.lock`, and calls
/// off an update that waits for their window.
#[test]
fn every_updater_but_the_desktop_apps_has_its_own_source_or_folders() {
    let mut real = Vec::new();
    for name in sources() {
        let text = squeezed(&source(&name));
        for (at, _) in text.match_indices("Updater::new(") {
            let statement = text[at..].split([';', '}']).next().unwrap_or_default();
            if !statement.contains(".with_source(") && !statement.contains(".with_paths(") {
                real.push(name.clone());
            }
        }
    }
    assert_eq!(real, [SYSTEM], "the real updater is made here");
}

/// The help test runs the desktop program: only with what prints and exits, before anything of `main` that has an
/// effect.
#[test]
fn the_desktop_program_is_only_run_by_a_test_to_print_and_exit() {
    let help = source("apps/localpdf/tests/help.rs");
    let calls: Vec<_> = help.lines().map(str::trim).filter(|l| l.contains("run(&[")).collect();
    let allowed = ["run(&[flag], ", "run(&[\"missing.pdf\", \"--help\"], ", "run(&[\"--version\"], "];
    assert!(!calls.is_empty() && calls.iter().all(|call| allowed.iter().any(|ok| call.contains(ok))), "{calls:#?}");
    let flags: Vec<_> = help.lines().map(str::trim).filter(|l| l.starts_with("for flag in")).collect();
    assert!(flags.iter().all(|l| matches!(*l, "for flag in [\"--help\", \"-h\"] {" | "for flag in [\"--help\", \"--version\"] {")), "{flags:#?}");
}

/// The command line refuses by name what `set_option` does not know, so the list of names is the one of its `match`.
#[test]
fn the_options_of_the_command_line_are_those_the_app_knows() {
    let text = source("crates/ui-egui/src/lib.rs");
    let body = text.split_once("pub fn set_option(").and_then(|(_, body)| body.split_once("unknown option {other}")).map_or("", |(body, _)| body);
    let arms = body.lines().filter_map(|line| line.strip_prefix("            (\""));
    let mut known: Vec<_> = arms.filter_map(|arm| arm.split('"').next()).collect();
    known.sort_unstable();
    known.dedup();
    assert_eq!(known, crate::OPTIONS);
}

/// An app made by a test has no access to the system, and what asks for it finds nothing and changes nothing.
#[test]
fn an_app_made_by_a_test_has_no_access_to_the_system() {
    let mut app = crate::LocalPDFApp::new();
    assert!(app.system.is_none() && app.printer_source.is_none());
    assert_eq!(app.ai.store(), crate::ai_ui::Store::Detached);
    app.create_from_clipboard();
    assert!(app.views.is_empty(), "read the clipboard");
    app.open_dialog();
    assert!(app.pickers.pending(), "answered like a dialog, as cancelled");
    app.process_picked();
    assert!(!app.pickers.pending() && app.views.is_empty());
}
