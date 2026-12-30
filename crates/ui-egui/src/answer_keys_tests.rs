//! A key held down answers no question that comes up while it is down, and a short press answers the one on the screen.

use std::path::{Path, PathBuf};

use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use localpdf_engine::Edit;

use super::*;
use crate::{CloseRequest, Dialog, LocalPDFApp};

type App = Harness<'static, LocalPDFApp>;

/// The app with `documents` files open, each on the disk and changed since.
fn changed(documents: usize) -> (App, Vec<PathBuf>) {
    let folder = crate::test_temp::temp_dir();
    let files: Vec<PathBuf> = (0..documents).map(|n| folder.join(format!("form-{n}.pdf"))).collect();
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    for file in &files {
        std::fs::write(file, ORIGINAL).unwrap();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        app.open_bytes(&name, Some(file.to_string_lossy().into_owned()), ORIGINAL.to_vec()).unwrap();
        assert!(app.apply_edit(Edit::RotatePages { pages: vec![0], degrees: 90 }));
    }
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    (h, files)
}

const ORIGINAL: &[u8] = include_bytes!("../tests/data/form.pdf");

fn untouched(file: &Path) -> bool {
    std::fs::read(file).unwrap() == ORIGINAL
}

/// The key goes down and stays down: the system repeats it.
fn hold(h: &mut App, modifiers: Modifiers, key: Key) {
    for _ in 0..6 {
        h.key_down_modifiers(modifiers, key);
        h.run_steps(1);
    }
}

fn let_go(h: &mut App, modifiers: Modifiers, key: Key) {
    h.key_up_modifiers(modifiers, key);
    h.run_steps(2);
}

const ANSWERS: [(Modifiers, Key); 4] =
    [(Modifiers::NONE, Key::Enter), (Modifiers::NONE, Key::Space), (Modifiers::ALT, Key::D), (Modifiers::ALT, Key::N)];

#[test]
fn a_key_already_down_does_not_answer_the_question_about_saving() {
    for (modifiers, key) in ANSWERS {
        let (mut h, files) = changed(1);
        h.key_down_modifiers(modifiers, key);
        h.run_steps(1);
        h.state_mut().request_close_tab(0);
        hold(&mut h, modifiers, key);
        assert!(h.state().close_request.is_some() && h.state().views.len() == 1, "{key:?} held answered by itself");
        assert!(untouched(&files[0]), "{key:?} held saved over the file");
        let_go(&mut h, modifiers, key);
        assert!(h.state().close_request.is_some(), "letting {key:?} go answered");
        // A press of its own does answer: Enter and Space save, the letters do not.
        h.key_press_modifiers(modifiers, key);
        h.run_steps(3);
        assert!(h.state().close_request.is_none() && h.state().views.is_empty(), "{key:?} does nothing any more");
        assert_eq!(untouched(&files[0]), modifiers == Modifiers::ALT, "{key:?}");
    }
}

