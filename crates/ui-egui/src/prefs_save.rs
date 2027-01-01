//! Preferences go to the disk soon after they change, and not only with eframe's save at the exit: the app that is killed,
//! or whose machine goes down, starts again as it was left.
//!
//! What is written and how is eframe's: the whole of [`LocalPDFApp::persist`] under its key, through a temporary file and a
//! rename.

use std::time::Duration;

use web_time::Instant;

use crate::LocalPDFApp;

/// How long after the last click or key what changed is looked for. A slider or a name being typed is written once.
const QUIET: Duration = Duration::from_millis(300);

/// The key eframe keeps the app's state under.
pub(crate) const KEY: &str = "localpdf";

/// The places in the documents: they change with every scroll, and are only worth the save at the exit.
const PLACES: [&str; 2] = ["last_views", "last_session"];

#[derive(Default)]
pub(crate) struct PrefsSave {
    /// When to look, once something was clicked or typed. Not in egui's time, which stands still while the window is
    /// minimized.
    due: Option<Instant>,
    /// The time of the input last read. With the window minimized the app runs without a pass, and egui still has the
    /// events and the buttons of the last one.
    read: Option<f64>,
    /// What was last written, without the places.
    written: Option<serde_json::Value>,
}

fn without_places(persisted: &str) -> Option<serde_json::Value> {
    let mut value: serde_json::Value = serde_json::from_str(persisted).ok()?;
    let keys = value.as_object_mut()?;
    for place in PLACES {
        keys.remove(place);
    }
    Some(value)
}

impl LocalPDFApp {
    /// Each frame: writes the preferences to `storage` when they changed and nobody is at them any more.
    pub(crate) fn save_changed_preferences(&mut self, ctx: &egui::Context, storage: Option<&mut (dyn eframe::Storage + 'static)>) {
        self.save_changed_preferences_at(ctx, storage, Instant::now());
    }

    fn save_changed_preferences_at(&mut self, ctx: &egui::Context, storage: Option<&mut (dyn eframe::Storage + 'static)>, now: Instant) {
        let Some(storage) = storage else { return };
        let (time, touched) = ctx.input(|i| {
            let touched = i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut)
                    || matches!(e, egui::Event::PasteImage(_) | egui::Event::PointerButton { .. } | egui::Event::AccessKitActionRequest(_))
            });
            (i.time, touched || i.pointer.any_down())
        });
        if self.prefs_save.read.replace(time) != Some(time) && touched {
            self.prefs_save.due = Some(now + QUIET);
        }
        let Some(due) = self.prefs_save.due else { return };
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.prefs_save.due = None;
        let persisted = self.persist();
        let preferences = without_places(&persisted);
        if preferences == self.prefs_save.written {
            return;
        }
        storage.set_string(KEY, persisted);
        storage.flush();
        self.prefs_save.written = preferences;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use egui::{Event, Key, Modifiers, PointerButton, RawInput, pos2};

    use super::*;

    /// What reached the disk, in the order it did.
    #[derive(Default)]
    struct Disk {
        kept: Option<String>,
        written: Vec<String>,
    }

    impl eframe::Storage for Disk {
        fn get_string(&self, _key: &str) -> Option<String> {
            self.kept.clone()
        }

        fn set_string(&mut self, key: &str, value: String) {
            assert_eq!(key, KEY);
            self.kept = Some(value);
        }

        fn remove_string(&mut self, _key: &str) {
            self.kept = None;
        }

        fn flush(&mut self) {
            self.written.extend(self.kept.clone());
        }
    }

    /// The clock of the tests, `seconds` after they began.
    fn at(seconds: f64) -> Instant {
        static BEGAN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *BEGAN.get_or_init(Instant::now) + Duration::from_secs_f64(seconds)
    }

    fn frame(app: &mut LocalPDFApp, ctx: &egui::Context, disk: &mut Disk, time: f64, events: Vec<Event>) {
        let input = RawInput { time: Some(time), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.save_changed_preferences_at(ui.ctx(), Some(&mut *disk), at(time)));
        output.textures_delta.clear();
    }

