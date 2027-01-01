//! The Edit menu of the bar in the window, opened and clicked as a person does: what it stands for reaches who had the
//! keyboard, the document or a text field.

use egui::{Event, Key, Modifiers, OutputCommand, PointerButton, ViewportCommand};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use localpdf_engine::{AddedText, Edit};

use super::*;
use crate::create_ui::Clip;
use crate::{ClipboardCount, Dialog, LeftPanel};

type App = Harness<'static, LocalPDFApp>;

const NEW_TEXT: &str = "Already there";

/// A document of two pages with text on the first, where a text was added.
fn open() -> App {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("text.pdf", None, crate::pickers::tests::text_pdf(NEW_TEXT)).unwrap();
    app.clipboard_count_override = Some(ClipboardCount::default());
    assert!(app.apply_edit(Edit::InsertBlankPage { at: 1, width: 200.0, height: 200.0 }));
    let text = AddedText { rect: [20.0, 20.0, 120.0, 40.0], text: "Added".into(), size: 12.0, ..Default::default() };
    assert!(app.apply_edit(Edit::AddText { page: 0, text }));
    (app.left, app.left_open) = (LeftPanel::Tool("edit"), true);
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    h.state_mut().views[0].content.selected = Some((0, 0));
    h.run_steps(2);
    h
}

/// Organize Pages with the first page selected, as with a click on its thumbnail.
fn organize() -> App {
    let mut h = open();
    h.state_mut().set_option("organize", "on").unwrap();
    h.run_steps(2);
    h.state_mut().views[0].select_pages(&[0]);
    h.run_steps(2);
    h
}

/// The Find field with the keyboard and a text in it.
fn finding(text: &str) -> App {
    let mut h = open();
    assert!(h.state_mut().execute("edit.find"));
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused(), "Find has the keyboard");
    h.event(Event::Text(text.into()));
    h.run_steps(3);
    assert_eq!(found(&h), text);
    h
}

fn found(h: &App) -> &str {
    h.state().views[0].find.as_ref().map_or("", |find| find.query.as_str())
}

/// What the app asked egui for, in the frame of the click and the next ones, until a copy of the whole document has read
/// its pages: another thread does, in its own time.
fn asked(h: &mut App) -> (Vec<OutputCommand>, Vec<ViewportCommand>) {
    let (mut output, mut window) = (Vec::new(), Vec::new());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    for frame in 0.. {
        output.extend(h.output().platform_output.commands.iter().cloned());
        window.extend(h.output().viewport_output.values().flat_map(|v| v.commands.iter().cloned()));
        let reading = h.state().document_copy.is_some();
        if frame >= 5 && !reading {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the document's text is still being read");
        if reading {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.run_steps(1);
    }
    (output, window)
}

fn press(h: &mut App, key: Key) {
    h.key_press(key);
    h.run_steps(2);
}

/// Clicks with the mouse the menu title or row called `label`.
fn click(h: &mut App, label: &str) {
    let pos = h.get_by(|n| n.role() == egui::accesskit::Role::MenuItem && n.label().as_deref() == Some(label)).rect().center();
    h.hover_at(pos);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
        h.run_steps(1);
    }
}

/// How the menu is used.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Mouse,
    /// F10, the arrows and Enter, with an End that is of no use to the menu.
    Keys,
}

const BOTH: [By; 2] = [By::Mouse, By::Keys];

/// Edit ▸ `label`, up to the frame of the click.
fn choose(h: &mut App, by: By, label: &str) {
    if by == By::Mouse {
        click(h, "Edit");
        h.run_steps(2);
        click(h, label);
        return;
    }
    // Two frames go by from the F10 to the first row.
    let bar = craft_menu::layout(&h.state().menu_bar(&h.ctx), Target::current(), &layout_options()).bar;
    let rows = bar.menus.iter().find(|menu| menu.title == "Edit").map(|menu| menu.children.clone()).unwrap();
    press(h, Key::F10);
    press(h, Key::ArrowRight);
    press(h, Key::Enter);
    press(h, Key::End);
    let before = rows.iter().take_while(|node| !matches!(node, Node::Item(it) if it.label == label));
    for _ in before.filter(|node| !matches!(node, Node::Separator | Node::Item(Item { enabled: false, .. }))) {
        press(h, Key::ArrowDown);
    }
    let enter = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    h.event(enter(true));
    h.run_steps(1);
    h.event(enter(false));
}

fn pages(h: &App) -> usize {
    h.state().session.get(h.state().views[0].id).unwrap().info.pages.len()
}

fn added(h: &App) -> usize {
    h.state().session.get(h.state().views[0].id).unwrap().added().len()
}

