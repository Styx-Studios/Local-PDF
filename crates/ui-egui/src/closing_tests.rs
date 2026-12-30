//! Closing the app with something open in it: by an update, and at the end of the Windows session.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use craft_update::updater::Action;
use eframe::SessionEndPhase;
use egui_kittest::kittest::Queryable;
use localpdf_engine::Edit;

use std::time::Duration;

use super::*;
use crate::comments::{CommentTool, Composer, ComposerKind, Gesture};
use crate::{CloseRequest, Dialog, RecoveryStore, RightPanel, SaveTarget};

/// A folder of one test, gone with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("localpdf-closing-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if let Err(why) = std::fs::remove_dir_all(&self.0) {
            eprintln!("left behind: {} ({why})", self.0.display());
        }
    }
}

/// An app with a form open, and nothing changed in it.
fn app() -> LocalPDFApp {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("form.pdf", None, include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
    app
}

fn change(app: &mut LocalPDFApp) {
    assert!(app.apply_edit(Edit::RotatePages { pages: vec![0], degrees: 90 }));
}

/// One turn of the update card, with `answer` in the place of the real card's. Returns what the card was told about
/// closing the app, and what the window was asked.
fn update_step(app: &mut LocalPDFApp, input: egui::RawInput, answer: Action) -> (bool, Vec<egui::ViewportCommand>) {
    let ctx = egui::Context::default();
    let mut answer = Some(answer);
    let mut told = None;
    let mut output = ctx.run_ui(input, |ui| {
        if let Some(answer) = answer.take() {
            app.update_step(ui.ctx(), |_, _, held_by| {
                told = Some(held_by.is_none());
                answer
            });
        }
    });
    // Nothing paints here.
    output.textures_delta.clear();
    // egui itself tells the window its theme in the first frame.
    let theirs = |command: &egui::ViewportCommand| matches!(command, egui::ViewportCommand::SetTheme(_));
    (told.unwrap(), output.viewport_output.into_values().flat_map(|view| view.commands).filter(|c| !theirs(c)).collect())
}

/// A measurement with its first point, made with `tool`.
fn measure(app: &mut LocalPDFApp, tool: crate::measure_ui::Tool) {
    app.quick_tool = crate::QuickTool::Measure(tool);
    app.views[0].measure.tool = Some(tool);
    app.views[0].measure.page = Some(0);
    app.views[0].measure.points = vec![[1.0, 1.0]];
}

fn can_close(app: &mut LocalPDFApp) -> bool {
    update_step(app, egui::RawInput::default(), Action::None).0
}

// ── What an update waits for ─────────────────────────────────────────────────────────────────────────────────

#[test]
fn only_the_close_of_an_update_closes_the_window() {
    let mut app = app();
    assert_eq!(update_step(&mut app, egui::RawInput::default(), Action::None), (true, vec![]));
    let link = "https://example.invalid/";
    assert_eq!(update_step(&mut app, egui::RawInput::default(), Action::OpenUrl(link.into())).1, []);
    assert_eq!(app.last_opened_url.as_deref(), Some(link));
    assert_eq!(update_step(&mut app, egui::RawInput::default(), Action::Close).1, [egui::ViewportCommand::Close]);
}

/// The document changed between the card's answer and the close: the question of every close comes up, nothing is lost.
#[test]
fn the_close_of_an_update_still_asks_about_an_unsaved_document() {
    let mut app = app();
    change(&mut app);
    assert_eq!(update_step(&mut app, egui::RawInput::default(), Action::Close), (false, vec![]));
    assert_eq!(app.close_request, Some(CloseRequest::Quit));
}

/// Each kind of thing left open, one at a time in an app that could close.
#[test]
fn an_update_waits_for_what_a_close_would_lose() {
    type Open = fn(&mut LocalPDFApp);
    let cases: [(&str, Open); 22] = [
        ("an unsaved document", change),
        ("a document behind another", |app| {
            change(app);
            app.open_bytes("other.pdf", None, include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
        }),
        ("text being added to a page", |app| {
            app.views[0].content.draft = Some(crate::content_ui::TextDraft {
                page: 0,
                index: None,
                rect: [20.0, 20.0, 120.0, 40.0],
                text: "Typed".into(),
                style: crate::content_ui::default_style(),
                focus: true,
            });
        }),
        ("a change waiting for the next frame", |app| app.views[0].pending_edit = Some(Edit::RotatePages { pages: vec![0], degrees: 90 })),
        ("the question about saving", |app| app.close_request = Some(CloseRequest::Quit)),
        ("a comment's text box", |app| {
            app.views[0].comments.composer =
                Some(Composer { page: 0, at: [10.0, 10.0], kind: ComposerKind::Note, text: "Typed".into(), focus: true });
        }),
        ("a reply", |app| {
            app.right = Some(RightPanel::Comments);
            app.views[0].comments.reply = "Typed".into();
        }),
        ("the box that adds a comment", |app| {
            app.right = Some(RightPanel::Comments);
            app.views[0].comments.add_box = "Typed".into();
        }),
        ("a comment being edited", |app| {
            app.right = Some(RightPanel::Comments);
            app.views[0].comments.editing = Some((0, 0, "Typed".into()));
        }),
        ("a polygon half drawn", |app| {
            app.views[0].comments.gesture = Some(Gesture::Draw { page: 0, tool: CommentTool::Polygon, points: vec![[1.0, 1.0]] });
        }),
        ("a measurement begun", |app| measure(app, crate::measure_ui::Tool::Area)),
        ("a bookmark's name", |app| {
            app.right = Some(RightPanel::Bookmarks);
            app.bookmark_rename = Some((vec![0], "Typed".into()));
        }),
        ("the password of a file", |app| {
            let bytes = include_bytes!("../tests/data/form.pdf").to_vec();
            app.password_prompt = Some(crate::PasswordPrompt {
                name: "locked.pdf".into(),
                path: None,
                bytes: Arc::new(bytes),
                stamp: None,
                input: "typed".into(),
                error: None,
                activate: true,
                after_open: None,
                recovered: None,
                then: None,
            });
        }),
        ("the password that unlocks a document", |app| {
            let doc = app.session.get(app.views[0].id).unwrap();
            app.unlock_prompt = Some(crate::UnlockPrompt { input: "typed".into(), ..crate::UnlockPrompt::new(doc, None) });
        }),
        ("images on their way to a PDF", |app| {
            app.image_import = Some(crate::create_ui::ImageImport { images: Vec::new(), choice: Default::default(), dpi: 96.0 });
        }),
        ("a file dialog", |app| {
            app.pick_override = Some(Vec::new());
            app.open_dialog();
        }),
        ("the connections of the AI", |app| app.ai.settings_open = true),
        ("the files to combine", |app| {
            app.combine_tab.open = true;
            app.stage_combine(vec![("a.pdf".into(), include_bytes!("../tests/data/form.pdf").to_vec())]);
        }),
        ("a request to the AI", |app| {
            // It never answers: the sender lives as long as the thread.
            app.ai.ocr_job = Some(localpdf_ai::Job::spawn(|| {
                std::thread::sleep(Duration::from_secs(30));
                Err("too late".into())
            }));
        }),
        ("an export", |app| app.export_status = Some(Arc::new(Mutex::new(Some((1, 3, None)))))),
        ("text being recognized in files", |app| app.ocr_batch = Some(Arc::new(Mutex::new(Default::default())))),
        ("an action running", |app| app.action_run = Some(Arc::new(Mutex::new(Default::default())))),
    ];
    let missed: Vec<_> = cases
        .iter()
        .filter(|(_, open)| {
            let mut app = app();
            assert!(can_close(&mut app));
            open(&mut app);
            can_close(&mut app)
        })
        .map(|(what, _)| what)
        .collect();
    assert!(missed.is_empty(), "closes over {missed:?}");
}

#[test]
fn an_update_waits_for_what_runs_in_the_background() {
    use crate::{ocr_ui, optimize_ui};
    let mut app = app();
    let doc = app.views[0].id;
    let news = app.print_tasks.a_job();
    assert!(!can_close(&mut app), "a print job");
    drop(news);
    app.poll_print();
    assert!(can_close(&mut app), "the job ended");

    let run = |automatic| ocr_ui::OcrRun { doc, progress: Default::default(), automatic };
    app.ocr_run = Some(run(None));
    assert!(!can_close(&mut app), "text being recognized");
    app.ocr_run = Some(run(Some(ocr_ui::AutoOcr { page: 0, generation: 0 })));
    assert!(can_close(&mut app), "a run that nobody asked for");
    app.ocr_run = None;

    app.optimize_run = Some(optimize_ui::OptimizeRun { doc, kind: optimize_ui::OptimizeKind::Reduce, progress: Default::default() });
    assert!(!can_close(&mut app), "a file being made smaller");
    app.optimize_run = None;

    let (_text, rx) = mpsc::channel();
    app.document_copy = Some(crate::DocumentCopy { doc, rx, cancel: Default::default() });
    assert!(!can_close(&mut app), "the text of a document on its way to the clipboard");
    app.document_copy = None;
    assert!(can_close(&mut app));
}

/// A driver or a folder that never answers does not hold updates for good; work that still moves does, however long.
#[test]
fn work_that_stopped_moving_holds_an_update_for_a_while_only() {
    let mut app = app();
    let ctx = egui::Context::default();
    let waits = |app: &mut LocalPDFApp, now| app.open_work(&ctx, now).is_some();
    let status = Arc::new(Mutex::new(Some((0, 3, None))));
    app.export_status = Some(status.clone());
    let start = Instant::now();
    let minutes = |n: u64| start + Duration::from_secs(n * 60);
    assert!(waits(&mut app, start) && waits(&mut app, minutes(9)));
    *status.lock().unwrap() = Some((1, 3, None));
    assert!(waits(&mut app, minutes(12)) && waits(&mut app, minutes(21)), "it moved at 12");
    assert!(!waits(&mut app, minutes(23)), "nothing new in 11 minutes");
    // The next piece of work starts anew.
    app.export_status = None;
    assert!(!waits(&mut app, minutes(24)));
    app.export_status = Some(status);
    assert!(waits(&mut app, minutes(25)));
}

/// The card says what to do about it, in the language of the app.
#[test]
fn what_holds_an_update_is_said_in_the_words_of_the_app() {
    type Open = fn(&mut LocalPDFApp);
    let cases: [(&str, Open); 4] = [
        ("Answer or close the open dialog first; the update restarts the app.", |app| {
            // The nearest first: the document changed too.
            change(app);
            app.dialog = Some(Dialog::Print);
        }),
        ("Finish or cancel what you are drawing or typing first; the update restarts the app.", |app| measure(app, crate::measure_ui::Tool::Area)),
        ("Save or close your documents first; the update restarts the app.", change),
        ("Wait for the work in progress to finish first; the update restarts the app.", |app| {
            app.export_status = Some(Arc::new(Mutex::new(Some((1, 3, None)))));
        }),
    ];
    for (says, open) in cases {
        let mut app = app();
        open(&mut app);
        assert_eq!(app.open_work(&egui::Context::default(), Instant::now()), Some(says));
        for language in crate::i18n::LANGUAGES.iter().filter(|language| language.code != "en") {
            let row = language.source.lines().find_map(|line| line.strip_prefix('\t')?.strip_prefix(says)?.strip_prefix('\t'));
            assert!(row.is_some_and(|text| !text.is_empty() && text != says), "{}: {says}", language.code);
        }
    }
}

#[test]
fn an_update_waits_for_a_drag_only_while_the_button_is_down() {
    let mut app = app();
    let pos = egui::pos2(10.0, 10.0);
    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let input = |events| egui::RawInput { events, ..Default::default() };
    assert!(!update_step(&mut app, input(vec![egui::Event::PointerMoved(pos), button(true)]), Action::None).0);
    assert!(update_step(&mut app, input(vec![egui::Event::PointerMoved(pos), button(true), button(false)]), Action::None).0);
}

/// A dialog that holds what was typed or chosen in it holds the update; one that only shows, or asks again, does not.
#[test]
fn an_update_waits_for_a_dialog_with_something_in_it() {
    let mut app = app();
    for (dialog, waits) in [
        (Dialog::Print, true),
        (Dialog::Sign, true),
        (Dialog::Signature, true),
        (Dialog::Protect, true),
        (Dialog::RedactSearch, true),
        (Dialog::RecognizeText, true),
        (Dialog::Properties(crate::PropsTab::Description), true),
        (Dialog::JsConsole, true),
        (Dialog::About, false),
        (Dialog::Shortcuts, false),
        (Dialog::Preferences, false),
        (Dialog::Recovery, false),
    ] {
        app.dialog = Some(dialog);
        assert_eq!(!can_close(&mut app), waits, "{dialog:?}");
    }
}

/// What is out of sight does not hold an update: nobody would know why it never installs.
#[test]
fn an_update_does_not_wait_for_what_nobody_sees() {
    let mut app = app();
    app.views[0].comments.reply = "Typed".into();
    app.bookmark_rename = Some((vec![0], "Typed".into()));
    app.right = Some(RightPanel::Pages);
    assert!(can_close(&mut app));
    app.right = None;
    assert!(can_close(&mut app));
    // The points of a measurement are drawn only while its tool is the one chosen.
    measure(&mut app, crate::measure_ui::Tool::Area);
    for another in [crate::QuickTool::Select, crate::QuickTool::Measure(crate::measure_ui::Tool::Distance)] {
        app.quick_tool = another;
        assert!(can_close(&mut app), "{another:?}");
    }
}

fn a_release() -> craft_update::Release {
    // No file of it is for any system: not even an app that forgets to refuse gets to the network or to a file.
    let nothing = craft_update::Asset { name: "nothing.txt".into(), size: 0, url: String::new(), sha256: None };
    craft_update::Release {
        tag: "v99.0.0".into(),
        version: None,
        name: "Local PDF v99.0.0".into(),
        published_at: None,
        html_url: "https://example.invalid/v99.0.0".into(),
        notes: String::new(),
        prerelease: false,
        assets: vec![nothing],
    }
}

/// The real card, as each frame shows it: over an unsaved document, UPDATE AND RESTART is refused and nothing is
/// installed.
///
/// A program run by cargo is offered only the download, unless a variable says otherwise, and a debug build alone reads
/// it: the test runs itself again with that variable.
#[cfg(debug_assertions)]
#[test]
fn the_update_card_of_the_frame_refuses_over_an_unsaved_document() {
    const NAME: &str = "closing::tests::the_update_card_of_the_frame_refuses_over_an_unsaved_document";
    if std::env::var_os(craft_update::self_update::DEV_VAR).is_none() {
        let mut again = std::process::Command::new(std::env::current_exe().unwrap());
        again.args(["--exact", NAME, "--nocapture"]).env(craft_update::self_update::DEV_VAR, "1").env_remove("CRAFT_UPDATE_TEST_DIR");
        let again = again.output().unwrap();
        let said = String::from_utf8_lossy(&again.stdout);
        assert!(again.status.success() && said.contains("1 passed"), "{said}\n{}", String::from_utf8_lossy(&again.stderr));
        return;
    }
    let folder = Folder::new();
    let mut app = app();
    change(&mut app);
    app.updates.updater = crate::updates::updater_in(&folder.0);
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(2);
    h.state_mut().updates.updater.offer(a_release());
    h.run_steps(3);
    h.get_by_label("UPDATE AND RESTART").click();
    h.run_steps(3);
    h.get_by_label_contains("Save or close your documents first");
    assert!(h.state().first_dirty().is_some());
}

/// While the card is up nothing acts on the document behind it, as with every other dialog.
#[test]
fn the_update_card_counts_as_a_dialog() {
    let mut app = app();
    change(&mut app);
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(2);
    assert!(!h.state().modal_open());
    h.state_mut().updates.updater.offer_without_a_pause(a_release());
    h.run_steps(3);
    assert!(h.state().modal_open());
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::W);
    h.run_steps(2);
    assert!(h.state().close_request.is_none() && h.state().updates.updater.prompt_open(), "Ctrl+W behind the card");
    h.state_mut().updates.updater.dismiss_offer();
    h.run_steps(3);
    assert!(!h.state().modal_open());
}

/// The card comes up by itself over somebody typing on the page: the text is kept, and the Backspace after it does not find
/// it selected.
#[test]
fn text_being_typed_as_the_update_card_comes_up_survives_the_next_backspace() {
    let mut app = app();
    app.quick_tool = crate::QuickTool::AddText;
    app.views[0].content.draft = Some(crate::content_ui::TextDraft {
        page: 0,
        index: None,
        rect: [20.0, 20.0, 120.0, 40.0],
        text: String::new(),
        style: crate::content_ui::default_style(),
        focus: true,
    });
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    h.event(egui::Event::Text("Typed".into()));
    h.run_steps(1);
    h.state_mut().updates.updater.offer_without_a_pause(a_release());
    h.run_steps(4);
    h.state_mut().updates.updater.dismiss_offer();
    h.run_steps(3);
    for key in [egui::Key::Backspace, egui::Key::Delete] {
        h.key_press(key);
        h.run_steps(3);
    }
    let app = h.state();
    let added = app.session.get(app.views[0].id).unwrap().added();
    let texts: Vec<_> =
        added.iter().filter_map(|a| if let localpdf_engine::AddedContent::Text(t) = &a.content { Some(t.text.as_str()) } else { None }).collect();
    assert_eq!(texts, ["Typed"]);
}

/// The offer is drawn over everything: it goes before the app asks whether to save, whichever command closes.
#[test]
fn the_offer_of_an_update_leaves_before_the_question_about_saving() {
    type Way = (&'static str, fn(&mut LocalPDFApp));
    let ways: [Way; 4] = [
        ("Quit", |app| assert!(!app.request_quit(&egui::Context::default()))),
        ("Close tab", |app| app.request_close_tab(0)),
        ("Close all", LocalPDFApp::close_all),
        // By itself, without the card's turn: the card goes on its own when it is drawn in the pass that closes.
        ("The window", |app| {
            let mut input = egui::RawInput::default();
            input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
            let mut output = egui::Context::default().run_ui(input, |ui| app.guard_quit(ui.ctx()));
            output.textures_delta.clear();
            let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
            assert!(commands.contains(&egui::ViewportCommand::CancelClose), "the window goes with the changes");
        }),
    ];
    for (way, close) in ways {
        let mut app = app();
        change(&mut app);
        app.updates.updater.offer(a_release());
        assert!(app.updates.updater.prompt_open());
        close(&mut app);
        assert!(app.close_request.is_some() && !app.updates.updater.prompt_open(), "{way}");
    }
}

/// The same for the window's own close button, through the frame that hears of it.
#[test]
fn the_offer_of_an_update_leaves_when_the_window_is_asked_to_close() {
    let mut app = app();
    change(&mut app);
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(2);
    h.state_mut().updates.updater.offer(a_release());
    h.run_steps(2);
    assert!(h.state().updates.updater.prompt_open() && h.state().close_request.is_none());
    h.input_mut().viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
    h.step();
    assert_eq!(h.state().close_request, Some(CloseRequest::Quit));
    assert!(!h.state().updates.updater.prompt_open(), "the offer covers the question");
}

/// What `code` does to the question about saving besides reading it, taking it away or declaring it.
fn asks_to_save(code: &str) -> Vec<String> {
    const READS: [&str; 11] = [".is_some()", ".is_none()", ".take()", "==", "=None;", ":None,", ":Option<", " else{", "{", ",", ")"];
    let code = crate::system_tests::squeezed(code);
    let uses = code.match_indices("close_request").filter(|(at, name)| {
        let whole = !code[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let after = &code[at + name.len()..];
        let owner = code[..*at].trim_end_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
        whole && !after.starts_with(['e', '(']) && (owner.ends_with("&mut ") || !READS.iter().any(|read| after.starts_with(read)))
    });
    uses.map(|(at, _)| code[at..].chars().take(50).collect()).collect()
}

/// Every question about saving is asked through the one way that puts the offer away.
#[test]
fn nothing_else_opens_the_question_about_saving() {
    for way in [
        "self.close_request = Some(r);",
        "self.close_request\n    .replace(r);",
        "app.close_request.insert(r);",
        "app.close_request.get_or_insert(r);",
        "app.close_request.get_or_insert_with(|| r);",
        "app.close_request = request;",
        "std::mem::replace(&mut self.close_request, r);",
    ] {
        assert!(!asks_to_save(way).is_empty(), "not seen: {way}");
    }
    let mut asking = Vec::new();
    for name in crate::system_tests::sources().iter().filter(|name| name.starts_with("crates/ui-egui/src/")) {
        let text = crate::system_tests::source(name);
        let code = text.strip_suffix(crate::system_tests::tests_of(name, &text)).unwrap();
        asking.extend(asks_to_save(code).into_iter().map(|what| format!("{name}: {what}")));
    }
    let ours = "crates/ui-egui/src/closing.rs: close_request=Some(request);";
    assert!(asking.len() == 1 && asking[0].starts_with(ours), "asks by itself: {asking:#?}");
}

// ── What was begun and is no edit yet ────────────────────────────────────────────────────────────────────────

fn quits(app: &mut LocalPDFApp) -> bool {
    app.request_quit(&egui::Context::default())
}

/// A document on the disk, so that Save writes without asking where.
fn on_the_disk(folder: &Folder) -> LocalPDFApp {
    let path = folder.0.join("begun.pdf");
    let bytes = include_bytes!("../tests/data/form.pdf").to_vec();
    std::fs::write(&path, &bytes).unwrap();
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("begun.pdf", Some(path.to_string_lossy().into_owned()), bytes).unwrap();
    app
}

fn perimeter(app: &mut LocalPDFApp) {
    measure(app, crate::measure_ui::Tool::Perimeter);
    let doc = app.session.get(app.views[0].id).unwrap();
    let scale = doc.measurement_scale_or(0, [1.0, 1.0], app.units.per_point(), app.units.label()).unwrap();
    app.views[0].measure.scale = Some(scale);
    app.views[0].measure.points = vec![[10.0, 10.0], [60.0, 10.0], [60.0, 40.0]];
}

fn note(text: &str) -> crate::comments::Composer {
    crate::comments::Composer { page: 0, at: [50.0, 50.0], kind: crate::comments::ComposerKind::Note, text: text.into(), focus: false }
}

/// The X, `Ctrl+W` and the exit ask about a measurement or a comment that was begun, and Save puts it in the file.
#[test]
fn a_close_asks_about_what_was_begun_and_save_keeps_it() {
    type Begin = fn(&mut LocalPDFApp);
    let cases: [(&str, Begin); 4] = [
        ("a perimeter", perimeter),
        ("a comment", |app| app.views[0].comments.composer = Some(note("Typed"))),
        ("the box of the panel", |app| {
            app.right = Some(RightPanel::Comments);
            app.views[0].comments.add_box = "Typed".into();
        }),
        ("a comment being changed", |app| {
            app.views[0].comments.composer = Some(note("First"));
            assert!(app.commit_drafts());
            let index =
                app.session.get(app.views[0].id).unwrap().info.annotations.iter().find(|a| a.contents.as_deref() == Some("First")).unwrap().index;
            app.save_active(crate::editing::SaveTarget::InPlace);
            assert!(app.first_dirty().is_none(), "saved");
            app.right = Some(RightPanel::Comments);
            app.views[0].comments.editing = Some((0, index, "Second".into()));
        }),
    ];
    for (what, begin) in cases {
        let folder = Folder::new();
        let mut app = on_the_disk(&folder);
        begin(&mut app);
        let before = app.session.get(app.views[0].id).unwrap().info.annotations.len();
        app.request_close_tab(0);
        assert!(app.close_request.is_some() && app.views.len() == 1, "closed over {what}");
        app.resolve_close(&egui::Context::default(), None);
        assert!(!quits(&mut app), "quit over {what}");
        app.resolve_close(&egui::Context::default(), Some(true));
        assert!(app.views.is_empty(), "{what}: written and closed");
        let mut again = LocalPDFApp::new();
        again.open_bytes("begun.pdf", None, std::fs::read(folder.0.join("begun.pdf")).unwrap()).unwrap();
        let kept = &again.session.get(again.views[0].id).unwrap().info.annotations;
        if what == "a comment being changed" {
            assert!(kept.iter().any(|a| a.contents.as_deref() == Some("Second")), "{what}");
        } else {
            assert_eq!(kept.len(), before + 1, "{what}");
        }
    }
}

/// A Save that can't write the file loses nothing and leaves nobody guessing: the question is back with the reason, the key
/// that answered it doesn't answer again, and once the file can be written the same answer closes the tab.
#[test]
fn a_save_that_fails_while_closing_asks_again_with_the_reason() {
    use egui::{Key, Modifiers};
    for quit in [false, true] {
        let folder = Folder::new();
        let mut app = on_the_disk(&folder);
        change(&mut app);
        app.save_override = Some(folder.0.join("not there").join("begun.pdf").to_string_lossy().into_owned());
        let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1200.0, 900.0)).build_eframe(move |_cc| app);
        h.run_steps(3);
        if quit {
            assert!(!quits(h.state_mut()));
        } else {
            h.state_mut().request_close_tab(0);
        }
        h.run_steps(3);
        assert!(h.query_by_label_contains("Couldn't save").is_none());
        let asked = h.state().close_request;
        for _ in 0..5 {
            h.key_down(Key::Enter);
            h.run_steps(1);
        }
        assert_eq!((h.state().close_request, h.state().close_failures), (asked, 1), "one press, one try");
        assert!(h.state().first_dirty().is_some() && h.state().toast.is_none());
        h.get_by_label_contains("Couldn't save");
        h.key_up(Key::Enter);
        h.run_steps(2);
        h.state_mut().save_override = None;
        h.key_press_modifiers(Modifiers::NONE, Key::Enter);
        h.run_steps(3);
        assert!(h.state().close_request.is_none() && h.state().views.is_empty(), "written this time");
    }
}

/// Cancelled, the question leaves with its reason. A save of its own that fails asks nothing.
#[test]
fn the_reason_of_a_failed_close_goes_with_its_question() {
    let folder = Folder::new();
    let mut app = on_the_disk(&folder);
    change(&mut app);
    app.save_override = Some(folder.0.join("not there").join("begun.pdf").to_string_lossy().into_owned());
    assert!(!app.save_active(SaveTarget::InPlace));
    assert!(app.close_request.is_none() && app.toast.is_some());
    app.request_close_tab(0);
    app.resolve_close(&egui::Context::default(), Some(true));
    assert!(app.close_request.is_some() && app.close_failed.is_some());
    app.resolve_close(&egui::Context::default(), None);
    assert!(app.close_request.is_none() && app.close_failed.is_none() && app.views.len() == 1);
    // What was begun and the document refuses: the question again, and it stays begun.
    app.views[0].comments.composer = Some(Composer { page: 99, ..note("Typed") });
    app.request_close_tab(0);
    app.resolve_close(&egui::Context::default(), Some(true));
    assert!(app.close_request.is_some() && app.close_failed.is_some() && app.views[0].comments.composer.is_some());
}

/// One Save, one step to undo, whatever it kept; a comment opened and left as it was is no part of it.
#[test]
fn what_a_save_keeps_of_the_work_begun_is_one_step_to_undo() {
    let folder = Folder::new();
    let mut app = on_the_disk(&folder);
    app.views[0].comments.composer = Some(note("First"));
    assert!(app.commit_drafts());
    let id = app.views[0].id;
    let kept = |app: &LocalPDFApp| -> Vec<(usize, Option<String>)> {
        app.session.get(id).unwrap().info.annotations.iter().map(|a| (a.index, a.contents.clone())).collect()
    };
    let before = kept(&app);
    let first = before.iter().find(|(_, text)| text.as_deref() == Some("First")).unwrap().0;
    let steps = |app: &LocalPDFApp| app.session.get(id).unwrap().edit_generation();
    // Opened, not changed: nothing to keep by itself.
    app.right = Some(RightPanel::Comments);
    app.views[0].comments.editing = Some((0, first, "First".into()));
    app.views[0].comments.composer = Some(Composer { kind: ComposerKind::Edit(first), ..note("First") });
    let at = steps(&app);
    assert!(!app.drafted(0) && app.commit_drafts());
    assert_eq!(steps(&app), at);
    // With a measurement and a box typed, those two alone are kept.
    perimeter(&mut app);
    app.views[0].comments.add_box = "Boxed".into();
    assert!(app.commit_drafts());
    assert_eq!(kept(&app).len(), before.len() + 2);
    assert!(app.views[0].comments.editing.is_some() && app.views[0].comments.composer.is_some(), "still open");
    app.undo();
    assert_eq!(kept(&app), before, "one step took both back, and there was none for the comment");
    assert!(app.session.get(id).unwrap().can_undo().is_some_and(|label| label != "Edit comment"));
}

/// A step the document refuses gives everything back, to be tried again or thrown away.
#[test]
fn work_begun_that_the_document_refuses_stays_begun() {
    let mut app = app();
    app.right = Some(RightPanel::Comments);
    app.views[0].comments.add_box = "Boxed".into();
    // A comment on a page that is not there.
    app.views[0].comments.composer = Some(Composer { page: 99, ..note("Typed") });
    let before = app.session.get(app.views[0].id).unwrap().edit_generation();
    assert!(!app.commit_drafts());
    assert_eq!(app.session.get(app.views[0].id).unwrap().edit_generation(), before);
    let comments = &app.views[0].comments;
    assert_eq!((comments.add_box.as_str(), comments.composer.as_ref().map(|c| c.text.as_str())), ("Boxed", Some("Typed")));
}

/// Ctrl+S in the middle of a text keeps the cursor where it was, with nothing selected: the next key goes on with the text,
/// and Backspace takes a letter. What is typed after it counts as a change again.
#[test]
fn a_save_in_the_middle_of_a_text_leaves_the_cursor_in_it() {
    use crate::content_ui::{TextDraft, default_style};
    use localpdf_engine::AddedContent;
    let folder = Folder::new();
    let mut app = on_the_disk(&folder);
    let rect = [72.0, 72.0, 272.0, 92.0];
    app.views[0].content.draft = Some(TextDraft { page: 0, index: None, rect, text: "Typed ".into(), style: default_style(), focus: true });
    let mut h = egui_kittest::Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| app);
    let text = |app: &LocalPDFApp| app.views[0].content.draft.as_ref().map(|d| d.text.clone());
    let items = |app: &LocalPDFApp| {
        let texts = app.session.get(app.views[0].id).unwrap().added().iter().filter_map(|a| match &a.content {
            AddedContent::Text(t) => Some(t.text.clone()),
            _ => None,
        });
        texts.collect::<Vec<_>>()
    };
    h.run_steps(4);
    for _ in 0..3 {
        h.key_press(egui::Key::ArrowLeft);
    }
    h.run_steps(2);
    for (key, now) in [(None, "Typed "), (Some("X"), "TypXed "), (None, "Typed ")] {
        match key {
            Some(letter) => h.event(egui::Event::Text(letter.into())),
            None if text(h.state()).as_deref() != Some(now) => h.key_press(egui::Key::Backspace),
            None => {}
        }
        h.run_steps(2);
        assert_eq!(text(h.state()).as_deref(), Some(now));
        assert!(h.state().first_dirty().is_some(), "{now}");
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
        h.run_steps(3);
        assert!(h.state().first_dirty().is_none(), "{now} was saved");
        assert_eq!(items(h.state()), [now.trim_end()], "one item, with the text");
        assert_eq!((text(h.state()).as_deref(), h.state().views[0].content.selected), (Some(now), None), "still being typed");
    }
    // A click away finishes it, and changes nothing more.
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(text(h.state()).is_none() && h.state().first_dirty().is_none());
}