/// One press, one tab: Ctrl+W held doesn't go on to the document behind. Undo, a step at a time, does go on.
#[test]
fn a_shortcut_held_runs_once_unless_it_goes_by_steps() {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    for name in ["a.pdf", "b.pdf", "c.pdf"] {
        app.open_bytes(name, None, ORIGINAL.to_vec()).unwrap();
    }
    let mut h = Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    hold(&mut h, Modifiers::COMMAND, Key::W);
    assert_eq!(h.state().views.len(), 2, "Ctrl+W held");
    let_go(&mut h, Modifiers::COMMAND, Key::W);
    h.key_press_modifiers(Modifiers::COMMAND, Key::W);
    h.run_steps(2);
    assert_eq!(h.state().views.len(), 1, "and pressed again");
    for _ in 0..3 {
        assert!(h.state_mut().apply_edit(Edit::RotatePages { pages: vec![0], degrees: 90 }));
    }
    hold(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(h.state().session.get(h.state().views[0].id).unwrap().can_undo(), None, "Ctrl+Z held");
}

/// Ctrl+Enter in the JavaScript console runs the script once, however long it is held.
#[test]
fn a_script_runs_once_a_press() {
    let (mut h, _files) = changed(1);
    assert!(h.state_mut().execute("tools.js_console"));
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::MultilineTextInput).focus();
    h.run_steps(2);
    h.state_mut().js_console.input = "console.println('ran')".into();
    let runs = |h: &App| h.state().js_console.log.iter().filter(|line| *line == "ran").count();
    hold(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(runs(&h), 1);
    let_go(&mut h, Modifiers::COMMAND, Key::Enter);
    h.state_mut().js_console.input = "console.println('ran')".into();
    h.key_press_modifiers(Modifiers::COMMAND, Key::Enter);
    h.run_steps(2);
    assert_eq!(runs(&h), 2);
}

#[test]
fn a_key_held_on_one_question_does_not_answer_the_next() {
    for (modifiers, key) in ANSWERS {
        let (mut h, files) = changed(2);
        assert!(!h.state_mut().request_quit(&egui::Context::default()));
        h.run_steps(3);
        hold(&mut h, modifiers, key);
        assert_eq!(h.state().views.len(), 1, "{key:?}: one press, one answer");
        assert_eq!(h.state().close_request, Some(CloseRequest::Quit), "{key:?}: the other file is still asked about");
        assert!(untouched(&files[1]), "{key:?} held saved over a file nobody was asked about");
    }
}

#[test]
fn escape_held_does_not_cancel_a_question_that_comes_up_after_it() {
    let (mut h, _files) = changed(1);
    h.key_down(Key::Escape);
    h.run_steps(1);
    h.state_mut().request_close_tab(0);
    hold(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().close_request.is_some());
    let_go(&mut h, Modifiers::NONE, Key::Escape);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().close_request.is_none() && h.state().views.len() == 1);
}

/// The question changes nothing under a dialog that is over it, and takes the keyboard back with the key let go.
#[test]
fn a_question_with_another_over_it_hears_nothing() {
    let (mut h, files) = changed(1);
    h.state_mut().request_close_tab(0);
    h.run_steps(3);
    h.state_mut().dialog = Some(Dialog::About);
    h.run_steps(3);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().close_request.is_some() && untouched(&files[0]));
    hold(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().dialog.is_none() && h.state().close_request.is_some(), "one Escape closed two");
}

/// Opened by Enter on a button (Redact all, a row of a menu), the dialog that cannot be undone by reading it later.
#[test]
fn enter_held_does_not_apply_the_redactions_it_asked_about() {
    let (mut h, _files) = changed(1);
    let mark = h.state().redact_prefs.mark(0, vec![localpdf_engine::rect_quad([10.0, 10.0, 90.0, 60.0])], "T");
    assert!(h.state_mut().apply_edit(mark));
    let marks = |h: &App| h.state().session.get(h.state().views[0].id).unwrap().redaction_marks();
    h.key_down(Key::Enter);
    h.run_steps(1);
    assert!(h.state_mut().execute("redact.apply"));
    // egui measures a new modal in its first pass, and shows it in the next one.
    h.run_steps(2);
    assert_eq!(h.state().dialog, Some(Dialog::RedactApply));
    h.get_by_label("Apply").focus();
    hold(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!((h.state().dialog, marks(&h)), (Some(Dialog::RedactApply), 1), "applied by the key that asked");
    let_go(&mut h, Modifiers::NONE, Key::Enter);
    h.get_by_label("Apply").focus();
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!((h.state().dialog, marks(&h)), (None, 0), "Enter on the button is its click");
}

#[test]
fn enter_on_a_focused_button_is_that_button_and_not_the_default_answer() {
    let (mut h, files) = changed(1);
    h.state_mut().request_close_tab(0);
    h.run_steps(3);
    h.key_press(Key::ArrowLeft);
    h.run_steps(2);
    assert!(h.get_by_label("Cancel").accesskit_node().is_focused());
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.state().close_request.is_none() && h.state().views.len() == 1 && untouched(&files[0]));
}

