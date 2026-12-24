//! The language of the interface before there is a window: what the person reads when no graphics can open one
//! (`graphics` in `main.rs`) comes before the app and its settings.

use std::collections::HashMap;
use std::path::Path;

use localpdf_ui_egui::i18n::Lang;

/// The language the app would open in: `--language`, or else the one saved in `app.ron` of `settings`, or else the
/// system's.
pub fn before_the_window(settings: Option<&Path>, options: &[(String, String)]) -> Lang {
    let asked = options.iter().rev().filter(|(key, _)| key == "language").find_map(|(_, value)| known(value));
    Lang::from_pref(asked.or_else(|| saved(&settings?.join("app.ron"))).unwrap_or(localpdf_ui_egui::i18n::AUTO))
}

fn known(pref: &str) -> Option<&'static str> {
    localpdf_ui_egui::i18n::normalize_pref(pref)
}

/// The language in the preferences file, which eframe writes: a table whose `localpdf` is the app's own JSON. Whatever
/// can't be read is as if it weren't there, as for the app that opens.
fn saved(file: &Path) -> Option<&'static str> {
    let text = std::fs::read_to_string(file).ok()?;
    let table: HashMap<String, String> = ron::from_str(&text).ok()?;
    let app = table.get("localpdf").or_else(|| table.get(crate::LEGACY_STORAGE_KEY))?;
    let app: serde_json::Value = serde_json::from_str(app).ok()?;
    known(app.get("language")?.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("localpdf-language-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        /// The preferences file as eframe leaves it, with `app` under `key`.
        fn save(&self, key: &str, app: String) {
            let table = HashMap::from([(key.to_string(), app), ("window".to_string(), "(size: 1)".to_string())]);
            std::fs::write(self.0.join("app.ron"), ron::ser::to_string_pretty(&table, Default::default()).unwrap()).unwrap();
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            if let Err(why) = std::fs::remove_dir_all(&self.0) {
                eprintln!("left behind: {} ({why})", self.0.display());
            }
        }
    }

    fn option(value: &str) -> Vec<(String, String)> {
        vec![("page".into(), "2".into()), ("language".into(), value.into())]
    }

    #[test]
    fn the_language_is_the_one_the_app_saved_unless_the_command_line_says_another() {
        let folder = Folder::new("saved");
        let code = |options: &[(String, String)]| before_the_window(Some(&folder.0), options).code();
        let system = Lang::from_pref(localpdf_ui_egui::i18n::AUTO).code();
        assert_eq!(code(&[]), system, "no file yet");
        // What the app itself saves, whichever way it writes it.
        let mut app = localpdf_ui_egui::LocalPDFApp::new();
        for (language, key) in [("pt-br", "localpdf"), ("ja", crate::LEGACY_STORAGE_KEY)] {
            app.set_option("language", language).unwrap();
            folder.save(key, app.persist());
            assert_eq!(code(&[]), language);
        }
        assert_eq!(code(&option("de")), "de");
        assert_eq!(code(&option("nonsense")), "ja", "an unknown one changes nothing, as in the app");
        assert_eq!(before_the_window(None, &option("de")).code(), "de");
    }

    #[test]
    fn a_preferences_file_that_cant_be_read_leaves_the_language_of_the_system() {
        let folder = Folder::new("broken");
        let system = Lang::from_pref(localpdf_ui_egui::i18n::AUTO);
        for text in ["", "{", "{\"localpdf\": \"{\"}", "{\"localpdf\": \"{}\"}", "{\"localpdf\": \"{\\\"language\\\": 3}\"}"] {
            std::fs::write(folder.0.join("app.ron"), text).unwrap();
            assert!(before_the_window(Some(&folder.0), &[]) == system, "{text}");
        }
    }
}