/// The text of an item that was there already, changed and not finished, is as much of a change as a new one.
#[test]
fn a_close_asks_about_an_item_being_retyped() {
    use crate::content_ui::{TextDraft, default_style};
    let folder = Folder::new();
    let mut app = on_the_disk(&folder);
    let rect = [72.0, 72.0, 272.0, 92.0];
    let draft = TextDraft { page: 0, index: None, rect, text: "Typed".into(), style: default_style(), focus: true };
    app.views[0].content.draft = Some(draft);
    assert!(app.save_active(SaveTarget::InPlace));
    assert!(app.first_dirty().is_none());
    app.views[0].content.draft.as_mut().unwrap().text = "Typed again".into();
    assert!(!quits(&mut app) && app.close_request.is_some());
    app.resolve_close(&egui::Context::default(), Some(true));
    let mut saved = LocalPDFApp::new();
    saved.open_bytes("begun.pdf", None, std::fs::read(folder.0.join("begun.pdf")).unwrap()).unwrap();
    let added = saved.session.get(saved.views[0].id).unwrap().added().to_vec();
    assert!(matches!(&added[..], [a] if matches!(&a.content, localpdf_engine::AddedContent::Text(t) if t.text == "Typed again")));
}

/// The question about saving comes up with nothing over it: the menu, the list or the palette that was open goes first.
#[test]
fn a_close_puts_the_open_menus_away_before_it_asks() {
    let mut app = app();
    change(&mut app);
    let ctx = egui::Context::default();
    app.ctx = Some(ctx.clone());
    let menu = egui::Id::unique("a menu");
    egui::Popup::open_id(&ctx, menu);
    app.palette_open = true;
    assert!(egui::Popup::is_any_open(&ctx));
    app.request_close_tab(0);
    assert!(app.close_request.is_some() && !app.palette_open && !egui::Popup::is_any_open(&ctx));
}