#[test]
fn enter_held_in_a_text_of_many_lines_goes_on_writing_lines() {
    let (mut h, _files) = changed(1);
    h.state_mut().redact_search.mode = crate::redact_ui::SearchMode::Words;
    h.state_mut().dialog = Some(Dialog::RedactSearch);
    h.run_steps(3);
    h.get_by_label("Words or phrases to redact").focus();
    h.run_steps(2);
    hold(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().redact_search.words.matches('\n').count(), 6);
    assert_eq!(h.state().dialog, Some(Dialog::RedactSearch));
}

// ── The rule by itself ───────────────────────────────────────────────────────────────────────────────────────

fn key(key: Key, pressed: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }
}

/// A pass at `time`: how many presses of Enter were left for the app.
fn pass(ctx: &Context, time: f64, events: Vec<Event>, after_dialog: bool) -> usize {
    let mut left = 0;
    let input = egui::RawInput { time: Some(time), events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| {
        begin_pass(ui.ctx(), after_dialog);
        left = ui.input(|i| i.events.iter().filter(|e| matches!(e, Event::Key { key: Key::Enter, pressed: true, .. })).count());
    });
    output.textures_delta.clear();
    left
}

const AWAY: Event = Event::WindowFocused(false);
const BACK: Event = Event::WindowFocused(true);

#[test]
fn the_enter_that_closed_a_system_dialog_is_no_press_until_it_goes_up() {
    let ctx = Context::default();
    pass(&ctx, 1.0, vec![key(Key::Enter, true), key(Key::Enter, false), AWAY], false);
    // The window has the keyboard back, and egui takes the repeats of the key for new presses.
    for (time, events, told) in [(9.0, vec![BACK], true), (9.6, vec![key(Key::Enter, true)], false), (9.7, vec![key(Key::Enter, true)], false)] {
        assert_eq!(pass(&ctx, time, events, told), 0, "at {time}");
    }
    assert_eq!(pass(&ctx, 9.8, vec![key(Key::Enter, false), key(Key::Enter, true)], false), 1, "it went up");
}

#[test]
fn an_enter_long_after_a_system_dialog_is_a_press() {
    let ctx = Context::default();
    pass(&ctx, 1.0, vec![BACK], true);
    pass(&ctx, 1.1, Vec::new(), false);
    assert_eq!(pass(&ctx, 1.1 + LEFT_DOWN + 0.1, vec![key(Key::Enter, true)], false), 1);
    // Coming back from anywhere else says nothing of the key.
    pass(&ctx, 9.0, vec![key(Key::Enter, false), AWAY], false);
    assert_eq!(pass(&ctx, 9.1, vec![BACK, key(Key::Enter, true)], false), 1);
}

#[test]
fn a_release_the_window_only_reports_as_it_loses_the_keyboard_is_none() {
    let up = key(Key::Enter, false);
    assert!(loses_the_keyboard(&[AWAY]) && loses_the_keyboard(&[up.clone(), AWAY]));
    assert!(!loses_the_keyboard(&[]) && !loses_the_keyboard(&[up, key(Key::Enter, true), AWAY]));
}

/// A pass with the questions `questions` drawn, the last one on top: the turn of the first, and whether Enter answered it.
fn asked(ctx: &Context, events: Vec<Event>, questions: &[&str]) -> (Turn, bool) {
    let mut heard = (Turn::New, false);
    let input = egui::RawInput { events, ..Default::default() };
    let mut output = ctx.run_ui(input, |ui| {
        begin_pass(ui.ctx(), false);
        for (at, question) in questions.iter().enumerate() {
            let place = Id::unique(("a modal", at));
            let turn = asking_modal(ui.ctx(), place, Id::unique(question));
            if at == 0 {
                heard = (turn, enter(ui.ctx(), turn));
            }
            let _ = egui::Modal::new(place).show(ui.ctx(), |ui| ui.label("x"));
        }
    });
    output.textures_delta.clear();
    heard
}

