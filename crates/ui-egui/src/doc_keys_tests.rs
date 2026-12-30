//! With something open over the document, Delete, Backspace and the plain letters are not for the page.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use localpdf_engine::{AddedText, Edit, LinkAction, LinkHighlight, LinkStyle};

use super::*;
use crate::{Dialog, LeftPanel, QuickTool};

type App = Harness<'static, LocalPDFApp>;

/// What is selected, and how: each has its own reader of Delete.
const SELECTED: [&str; 6] = ["comment", "added text", "link", "field", "object", "page"];

/// The app with a `kind` selected, and a switch that holds a menu of egui's open.
fn selected(kind: &str) -> (App, Arc<AtomicBool>) {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    // The text of the page is an object only where the page has text.
    let file = if kind == "object" { crate::pickers::tests::text_pdf("Already there") } else { include_bytes!("../tests/data/form.pdf").to_vec() };
    app.open_bytes("form.pdf", None, file).unwrap();
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    let app = h.state_mut();
    match kind {
        "comment" => {
            let mark = app.redact_prefs.mark(0, vec![localpdf_engine::rect_quad([10.0, 10.0, 90.0, 60.0])], "T");
            assert!(app.apply_edit(mark));
            let id = app.views[0].id;
            let index = app.session.get(id).unwrap().info.annotations.last().unwrap().index;
            app.views[0].comments.selected = Some((0, index));
        }
        "added text" => {
            let text = AddedText { rect: [20.0, 20.0, 120.0, 40.0], text: "Added".into(), size: 12.0, ..Default::default() };
            assert!(app.apply_edit(Edit::AddText { page: 0, text }));
            (app.left, app.left_open) = (LeftPanel::Tool("edit"), true);
            app.views[0].content.selected = Some((0, 0));
        }
        "link" => {
            let style = LinkStyle { visible: true, color: [0.0; 3], width: 1.0, dashed: false, underline: false, highlight: LinkHighlight::None };
            assert!(app.apply_edit(Edit::AddLink { page: 0, rect: [10.0, 10.0, 90.0, 60.0], action: LinkAction::Page(0), style }));
            let index = app.session.get(app.views[0].id).unwrap().links().last().unwrap().index;
            app.quick_tool = QuickTool::Link;
            app.views[0].links.selected = Some((0, index));
        }
        "field" => {
            (app.left, app.left_open) = (LeftPanel::Tool("form"), true);
            let name = app.session.get(app.views[0].id).unwrap().form[0].name.clone();
            app.views[0].prepare.selected = Some((name, 0));
        }
        "object" => {
            assert!(app.execute("edit.edit_text"));
            h.run_steps(2);
            let (rect, height, width) = {
                let doc = h.state().session.get(h.state().views[0].id).unwrap();
                (doc.text_blocks(0)[0].rect, doc.info.pages[0].height, doc.info.pages[0].width)
            };
            let page = h.state().views[0].page_screen_rect(0).unwrap();
            let k = page.width() / width;
            let screen = |x: f64, y: f64| page.min + egui::vec2(x as f32 * k, (height - y as f32) * k);
            // The text opens for typing, and then its frame selects the whole of it.
            let middle = (rect[0] + rect[2]) / 2.0;
            for at in [screen(middle, (rect[1] + rect[3]) / 2.0), screen(middle, rect[3]) - egui::vec2(0.0, 4.0)] {
                h.hover_at(at);
                h.run_steps(1);
                h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
                h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                h.run_steps(3);
            }
        }
        "page" => {
            assert!(app.apply_edit(Edit::InsertBlankPage { at: 1, width: 200.0, height: 200.0 }));
            app.views[0].organize = true;
            h.run_steps(2);
            h.state_mut().views[0].select_pages(&[1]);
        }
        other => panic!("{other}"),
    }
    h.run_steps(3);
    let menu = Arc::new(AtomicBool::new(false));
    let open = Arc::clone(&menu);
    h.ctx.on_begin_pass(
        "a menu",
        Arc::new(move |ui: &mut egui::Ui| {
            if open.load(Ordering::SeqCst) {
                egui::Popup::open_id(ui.ctx(), Id::unique("a menu"));
            }
        }),
    );
    (h, menu)
}

fn edits(h: &App) -> u64 {
    h.state().session.get(h.state().views[0].id).unwrap().edit_generation()
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(3);
}

#[test]
fn delete_and_backspace_under_a_menu_or_a_dialog_delete_nothing() {
    for kind in SELECTED {
        for key in [Key::Delete, Key::Backspace] {
            let (mut h, menu) = selected(kind);
            let before = edits(&h);
            menu.store(true, Ordering::SeqCst);
            h.run_steps(2);
            press(&mut h, key);
            assert_eq!(edits(&h), before, "{key:?} under a menu deleted the {kind}");
            menu.store(false, Ordering::SeqCst);
            h.run_steps(3);
            h.state_mut().dialog = Some(Dialog::About);
            // Before the dialog was ever drawn, and with it on the screen.
            press(&mut h, key);
            press(&mut h, key);
            assert_eq!(edits(&h), before, "{key:?} under a dialog deleted the {kind}");
            h.state_mut().dialog = None;
            h.run_steps(3);
            press(&mut h, key);
            assert_ne!(edits(&h), before, "with nothing open, {key:?} deletes the {kind}");
        }
    }
}