/// What is no measurement yet, blank, or out of sight asks nothing; a save in the middle of the work does not end it.
#[test]
fn a_close_does_not_ask_about_nothing() {
    let folder = Folder::new();
    let mut app = on_the_disk(&folder);
    measure(&mut app, crate::measure_ui::Tool::Perimeter);
    assert!(app.first_dirty().is_none(), "one point");
    perimeter(&mut app);
    assert!(app.save_active(crate::editing::SaveTarget::InPlace));
    assert_eq!(app.views[0].measure.points.len(), 3, "still being made");
    app.quick_tool = crate::QuickTool::Select;
    assert!(app.first_dirty().is_none(), "the tool was put away");
    app.views[0].comments.composer = Some(note("  "));
    app.views[0].comments.add_box = "Typed".into();
    app.right = Some(RightPanel::Pages);
    assert!(app.first_dirty().is_none());
    assert!(quits(&mut app));
}

// ── The end of the Windows session ───────────────────────────────────────────────────────────────────────────

fn session(app: &mut LocalPDFApp, phase: SessionEndPhase) {
    eframe::App::on_session_end(app, &eframe::SessionEnding::new(phase));
}

fn recovering(folder: &Path) -> (LocalPDFApp, RecoveryStore) {
    let store = RecoveryStore::new(folder.join("Recovery"));
    let mut app = app();
    app.enable_recovery(store.clone());
    (app, store)
}

