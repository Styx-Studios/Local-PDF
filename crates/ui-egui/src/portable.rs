//! Portable mode (#157): a marker file beside the executable ([`MARKERS`]) keeps the settings,
//! log files, crash-recovery autosaves and new digital IDs in `<exe dir>/LocalPDFData`, so a
//! portable copy (on a USB stick, say) writes nothing to `%APPDATA%` or `%LOCALAPPDATA%`. The
//! Windows portable zip ships with `portable.txt`; the MSI doesn't. PhotoCraft uses the same
//! scheme (`photocraft/apps/photocraft/src/app_dirs.rs`).
//!
//! If that folder can't be written (read-only medium, Program Files), portable mode stays off, the
//! per-user folders are used and the app says why.
//!
//! [`CONFIG_DIR_VAR`] comes before all of that (tests, agents, custom setups): everything goes in the
//! folder it names, the marker is not even looked for, nothing is copied or moved there from any other
//! folder, and the app is an instance of its own (`single_instance`). It never falls back to the
//! folders of the person: a folder that can't be written just keeps nothing.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Files beside the executable that switch on portable mode (either one; contents are ignored).
pub const MARKERS: [&str; 2] = ["portable.txt", "LocalPDF.portable"];
/// The data folder created beside the executable in portable mode.
pub const DATA_DIR: &str = "LocalPDFData";

/// The environment variable that names the one folder for everything the app keeps. Empty counts as unset.
pub const CONFIG_DIR_VAR: &str = "LOCALPDF_CONFIG_DIR";

/// The one folder of the app, when it has one, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Portable {
    /// The folder of [`CONFIG_DIR_VAR`], or `<exe dir>/LocalPDFData` when portable mode is on; `None` for the folders
    /// of the person.
    pub dir: Option<PathBuf>,
    /// The folder is the one of [`CONFIG_DIR_VAR`].
    pub from_variable: bool,
    /// Set when a marker was found but its data folder can't be written.
    pub unwritable: Option<Unwritable>,
}

/// A marker was found, but the data folder beside it can't be created or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unwritable {
    pub marker: PathBuf,
    pub folder: PathBuf,
    /// The operating system's error text.
    pub error: String,
}

impl std::fmt::Display for Unwritable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "portable mode is off: {} was found, but {} can't be written ({}); settings are kept in the user folder instead",
            self.marker.display(),
            self.folder.display(),
            self.error
        )
    }
}

/// The folder of this process, resolved once (the check probes the disk).
pub fn current() -> &'static Portable {
    static CURRENT: OnceLock<Portable> = OnceLock::new();
    CURRENT.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        let portable = resolve_with(std::env::var_os(CONFIG_DIR_VAR), exe.as_deref().and_then(Path::parent));
        if let Some(dir) = &portable.dir {
            let why = if portable.from_variable { CONFIG_DIR_VAR } else { "portable mode" };
            log::info!("{why}: settings are kept in {}", dir.display());
        }
        if let Some(unwritable) = &portable.unwritable {
            log::warn!("{unwritable}");
        }
        portable
    })
}

/// The folder of [`CONFIG_DIR_VAR`] or of portable mode; `None` for the folders of the person.
pub fn data_dir() -> Option<&'static Path> {
    current().dir.as_deref()
}

/// The folder `variable` ([`CONFIG_DIR_VAR`]) names, or else what [`resolve`] finds.
pub fn resolve_with(variable: Option<OsString>, exe_dir: Option<&Path>) -> Portable {
    let Some(dir) = variable.filter(|dir| !dir.is_empty()).map(PathBuf::from) else { return resolve(exe_dir) };
    // A relative one counts from where the app was started. Ignored, it would send whoever asked for a folder of their
    // own to the folders of the person.
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    Portable { dir: Some(dir), from_variable: true, unwritable: None }
}

/// Look for a marker in `exe_dir` and, when one is there, create its data folder beside it.
pub fn resolve(exe_dir: Option<&Path>) -> Portable {
    let Some((exe_dir, marker)) = exe_dir.and_then(|d| find_marker(d).map(|m| (d, m))) else {
        return Portable::default();
    };
    let folder = exe_dir.join(DATA_DIR);
    match ensure_writable(&folder) {
        Ok(()) => Portable { dir: Some(folder), ..Portable::default() },
        Err(e) => Portable { unwritable: Some(Unwritable { marker, folder, error: e.to_string() }), ..Portable::default() },
    }
}