/// The menu closes with Escape in the pass that hears it, before the page is drawn: the selection is still there after.
#[test]
fn the_escape_that_closes_a_menu_leaves_the_selection() {
    let (mut h, _menu) = selected("comment");
    let at = h.state().views[0].page_screen_rect(0).unwrap().center();
    h.hover_at(at);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
    }
    h.run_steps(3);
    assert!(egui::Popup::is_any_open(&h.ctx), "the menu of the page");
    // The right click selects what is under it: nothing there.
    let index = h.state().session.get(h.state().views[0].id).unwrap().info.annotations.last().unwrap().index;
    h.state_mut().views[0].comments.selected = Some((0, index));
    press(&mut h, Key::Escape);
    assert!(!egui::Popup::is_any_open(&h.ctx));
    assert_eq!(h.state().views[0].comments.selected, Some((0, index)));
    press(&mut h, Key::Escape);
    assert_eq!(h.state().views[0].comments.selected, None, "the next one is for the page");
}

#[test]
fn the_letters_of_the_tools_wait_for_the_menu_to_close() {
    let (mut h, menu) = selected("comment");
    menu.store(true, Ordering::SeqCst);
    h.run_steps(2);
    press(&mut h, Key::H);
    assert_eq!(h.state().quick_tool, QuickTool::Select);
    menu.store(false, Ordering::SeqCst);
    h.run_steps(2);
    press(&mut h, Key::H);
    assert_eq!(h.state().quick_tool, QuickTool::Hand);
}

/// A menu of our own counts while it is drawn, and egui's modal whoever drew it.
#[test]
fn what_no_state_of_the_app_tells_is_seen_too() {
    let ctx = Context::default();
    let run = |draw: &dyn Fn(&mut egui::Ui)| {
        let mut heard = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            heard = free(ui.ctx());
            draw(ui);
        });
        output.textures_delta.clear();
        heard
    };
    let nothing: &dyn Fn(&mut egui::Ui) = &|_| {};
    assert!(run(nothing));
    run(&|ui| menu(ui.ctx()));
    assert!(!run(nothing), "a menu of ours");
    run(nothing);
    assert!(run(nothing));
    let modal: &dyn Fn(&mut egui::Ui) = &|ui| {
        let _ = egui::Modal::new(Id::unique("of a library")).show(ui.ctx(), |ui| ui.label("x"));
    };
    run(modal);
    assert!(!run(modal), "a modal");
}

fn code(name: &str) -> String {
    let text = crate::system_tests::source(name);
    let tests = crate::system_tests::tests_of(name, &text).len();
    text[..text.len() - tests].to_owned()
}

fn ui_sources() -> Vec<(String, String)> {
    let folder = "crates/ui-egui/src/";
    crate::system_tests::sources().iter().filter_map(|name| Some((name.strip_prefix(folder)?.to_owned(), code(name)))).collect()
}

#[test]
fn every_area_the_app_draws_is_a_menu_or_is_said_not_to_be() {
    let mut drawn = Vec::new();
    for (file, code) in ui_sources() {
        for (at, _) in code.match_indices("egui::Area::new(") {
            let after = &code[at..];
            // The one whose id is made just above.
            let name = if after.starts_with("egui::Area::new(id)") { "combine-unlock" } else { after.split('"').nth(1).unwrap() };
            let is = |list: &[(&str, &str)]| list.contains(&(file.as_str(), name));
            assert!(is(MENUS) != is(NOT_MENUS), "{file} draws the area {name:?}: put it in MENUS or in NOT_MENUS");
            let says = code[..at].rsplit('\n').nth(1).is_some_and(|line| line.contains("doc_keys::menu(ctx)"));
            assert_eq!(says, is(MENUS), "{file}: {name:?} calls doc_keys::menu as it is drawn, or is no menu");
            drawn.push((file.clone(), name.to_owned()));
        }
    }
    for (file, name) in MENUS.iter().chain(NOT_MENUS) {
        assert!(drawn.iter().any(|(f, n)| f == file && n == name), "{file} draws no {name:?} any more");
    }
}

/// egui's own answer knows nothing of menus and dialogs: whoever reads keys asks this module instead.
#[test]
fn nobody_else_decides_whether_the_page_hears_the_keys() {
    // What starts with the mouse and only stops with the keyboard; the box of a form that shares the page keys; a window's
    // own field; and the copy of the selected text, a command that runs under a menu.
    const OTHERS: [(&str, usize); 4] = [("autoscroll.rs", 3), ("canvas.rs", 1), ("field_table_ui.rs", 1), ("lib.rs", 1)];
    for (file, code) in ui_sources() {
        if file == "doc_keys.rs" {
            continue;
        }
        let asks = code.matches("egui_wants_keyboard_input()").count();
        let known = OTHERS.iter().find(|(name, _)| *name == file).map_or(0, |(_, n)| *n);
        assert_eq!(asks, known, "{file}: ask doc_keys::free");
    }
}