fn pages_turned(store: &RecoveryStore) -> Option<Vec<u8>> {
    // `list` leaves out what a running copy of the app writes, as this one is.
    let entry = std::fs::read_dir(store.dir()).unwrap().flatten().find(|e| e.path().extension().is_some_and(|x| x == "pdf"))?;
    Some(std::fs::read(entry.path()).unwrap())
}

#[test]
fn the_end_of_the_session_writes_the_changes_since_the_last_autosave() {
    let folder = Folder::new();
    let (mut app, store) = recovering(&folder.0);
    session(&mut app, SessionEndPhase::Query);
    assert_eq!(pages_turned(&store), None, "nothing changed");
    change(&mut app);
    session(&mut app, SessionEndPhase::Query);
    let first = pages_turned(&store).expect("written when the session is about to end");
    assert_eq!(first, **app.session.get(app.views[0].id).unwrap().bytes);
    change(&mut app);
    session(&mut app, SessionEndPhase::Ending);
    assert_ne!(pages_turned(&store).unwrap(), first, "changed since");
    // The session may go on: nothing was closed, asked or taken as saved.
    session(&mut app, SessionEndPhase::Cancelled);
    assert!(app.views.len() == 1 && app.first_dirty() == Some(0) && app.close_request.is_none() && !app.allow_quit);
}