#[test]
fn the_edit_menu_acts_on_the_pages_in_organize_pages() {
    for by in BOTH {
        let mut h = organize();
        choose(&mut h, by, "Copy");
        h.run_steps(4);
        assert!(h.state().page_clipboard.is_some(), "{by:?}: Copy");
        assert_eq!(pages(&h), 2);
        choose(&mut h, by, "Paste");
        h.run_steps(4);
        assert_eq!(pages(&h), 3, "{by:?}: Paste, once");

        let mut h = organize();
        choose(&mut h, by, "Cut");
        h.run_steps(4);
        assert_eq!((h.state().page_clipboard.is_some(), pages(&h)), (true, 1), "{by:?}: Cut");

        let mut h = organize();
        choose(&mut h, by, "Delete");
        h.run_steps(4);
        assert_eq!(pages(&h), 1, "{by:?}: Delete, once");

        let mut h = organize();
        choose(&mut h, by, "Select all");
        h.run_steps(4);
        assert_eq!(h.state().views[0].selected.len(), 2, "{by:?}: Select all");
    }
}

#[test]
fn the_edit_menu_acts_on_the_page() {
    for by in BOTH {
        let mut h = open();
        choose(&mut h, by, "Delete");
        h.run_steps(4);
        assert_eq!(added(&h), 0, "{by:?}: Delete");

        let mut h = open();
        h.state_mut().clipboard_override = Some(Clip::Image { width: 30, height: 20, rgba: [90u8, 90, 90, 255].repeat(30 * 20) });
        choose(&mut h, by, "Paste");
        h.run_steps(4);
        assert_eq!(added(&h), 2, "{by:?}: Paste, once");

        let mut h = open();
        choose(&mut h, by, "Select all");
        h.run_steps(4);
        assert!(h.state().views[0].all_text, "{by:?}: Select all");
        choose(&mut h, by, "Copy");
        let (output, _) = asked(&mut h);
        assert!(output.iter().any(|c| matches!(c, OutputCommand::CopyText(text) if text.contains(NEW_TEXT))), "{by:?}: Copy: {output:?}");
    }
}

/// With a text field in use the menu is the field's, and nothing on the page moves.
#[test]
fn the_edit_menu_acts_on_the_text_field_in_use() {
    for by in BOTH {
        let untouched = |h: &App, what: &str| {
            assert_eq!((added(h), h.state().views[0].all_text), (1, false), "{by:?}: {what} reached the page");
            assert!(h.ctx.text_edit_focused(), "{by:?}: {what} took the keyboard from the field");
        };
        let mut h = finding("there");
        choose(&mut h, by, "Select all");
        h.run_steps(4);
        untouched(&h, "Select all");
        choose(&mut h, by, "Copy");
        let (output, _) = asked(&mut h);
        assert_eq!(output, [OutputCommand::CopyText("there".into())], "{by:?}: Copy");
        untouched(&h, "Copy");
        choose(&mut h, by, "Cut");
        h.run_steps(4);
        assert_eq!(found(&h), "", "{by:?}: Cut");
        untouched(&h, "Cut");
        choose(&mut h, by, "Paste");
        let (_, window) = asked(&mut h);
        assert_eq!(window.iter().filter(|c| matches!(c, ViewportCommand::RequestPaste)).count(), 1, "{by:?}: Paste");
        untouched(&h, "Paste");

        let mut h = finding("there");
        h.key_press(Key::Home);
        h.run_steps(2);
        choose(&mut h, by, "Delete");
        h.run_steps(4);
        assert_eq!(found(&h), "here", "{by:?}: Delete");
        untouched(&h, "Delete");
    }
}

/// What is selected in the middle of the field is still selected when the choice reaches it.
#[test]
fn the_edit_menu_acts_on_what_is_selected_in_the_field() {
    for by in BOTH {
        let selected = || {
            let mut h = finding("abc def");
            press(&mut h, Key::Home);
            for (key, modifiers) in [(Key::ArrowRight, Modifiers::NONE); 2].into_iter().chain([(Key::ArrowRight, Modifiers::SHIFT); 3]) {
                h.key_press_modifiers(modifiers, key);
                h.run_steps(1);
            }
            h.run_steps(2);
            h
        };
        let mut h = selected();
        choose(&mut h, by, "Copy");
        assert_eq!(asked(&mut h).0, [OutputCommand::CopyText("c d".into())], "{by:?}: Copy");
        assert_eq!(found(&h), "abc def", "{by:?}: Copy");

        let mut h = selected();
        choose(&mut h, by, "Cut");
        assert_eq!(asked(&mut h).0, [OutputCommand::CopyText("c d".into())], "{by:?}: Cut");
        assert_eq!(found(&h), "abef", "{by:?}: Cut");

        let mut h = selected();
        choose(&mut h, by, "Delete");
        h.run_steps(4);
        assert_eq!(found(&h), "abef", "{by:?}: Delete");

        let mut h = selected();
        choose(&mut h, by, "Paste");
        assert!(asked(&mut h).1.iter().any(|c| matches!(c, ViewportCommand::RequestPaste)), "{by:?}: Paste");
        // What the window answers with.
        h.event(Event::Paste("X".into()));
        h.run_steps(2);
        assert_eq!(found(&h), "abXef", "{by:?}: Paste");
    }
}

