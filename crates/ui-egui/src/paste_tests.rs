//! ⌘V / Ctrl+V with the events egui-winit sends on Windows and X11. The clipboard is [`LocalPDFApp::clipboard_override`]:
//! no test reads or writes the person's own.

use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;

use super::*;
use crate::QuickTool;

type App = Harness<'static, LocalPDFApp>;

const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const NOTHING: &str = "The clipboard has no image or text";
const COPY_FIRST: &str = "Copy or cut pages first";

fn open() -> App {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("form.pdf", None, include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
    // Whatever session the tests run in.
    app.empty_text_comes_as_the_key = true;
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    h
}

/// Organize Pages with the only page copied, and nothing else on the clipboard.
fn page_copied() -> App {
    let mut h = open();
    h.state_mut().set_option("organize", "on").unwrap();
    h.run_steps(2);
    h.state_mut().views[0].select_pages(&[0]);
    assert!(h.state_mut().execute("page.copy"));
    h.run_steps(2);
    h
}

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
}

/// The key goes down, is sent twice more while it is held, and comes up: egui-winit marks no repeat.
fn press(h: &mut App, k: Key, modifiers: Modifiers) {
    for pressed in [true, true, true, false] {
        h.event(key(k, pressed, modifiers));
    }
    h.run_steps(3);
}

fn pixels() -> Clip {
    Clip::Image { width: 30, height: 20, rgba: [90u8, 90, 90, 255].repeat(30 * 20) }
}

fn image_event() -> Event {
    Event::PasteImage(Arc::new(egui::ColorImage::filled([30, 20], egui::Color32::from_rgb(90, 90, 90))))
}

/// A picture file called `name` in the folder of the test.
fn picture_file(name: &str) -> PathBuf {
    let path = crate::test_temp::temp_dir().join(name);
    std::fs::write(&path, png_from_rgba(30, 20, &[90u8, 90, 90, 255].repeat(30 * 20)).unwrap()).unwrap();
    path
}

fn added(h: &App) -> usize {
    h.state().session.get(h.state().views[0].id).unwrap().added().len()
}

fn pages(h: &App) -> usize {
    h.state().session.get(h.state().views[0].id).unwrap().info.pages.len()
}

fn notice(h: &App) -> Option<&str> {
    h.state().toast.as_ref().map(|(text, _)| text.as_str())
}

#[test]
fn a_copied_picture_file_is_placed_once_however_long_the_key_is_held() {
    for (k, modifiers) in [(Key::V, CTRL), (Key::Insert, Modifiers::SHIFT), (Key::Paste, Modifiers::NONE)] {
        let mut h = open();
        h.state_mut().clipboard_override = Some(Clip::Files(vec![picture_file("shot.PNG")]));
        press(&mut h, k, modifiers);
        assert_eq!(added(&h), 1, "{k:?}");
        assert_eq!(h.state().session.get(h.state().views[0].id).unwrap().can_undo(), Some("Add image"));
        press(&mut h, k, modifiers);
        assert_eq!(added(&h), 2, "{k:?}: pressed again");
    }
}

#[test]
fn of_the_copied_files_only_the_pictures_are_placed() {
    let notes = crate::test_temp::temp_dir().join("notes.txt");
    std::fs::write(&notes, "not a picture").unwrap();
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Files(vec![notes.clone(), picture_file("one.png"), picture_file("two.png")]));
    press(&mut h, Key::V, CTRL);
    assert_eq!(added(&h), 2);
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Files(vec![notes]));
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (0, Some(NOTHING)));
}

#[test]
fn a_copied_file_that_is_gone_or_is_no_picture_inside_says_so() {
    let gone = crate::test_temp::temp_dir().join("gone.png");
    let folder = crate::test_temp::temp_dir().join("folder.png");
    std::fs::create_dir(&folder).unwrap();
    let broken = crate::test_temp::temp_dir().join("broken.png");
    std::fs::write(&broken, "text").unwrap();
    for path in [gone, folder, broken] {
        let mut h = open();
        h.state_mut().toast = None;
        h.state_mut().clipboard_override = Some(Clip::Files(vec![path.clone(), picture_file("after.png")]));
        press(&mut h, Key::V, CTRL);
        assert_eq!(added(&h), 0, "{}: it stops there", path.display());
        assert!(notice(&h).is_some_and(|text| text != NOTHING), "{}: {:?}", path.display(), notice(&h));
    }
}