/// Without a change there is nothing to write twice.
#[test]
fn the_second_phase_writes_only_what_changed() {
    let folder = Folder::new();
    let (mut app, store) = recovering(&folder.0);
    change(&mut app);
    session(&mut app, SessionEndPhase::Query);
    for entry in std::fs::read_dir(store.dir()).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "pdf")) {
        std::fs::remove_file(entry.path()).unwrap();
    }
    session(&mut app, SessionEndPhase::Ending);
    assert_eq!(pages_turned(&store), None, "written again");
}

/// A snapshot the disk refused is not taken as written: the next phase, or the next autosave, tries it again.
#[test]
fn a_refused_snapshot_is_tried_again() {
    let folder = Folder::new();
    let (mut app, store) = recovering(&folder.0);
    change(&mut app);
    // A folder in the place of the snapshot.
    let key = "in-the-way".to_string();
    app.recovery_keys.insert(app.views[0].id, key.clone());
    let taken = store.dir().join(format!("{key}.pdf"));
    std::fs::create_dir(&taken).unwrap();
    session(&mut app, SessionEndPhase::Query);
    let left: Vec<_> =
        std::fs::read_dir(store.dir()).unwrap().flatten().map(|e| e.file_name()).filter(|n| !n.to_string_lossy().ends_with(".lock")).collect();
    assert_eq!(left, [std::ffi::OsString::from(format!("{key}.pdf"))], "a half-written copy stays behind");
    std::fs::remove_dir(&taken).unwrap();
    session(&mut app, SessionEndPhase::Ending);
    assert!(taken.is_file(), "forgotten after the first refusal");
}