/// What came up over the document in between has the keyboard now, and closing it doesn't bring the choice back.
#[test]
fn a_dialog_or_the_palette_right_after_the_choice_drops_it() {
    for dialog in [true, false] {
        let mut h = organize();
        choose(&mut h, By::Mouse, "Delete");
        if dialog {
            h.state_mut().dialog = Some(Dialog::About);
        } else {
            h.state_mut().palette_open = true;
        }
        h.run_steps(3);
        (h.state_mut().dialog, h.state_mut().palette_open) = (None, false);
        h.run_steps(4);
        assert_eq!(pages(&h), 2, "dialog: {dialog}");
    }
}

#[test]
fn paste_is_enabled_where_the_shortcut_pastes() {
    let paste = |h: &App| h.state().menu_state(&h.ctx, &CommandRef::new(PASTE)).enabled;
    let mut h = open();
    assert!(paste(&h), "on a page, whatever the clipboard has");
    (h.state_mut().left, h.state_mut().left_open) = (LeftPanel::Tool("form"), true);
    assert!(h.state().is_preparing());
    assert!(!paste(&h), "Prepare a form");
    let mut h = organize();
    assert!(!paste(&h), "no page copied");
    assert!(h.state_mut().execute("page.copy"));
    assert!(paste(&h), "a page copied");
    let (app, ctx) = (LocalPDFApp::new(), egui::Context::default());
    assert!(!app.menu_state(&ctx, &CommandRef::new(PASTE)).enabled, "no document");
}

/// An open menu has the keys it has no use for too: the field that kept the keyboard hears none, and goes on after Esc.
#[test]
fn a_key_with_a_menu_open_does_not_reach_the_text_field() {
    let mut h = finding("there");
    click(&mut h, "Edit");
    h.run_steps(2);
    let rows = h.query_all_by_role(egui::accesskit::Role::MenuItem).count();
    for key in [Key::Backspace, Key::Delete, Key::Home] {
        h.key_press(key);
    }
    h.key_press(Key::Num9);
    for event in [Event::Text("9".into()), Event::Paste("pasted".into()), Event::Cut] {
        h.event(event);
    }
    h.run_steps(3);
    assert_eq!(found(&h), "there");
    assert_eq!(h.query_all_by_role(egui::accesskit::Role::MenuItem).count(), rows, "the menu is still open");
    press(&mut h, Key::Escape);
    h.run_steps(2);
    assert!(h.query_all_by_role(egui::accesskit::Role::MenuItem).count() < rows, "Esc closed the menu");
    assert!(h.ctx.text_edit_focused(), "and only that");
    h.event(Event::Text("!".into()));
    h.run_steps(2);
    assert_eq!(found(&h), "there!");
    press(&mut h, Key::Escape);
    h.run_steps(2);
    assert!(!h.ctx.text_edit_focused(), "the next Esc is the field's");
}

#[test]
fn another_document_between_the_choice_and_its_key_drops_it() {
    let mut h = organize();
    h.state_mut().open_bytes("other.pdf", None, crate::pickers::tests::text_pdf("Other")).unwrap();
    assert!(h.state_mut().apply_edit(Edit::InsertBlankPage { at: 1, width: 200.0, height: 200.0 }));
    h.state_mut().set_option("organize", "on").unwrap();
    h.state_mut().views[1].select_pages(&[0]);
    h.state_mut().active = Some(0);
    h.run_steps(3);
    choose(&mut h, By::Mouse, "Delete");
    h.state_mut().active = Some(1);
    h.run_steps(4);
    h.state_mut().active = Some(0);
    h.run_steps(4);
    let other = h.state().session.get(h.state().views[1].id).unwrap().info.pages.len();
    assert_eq!((pages(&h), other), (2, 2));
}

/// Each choice is heard by itself, in the order they were made, and waits for as long as a menu is open.
#[test]
fn choices_are_pressed_one_by_one_once_no_menu_is_open() {
    let mut h = organize();
    let ctx = h.ctx.clone();
    for id in [DELETE, SELECT_ALL] {
        h.state_mut().run_menu_command(&ctx, &CommandRef::new(id));
    }
    h.run_steps(4);
    assert_eq!((pages(&h), h.state().views[0].selected.len()), (1, 1), "the page went, and then what is left was selected");

    let mut h = organize();
    click(&mut h, "Edit");
    h.run_steps(2);
    h.state_mut().run_menu_command(&ctx, &CommandRef::new(DELETE));
    h.run_steps(10);
    assert_eq!(pages(&h), 2, "a menu is open");
    press(&mut h, Key::Escape);
    h.run_steps(4);
    assert_eq!(pages(&h), 1);
}