/// The first marker file in `exe_dir`, if any. A folder with a marker's name is not a marker.
pub fn find_marker(exe_dir: &Path) -> Option<PathBuf> {
    MARKERS.iter().map(|m| exe_dir.join(m)).find(|p| p.is_file())
}

/// Create `dir` and prove a file can be written in it (a folder can exist yet be read-only).
fn ensure_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(".write-test");
    std::fs::write(&probe, b"")?;
    // A leftover probe is harmless; don't fail portable mode over it.
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = crate::test_temp::temp_dir().join(format!("localpdf-portable-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn no_marker_leaves_portable_mode_off() {
        let exe = temp("off");
        assert_eq!(resolve(Some(&exe)), Portable::default());
        assert!(!exe.join(DATA_DIR).exists(), "no data folder without a marker");
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn either_marker_keeps_the_data_beside_the_exe() {
        for marker in MARKERS {
            let exe = temp("on");
            std::fs::write(exe.join(marker), b"").unwrap();
            let p = resolve(Some(&exe));
            assert_eq!(p.unwritable, None, "{marker}");
            let dir = p.dir.unwrap();
            assert_eq!(dir, exe.join(DATA_DIR));
            assert!(dir.is_dir(), "the data folder is created");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "the write probe is removed");
            let _ = std::fs::remove_dir_all(&exe);
        }
    }

    #[test]
    fn an_existing_data_folder_is_reused() {
        let exe = temp("reuse");
        std::fs::write(exe.join("portable.txt"), b"LocalPDF portable mode").unwrap();
        std::fs::create_dir_all(exe.join(DATA_DIR)).unwrap();
        std::fs::write(exe.join(DATA_DIR).join("app.ron"), b"()").unwrap();
        assert_eq!(resolve(Some(&exe)).dir, Some(exe.join(DATA_DIR)));
        assert_eq!(std::fs::read(exe.join(DATA_DIR).join("app.ron")).unwrap(), b"()", "existing settings are kept");
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn a_marker_folder_is_not_a_marker() {
        let exe = temp("dir-marker");
        std::fs::create_dir_all(exe.join("portable.txt")).unwrap();
        assert_eq!(resolve(Some(&exe)), Portable::default());
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn unwritable_data_folder_turns_portable_mode_off_and_says_why() {
        let exe = temp("unwritable");
        std::fs::write(exe.join("portable.txt"), b"").unwrap();
        // A file where the data folder should go: it can't be created, on every platform.
        std::fs::write(exe.join(DATA_DIR), b"in the way").unwrap();
        let p = resolve(Some(&exe));
        assert_eq!(p.dir, None);
        let unwritable = p.unwritable.unwrap();
        assert_eq!(unwritable.marker, exe.join("portable.txt"));
        assert_eq!(unwritable.folder, exe.join(DATA_DIR));
        let message = unwritable.to_string();
        assert!(message.contains("portable mode is off") && message.contains("can't be written"), "{message}");
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn the_variable_comes_before_a_marker_which_is_not_even_looked_for() {
        let exe = temp("variable");
        std::fs::write(exe.join("portable.txt"), b"").unwrap();
        let asked = exe.join("a folder of a test");
        let found = resolve_with(Some(asked.clone().into_os_string()), Some(&exe));
        assert_eq!(found, Portable { dir: Some(asked.clone()), from_variable: true, unwritable: None });
        assert!(!exe.join(DATA_DIR).exists() && !asked.exists(), "neither folder is made just to know");
        // Unset, or set to nothing: the marker decides, as before.
        for unset in [None, Some(OsString::new())] {
            assert_eq!(resolve_with(unset, Some(&exe)), Portable { dir: Some(exe.join(DATA_DIR)), ..Portable::default() });
        }
        let _ = std::fs::remove_dir_all(&exe);
    }

    #[test]
    fn a_variable_that_is_not_a_full_path_never_leads_to_the_folders_of_the_person() {
        let found = resolve_with(Some("a test/of mine".into()), None);
        assert!(found.from_variable && found.dir.is_some_and(|dir| dir.is_absolute() && dir.ends_with("a test/of mine")));
    }

    #[test]
    fn no_exe_dir_leaves_portable_mode_off() {
        assert_eq!(resolve(None), Portable::default());
    }
}