    fn button(pressed: bool) -> Event {
        Event::PointerButton { pos: pos2(5.0, 5.0), button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }

    /// The disk after the first look, which writes what the app started with.
    fn started() -> (LocalPDFApp, egui::Context, Disk) {
        let (mut app, ctx, mut disk) = (LocalPDFApp::new(), egui::Context::default(), Disk::default());
        frame(&mut app, &ctx, &mut disk, 1.0, vec![button(true), button(false)]);
        frame(&mut app, &ctx, &mut disk, 2.0, Vec::new());
        assert_eq!(disk.written.len(), 1);
        (app, ctx, disk)
    }

    #[test]
    fn a_language_chosen_is_on_the_disk_without_any_exit() {
        let (mut app, ctx, mut disk) = started();
        frame(&mut app, &ctx, &mut disk, 3.0, vec![button(true), button(false)]);
        app.set_option("language", "ja").unwrap();
        frame(&mut app, &ctx, &mut disk, 3.1, Vec::new());
        assert_eq!(disk.written.len(), 1, "somebody may still be at it");
        frame(&mut app, &ctx, &mut disk, 3.35, Vec::new());
        assert_eq!(disk.written.len(), 2);
        let mut next = LocalPDFApp::new();
        next.restore(&disk.written[1]);
        assert_eq!(next.language, "ja");
        // Nothing else changed: clicks and keys alone write nothing.
        frame(&mut app, &ctx, &mut disk, 4.0, vec![Event::Text("x".into())]);
        frame(&mut app, &ctx, &mut disk, 5.0, Vec::new());
        assert_eq!(disk.written.len(), 2);
    }

    #[test]
    fn a_slider_dragged_is_written_once_when_it_is_let_go() {
        let (mut app, ctx, mut disk) = started();
        frame(&mut app, &ctx, &mut disk, 3.0, vec![button(true)]);
        for step in 1..20 {
            app.combine_zoom = 1.0 + step as f32 / 100.0;
            frame(&mut app, &ctx, &mut disk, 3.0 + f64::from(step), Vec::new());
        }
        assert_eq!(disk.written.len(), 1, "still held");
        frame(&mut app, &ctx, &mut disk, 23.0, vec![button(false)]);
        frame(&mut app, &ctx, &mut disk, 24.0, Vec::new());
        assert_eq!(disk.written.len(), 2);
    }

    /// A choice made right before the window is minimized: from there on the app runs without passes, where egui's clock and
    /// its events are the ones of the last pass. It is written once, and then nothing keeps the app awake.
    #[test]
    fn a_choice_made_before_the_window_is_minimized_is_written_once() {
        let (mut app, ctx, mut disk) = started();
        app.set_option("language", "ja").unwrap();
        // The button is still down as far as egui knows.
        frame(&mut app, &ctx, &mut disk, 3.0, vec![button(true)]);
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let mut minimized = |app: &mut LocalPDFApp, time: f64| {
            asked.store(0, Ordering::Relaxed);
            let _ = ctx.run_logic(&RawInput::default(), |ctx| app.save_changed_preferences_at(ctx, Some(&mut disk), at(time)));
            (asked.load(Ordering::Relaxed) > 0, disk.written.len())
        };
        assert_eq!(minimized(&mut app, 3.1), (true, 1), "asks to run again when it is time");
        assert_eq!(minimized(&mut app, 3.35), (false, 2), "written");
        assert_eq!(minimized(&mut app, 4.0), (false, 2), "and left alone");
        // Back on the screen, a click counts again.
        app.set_option("language", "de").unwrap();
        frame(&mut app, &ctx, &mut disk, 5.0, vec![button(false)]);
        frame(&mut app, &ctx, &mut disk, 6.0, Vec::new());
        assert_eq!(disk.written.len(), 3);
    }

    /// Turning pages is no change of preference: the disk is left alone.
    #[test]
    fn the_place_in_a_document_waits_for_the_exit() {
        let (mut app, ctx, mut disk) = started();
        app.reopen_last_session = true;
        let path = crate::test_temp::temp_dir().join("form.pdf");
        std::fs::write(&path, include_bytes!("../tests/data/form.pdf")).unwrap();
        let path = path.to_string_lossy().into_owned();
        app.open_bytes("form.pdf", Some(path), include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
        frame(&mut app, &ctx, &mut disk, 3.0, vec![button(true), button(false)]);
        frame(&mut app, &ctx, &mut disk, 4.0, Vec::new());
        assert_eq!(disk.written.len(), 2, "the file is a recent one now");
        let before = app.persist();
        app.views[0].set_zoom(3.0);
        assert_ne!(app.persist(), before, "the place is part of what is kept");
        let key = Event::Key { key: Key::PageDown, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        frame(&mut app, &ctx, &mut disk, 5.0, vec![key]);
        frame(&mut app, &ctx, &mut disk, 6.0, Vec::new());
        assert_eq!(disk.written.len(), 2);
    }
}