fn again() -> Vec<Event> {
    vec![key(Key::Enter, false), key(Key::Enter, true)]
}

/// A press of its own, but in the very pass that shows the question: whoever pressed had not read it.
#[test]
fn the_press_that_brings_a_question_up_does_not_answer_it() {
    let ctx = Context::default();
    assert_eq!(asked(&ctx, vec![key(Key::Enter, true)], &["one"]), (Turn::New, false));
    assert_eq!(asked(&ctx, again(), &["one"]), (Turn::Ours, true));
    assert_eq!(asked(&ctx, again(), &["another in its place"]), (Turn::New, false));
    assert_eq!(asked(&ctx, again(), &["another in its place"]), (Turn::Ours, true));
}

#[test]
fn a_question_under_another_hears_no_key() {
    let ctx = Context::default();
    for _ in 0..3 {
        asked(&ctx, Vec::new(), &["under", "over"]);
    }
    assert_eq!(asked(&ctx, again(), &["under", "over"]), (Turn::Covered, false));
    for _ in 0..2 {
        asked(&ctx, Vec::new(), &["under"]);
    }
    assert_eq!(asked(&ctx, again(), &["under"]), (Turn::Ours, true));
}

/// The question is gone and Enter still down: what was behind it doesn't get the repeats.
#[test]
fn the_key_that_answered_means_nothing_else_until_it_goes_up() {
    let ctx = Context::default();
    asked(&ctx, Vec::new(), &["one"]);
    assert_eq!(asked(&ctx, vec![key(Key::Enter, true)], &["one"]), (Turn::Ours, true));
    for time in [1.0, 1.1, 1.2] {
        assert_eq!(pass(&ctx, time, vec![key(Key::Enter, true)], false), 0, "at {time}");
    }
    assert_eq!(pass(&ctx, 1.3, again(), false), 1, "it went up");
}

/// Two dialogs of the system in a row, closed by one Enter: the keyboard passes by the window between them.
#[test]
fn an_enter_reported_up_between_two_system_dialogs_is_still_down() {
    let ctx = Context::default();
    assert_eq!(pass(&ctx, 1.0, vec![BACK, key(Key::Enter, false), AWAY, BACK], true), 0);
    assert_eq!(pass(&ctx, 1.1, vec![key(Key::Enter, true)], false), 0);
}

/// "Save changes?" about another document, or once more after a Save that failed, is another question.
#[test]
fn the_question_about_saving_is_one_for_each_document_and_each_time() {
    use crate::dialogs::save_question;
    let (h, _files) = changed(2);
    let ids: Vec<_> = h.state().views.iter().map(|view| view.id).collect();
    assert_eq!(save_question(ids[0], 0), save_question(ids[0], 0));
    assert_ne!(save_question(ids[0], 0), save_question(ids[1], 0));
    assert_ne!(save_question(ids[0], 0), save_question(ids[0], 1));
}

/// Whatever is drawn as a modal goes through the rule: one drawn by itself would hear the key that opened it.
#[test]
fn every_modal_of_the_app_asks() {
    for name in crate::system_tests::sources().iter().filter(|name| name.starts_with("crates/ui-egui/src/")) {
        let text = crate::system_tests::source(name);
        let code = text.strip_suffix(crate::system_tests::tests_of(name, &text)).unwrap();
        // In two pieces, so that this file doesn't count.
        let drawn = code.matches(&["Modal", "::new("].concat()).count();
        let asked = code.matches("answer_keys::asking_modal(").count();
        assert_eq!(drawn, asked, "{name}");
    }
}
