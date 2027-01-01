//! The way to the system of the person at the window: their clipboard, their printers, the native file dialogs, the
//! certificate store, the file manager, the app's own folders and the updater's.
//!
//! An app is made without it ([`LocalPDFApp::new`]), and only the start of the desktop app turns it on
//! ([`LocalPDFApp::use_system`]). What reaches the system is here and takes a [`System`], which nothing else can make:
//! an app made by a test finds nothing and changes nothing. `system_tests.rs` holds the sources to it.

use std::path::{Path, PathBuf};

use localpdf_engine::print::spool;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use localpdf_engine::sign;
use localpdf_engine::sign::DigitalId;

use crate::LocalPDFApp;
use crate::create_ui::Clip;
use crate::pickers::Ask;

/// What an app with no access to the system says when it is asked for something that needs it.
const NO_ACCESS: &str = "This window has no access to the system";

/// Leave to use the system. Made in one place, [`LocalPDFApp::use_system`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct System(());

impl LocalPDFApp {
    /// Gives the app the person's clipboard, printers, file dialogs, certificates, AI connections and updates. Called
    /// by the start of the desktop app, and by no test.
    pub fn use_system(&mut self) {
        let system = Some(System(()));
        self.system = system;
        self.updates.use_system();
        self.printer_source = Some(std::sync::Arc::new(spool::printers));
        self.ai.use_user_store();
    }
}

/// The updater of the desktop app: the network, and the app's folder of downloads with its `window.lock`.
pub(crate) fn updater() -> craft_update::updater::Updater {
    craft_update::updater::Updater::new(&craft_update::suite::LOCALPDF, env!("CARGO_PKG_VERSION"))
}

/// Another program has the clipboard open, so nobody else can read or change it: it says nothing about what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardBusy;

impl ClipboardBusy {
    pub(crate) fn message(self) -> &'static str {
        tl!("Another program is using the clipboard. Try again.")
    }
}

/// How many more times a busy clipboard is read, and the wait before each. The window waits too, so it is short: `arboard`
/// itself tries for some 25 ms each time.
const CLIPBOARD_RETRIES: usize = 3;
const CLIPBOARD_WAIT: std::time::Duration = std::time::Duration::from_millis(30);

/// What a read of one kind found: nothing of that kind is no error.
fn found<T>(read: Result<T, arboard::Error>) -> Result<Option<T>, ClipboardBusy> {
    match read {
        Ok(there) => Ok(Some(there)),
        Err(arboard::Error::ClipboardOccupied) => Err(ClipboardBusy),
        Err(_) => Ok(None),
    }
}

fn read(cb: &mut arboard::Clipboard) -> Result<Option<Clip>, ClipboardBusy> {
    if let Some(img) = found(cb.get_image())? {
        return Ok(Some(Clip::Image { width: img.width, height: img.height, rgba: img.bytes.into_owned() }));
    }
    if let Some(text) = found(cb.get_text())?.filter(|text| !text.trim().is_empty()) {
        return Ok(Some(Clip::Text(text)));
    }
    Ok(found(cb.get().file_list())?.filter(|files| !files.is_empty()).map(Clip::Files))
}

/// Why the clipboard was not changed.
fn refusal(e: arboard::Error) -> String {
    match e {
        arboard::Error::ClipboardOccupied => ClipboardBusy.message().to_owned(),
        e => e.to_string(),
    }
}

impl System {
    /// An image on the clipboard, or else its text, or else the files copied.
    pub(crate) fn read_clipboard(self) -> Result<Option<Clip>, ClipboardBusy> {
        let Ok(mut cb) = arboard::Clipboard::new() else { return Ok(None) };
        let mut tries = 0;
        loop {
            match read(&mut cb) {
                Err(ClipboardBusy) if tries < CLIPBOARD_RETRIES => {
                    tries += 1;
                    std::thread::sleep(CLIPBOARD_WAIT);
                }
                found => return found,
            }
        }
    }

    /// Leaves the clipboard with nothing.
    pub(crate) fn empty_clipboard(self) -> Result<(), String> {
        arboard::Clipboard::new().and_then(|mut c| c.clear()).map_err(refusal)
    }

    /// How many times the clipboard changed since the person signed in, whichever program did it. Only Windows counts.
    pub(crate) fn clipboard_count(self) -> Option<u32> {
        #[cfg(windows)]
        return clipboard_win::raw::seq_num().map(std::num::NonZeroU32::get);
        #[cfg(not(windows))]
        None
    }

    /// Puts a picture on the clipboard.
    pub(crate) fn copy_image(self, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
        let img = arboard::ImageData { width: width as usize, height: height as usize, bytes: std::borrow::Cow::Borrowed(rgba) };
        arboard::Clipboard::new().and_then(|mut c| c.set_image(img)).map_err(refusal)
    }