/// A snapshot replaces the last one whole, by its name: another name of the old file keeps the old bytes.
#[test]
fn a_snapshot_is_put_in_place_whole() {
    let folder = Folder::new();
    let (mut app, store) = recovering(&folder.0);
    change(&mut app);
    app.autosave_now();
    let old = pages_turned(&store).unwrap();
    let file = std::fs::read_dir(store.dir()).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "pdf")).unwrap();
    let second_name = folder.0.join("second-name.pdf");
    std::fs::hard_link(&file, &second_name).unwrap();
    change(&mut app);
    session(&mut app, SessionEndPhase::Ending);
    assert_ne!(std::fs::read(&file).unwrap(), old);
    assert_eq!(std::fs::read(&second_name).unwrap(), old, "written over in place");
}

/// Saving still works after the session was called off, and takes the snapshot away.
#[test]
fn a_session_called_off_leaves_the_document_as_it_was() {
    let folder = Folder::new();
    let (mut app, store) = recovering(&folder.0);
    change(&mut app);
    session(&mut app, SessionEndPhase::Query);
    session(&mut app, SessionEndPhase::Cancelled);
    app.save_override = Some(folder.0.join("out.pdf").to_string_lossy().into_owned());
    assert!(app.save_active(SaveTarget::InPlace));
    assert!(app.first_dirty().is_none());
    assert_eq!(pages_turned(&store), None);
}