#[test]
fn an_empty_clipboard_says_so_and_places_nothing() {
    let mut h = open();
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (0, Some(NOTHING)));
}

#[test]
fn a_dialog_keeps_the_paste_from_the_page() {
    let mut h = open();
    h.state_mut().dialog = Some(crate::Dialog::About);
    h.run_steps(3);
    h.state_mut().clipboard_override = Some(Clip::Files(vec![picture_file("shot.png")]));
    press(&mut h, Key::V, CTRL);
    h.event(image_event());
    h.run_steps(3);
    assert_eq!(added(&h), 0);
}

/// Ctrl let go in the same frame as V went down: the frame ends with no modifier, and V is still Ctrl+V.
#[test]
fn paste_is_not_the_key_of_the_select_tool() {
    let mut h = open();
    let quick = |h: &mut App, modifiers: Modifiers| {
        h.state_mut().quick_tool = QuickTool::Hand;
        h.input_mut().events.extend([
            Event::ModifiersChanged(modifiers),
            key(Key::V, true, modifiers),
            Event::ModifiersChanged(Modifiers::NONE),
            key(Key::V, false, Modifiers::NONE),
        ]);
        h.run_steps(2);
        h.state().quick_tool
    };
    assert_eq!(quick(&mut h, CTRL), QuickTool::Hand, "Ctrl+V");
    assert_eq!(quick(&mut h, Modifiers::NONE), QuickTool::Select, "V alone");
}

#[test]
fn copying_pages_empties_the_clipboard() {
    let mut h = open();
    h.state_mut().set_option("organize", "on").unwrap();
    h.run_steps(2);
    h.state_mut().views[0].select_pages(&[0]);
    assert!(h.state_mut().execute("page.copy"));
    h.step();
    let emptied = |h: &App| h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(text) if text.is_empty()));
    assert!(emptied(&h), "what was there is older than the pages");
    h.step();
    assert!(!emptied(&h), "once");
}

#[test]
fn the_copied_pages_are_pasted_once_however_long_the_key_is_held() {
    let mut h = page_copied();
    press(&mut h, Key::V, CTRL);
    assert_eq!(pages(&h), 2);
    press(&mut h, Key::V, CTRL);
    assert_eq!(pages(&h), 3, "pressed again");
}

/// What was copied after the pages is what the person means: the pages don't come in its place.
#[test]
fn pages_copied_before_something_else_are_not_pasted_in_its_place() {
    for (what, clip, event) in [
        ("text", Clip::Text("later".into()), Event::Paste("later".into())),
        ("a picture", pixels(), image_event()),
        ("a file", Clip::Files(vec![PathBuf::from("later.pdf")]), key(Key::V, true, CTRL)),
    ] {
        let mut h = page_copied();
        h.state_mut().clipboard_override = Some(clip);
        h.event(event);
        h.run_steps(3);
        assert_eq!((pages(&h), notice(&h)), (1, Some(COPY_FIRST)), "{what}");
        // Asked for by name, they are.
        assert!(h.state_mut().execute("page.paste"));
        assert_eq!(pages(&h), 2, "{what}");
    }
}

/// On Wayland an empty text is no event, so the clipboard is left alone and a text pastes the pages.
#[test]
fn where_an_empty_text_is_no_event_the_clipboard_is_left_alone() {
    let mut h = open();
    h.state_mut().empty_text_comes_as_the_key = false;
    h.state_mut().set_option("organize", "on").unwrap();
    h.run_steps(2);
    h.state_mut().views[0].select_pages(&[0]);
    assert!(h.state_mut().execute("page.copy"));
    h.step();
    assert!(!h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(_))));
    h.event(Event::Paste("from before".into()));
    h.run_steps(3);
    assert_eq!(pages(&h), 2);
}

#[test]
fn the_paste_of_the_edit_menu_pastes_the_copied_pages() {
    let mut h = page_copied();
    let ctx = h.ctx.clone();
    h.state_mut().run_menu_command(&ctx, &craft_menu::CommandRef::new(crate::menus::PASTE));
    h.run_steps(3);
    assert_eq!(pages(&h), 2);
}