    /// Puts `bytes` on the clipboard as a file called `name`, kept in the app's own clipboard folder.
    pub(crate) fn copy_file(self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let dir = crate::image_pick::clipboard_dir().ok_or("there is no folder for the copied file")?;
        let path = crate::image_pick::write_clipboard_file(&dir, name, bytes)?;
        arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[path])).map_err(refusal)
    }

    /// Shows a native file dialog. On macOS the call itself shows it, so it is made on the main thread; the future only
    /// waits for the answer, which is empty when the person cancels.
    pub(crate) fn show_dialog(self, ask: Ask) -> std::pin::Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>> {
        let one = |h: Option<rfd::FileHandle>| h.map(|h| h.path().to_path_buf()).into_iter().collect::<Vec<_>>();
        match ask {
            Ask::File(d) => {
                let pick = d.pick_file();
                Box::pin(async move { one(pick.await) })
            }
            Ask::Folder(d) => {
                let pick = d.pick_folder();
                Box::pin(async move { one(pick.await) })
            }
            Ask::Save(d) => {
                let pick = d.save_file();
                Box::pin(async move { one(pick.await) })
            }
            Ask::Files(d) => {
                let pick = d.pick_files();
                Box::pin(async move { pick.await.unwrap_or_default().into_iter().map(|h| h.path().to_path_buf()).collect() })
            }
        }
    }

    /// The Keychain's signing identities.
    #[cfg(target_os = "macos")]
    pub(crate) fn keychain_ids(self) -> Result<Vec<DigitalId>, sign::SignError> {
        sign::keychain::identities(None)
    }

    /// The signing identities of the Windows certificate store.
    #[cfg(target_os = "windows")]
    pub(crate) fn windows_ids(self) -> Result<sign::windows::Listing, sign::SignError> {
        sign::windows::list()
    }

    /// Where new digital IDs are saved: next to the recovery folder (`…/LocalPDF/Digital IDs`, or
    /// `LocalPDFData/Digital IDs` in portable mode).
    pub(crate) fn id_dir(self) -> Option<PathBuf> {
        crate::recovery::RecoveryStore::default_dir().and_then(|d| d.parent().map(|p| p.join("Digital IDs")))
    }
}

/// The driver options of `printer`, in the language `lang`; none without access.
pub(crate) fn printer_options(system: Option<System>, printer: &str, lang: &str) -> Vec<spool::PrinterOption> {
    if system.is_none() {
        return Vec::new();
    }
    spool::printer_options_in(printer, lang)
}

/// Sends `bytes` to the printer of `job`, counting the sheets as the spooler takes them.
pub(crate) fn print(system: Option<System>, bytes: &[u8], job: &spool::Job, sent: &mut dyn FnMut(usize, usize)) -> Result<String, String> {
    system.ok_or(NO_ACCESS)?;
    spool::submit_with_progress(bytes, job, sent).map_err(|e| e.to_string())
}

/// Opens the driver's own preferences for `printer`.
pub(crate) fn open_printer_preferences(system: Option<System>, printer: &str) -> Result<(), String> {
    system.ok_or(NO_ACCESS)?;
    spool::open_printer_preferences(printer).map_err(|e| e.to_string())
}

/// A Keychain identity by its `keychain:` reference.
pub(crate) fn keychain_id(system: Option<System>, reference: &str) -> Result<DigitalId, String> {
    system.ok_or_else(|| format!("{reference}: {NO_ACCESS} (Keychain)"))?;
    #[cfg(target_os = "macos")]
    return sign::keychain::find(reference).map_err(|e| e.to_string());
    #[cfg(not(target_os = "macos"))]
    Err(format!("{reference}: Keychain identities are only available on macOS"))
}

/// A Windows store identity by its `windows:` reference.
pub(crate) fn windows_id(system: Option<System>, reference: &str) -> Result<DigitalId, String> {
    system.ok_or_else(|| format!("{reference}: {NO_ACCESS} (Windows certificate store)"))?;
    #[cfg(target_os = "windows")]
    return sign::windows::find(reference).map_err(|e| e.to_string());
    #[cfg(not(target_os = "windows"))]
    Err(format!("{reference}: Windows certificate store identities are only available on Windows"))
}

/// Shows `path` in the file manager of the system.
pub(crate) fn reveal(system: Option<System>, path: &Path) -> Result<(), String> {
    system.ok_or(NO_ACCESS)?;
    crate::tab_context::reveal(path, |program, args| process(program, args).output().map(|o| o.status.success()).map_err(|e| e.to_string()))
}

/// The process that runs `program` with `args`. Windows: `reveal_command` already quotes what
/// Explorer needs quoted, and Rust's own quoting of an argument with a space breaks `/select,`
/// (#2579), so the arguments go on the command line as written.
pub(crate) fn process(program: &str, args: &[std::ffi::OsString]) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        for arg in args {
            command.raw_arg(arg);
        }
    }
    #[cfg(not(windows))]
    command.args(args);
    command
}
