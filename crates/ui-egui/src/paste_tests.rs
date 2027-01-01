//! ⌘V / Ctrl+V with the events egui-winit sends on Windows and X11. The clipboard is [`LocalPDFApp::clipboard_override`]:
//! no test reads or writes the person's own.

use egui::{Event, Key, Modifiers};
use egui_kittest::Harness;

use super::*;
use crate::QuickTool;

type App = Harness<'static, LocalPDFApp>;

const CTRL: Modifiers = Modifiers { ctrl: true, command: true, ..Modifiers::NONE };
const NOTHING: &str = "The clipboard has no image or text";
const ONLY_IMAGES: &str = "Only images can be pasted on the page";
const BUSY: &str = "Another program is using the clipboard. Try again.";
const NEWER: &str = "Something else was copied after the pages. “Paste after” still pastes them.";
const WHERE: &str = "To paste the copied pages, open “Organize pages” or use “Paste after” on a page thumbnail.";

fn open() -> App {
    open_on(LastCopy::Count)
}

fn open_on(last_copy: LastCopy) -> App {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("form.pdf", None, include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
    // Whatever system the tests run on, and with a count of their own.
    app.last_copy = last_copy;
    app.clipboard_count_override = Some(ClipboardCount::default());
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).build_eframe(move |_cc| app);
    h.run_steps(4);
    h
}

/// Organize Pages with the only page selected.
fn organize(last_copy: LastCopy) -> App {
    let mut h = open_on(last_copy);
    h.state_mut().set_option("organize", "on").unwrap();
    h.run_steps(2);
    h.state_mut().views[0].select_pages(&[0]);
    h
}

/// Organize Pages with the only page copied, and nothing else on the clipboard.
fn page_copied(last_copy: LastCopy) -> App {
    let mut h = organize(last_copy);
    assert!(h.state_mut().execute("page.copy"));
    h.run_steps(2);
    h
}

/// Another program puts `clip` on the clipboard; `None` empties it.
fn copied_elsewhere(h: &mut App, clip: Option<Clip>) {
    let app = h.state_mut();
    app.clipboard_override = clip;
    app.clipboard_count_override.as_mut().unwrap().changes += 1;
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
    assert_eq!((added(&h), notice(&h)), (2, Some("Couldn't read notes.txt: not an image")));
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Files(vec![notes]));
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (0, Some(ONLY_IMAGES)));
}

/// Edit ▸ Paste is enabled with a text copied too, and a text has no place on the page.
#[test]
fn the_paste_of_the_edit_menu_says_when_a_text_was_copied() {
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Text("hello".into()));
    let ctx = h.ctx.clone();
    h.state_mut().run_menu_command(&ctx, &craft_menu::CommandRef::new(crate::menus::PASTE));
    h.run_steps(3);
    assert_eq!((added(&h), notice(&h)), (0, Some(ONLY_IMAGES)));
}

/// A clipboard another program holds open is not an empty one.
#[test]
fn a_busy_clipboard_is_not_said_to_be_empty() {
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Files(vec![picture_file("shot.png")]));
    h.state_mut().clipboard_count_override = Some(ClipboardCount { changes: 1, busy: true });
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (0, Some(BUSY)));
    h.state_mut().toast = None;
    h.state_mut().create_from_clipboard();
    assert_eq!((h.state().views.len(), notice(&h)), (1, Some(BUSY)), "Create a PDF from the clipboard");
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
        assert_eq!(added(&h), 1, "{}: the next one is placed", path.display());
        let name = path.file_name().unwrap().to_string_lossy();
        let said = notice(&h).unwrap_or_default();
        assert!(said.starts_with(&format!("Couldn't read {name}: ")) && !said.contains('\n'), "{said}");
    }
}

#[test]
fn of_many_files_not_placed_the_first_is_named_and_all_are_counted() {
    let dir = crate::test_temp::temp_dir();
    let broken = dir.join("broken.png");
    std::fs::write(&broken, "text").unwrap();
    let files = vec![picture_file("one.png"), broken, dir.join("notes.txt"), picture_file("two.png"), dir.join("gone.png")];
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Files(files));
    press(&mut h, Key::V, CTRL);
    assert_eq!(added(&h), 2);
    let said = notice(&h).unwrap_or_default();
    assert!(said.starts_with("Couldn't read broken.png: use a PNG") && said.ends_with("\nFiles not pasted: 3"), "{said}");
}

#[test]
fn why_a_file_is_not_placed_is_in_the_language_of_the_interface() {
    let broken = crate::test_temp::temp_dir().join("broken.png");
    std::fs::write(&broken, "text").unwrap();
    let mut h = open();
    h.state_mut().language = "pt-br".into();
    h.state_mut().clipboard_override = Some(Clip::Files(vec![broken]));
    press(&mut h, Key::V, CTRL);
    let said = notice(&h).unwrap_or_default();
    assert!(said.ends_with("broken.png: use uma imagem PNG, JPEG, JPEG 2000, TIFF, GIF ou BMP"), "{said}");
}

#[test]
fn the_picture_files_over_the_most_of_one_paste_are_counted() {
    let mut h = open();
    let files = (0..MAX_FILES + 2).map(|n| picture_file(&format!("{n}.png"))).collect();
    h.state_mut().clipboard_override = Some(Clip::Files(files));
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (MAX_FILES, Some("Only 20 images are pasted at once. Left out: 2")));
}

/// The picture is the one that came with the shortcut, whatever the clipboard has by then.
#[test]
fn the_picture_placed_is_the_one_of_the_event() {
    let mut h = open();
    h.state_mut().clipboard_override = Some(Clip::Image { width: 6, height: 6, rgba: [1u8, 2, 3, 255].repeat(36) });
    h.event(image_event());
    h.run_steps(3);
    let added = h.state().session.get(h.state().views[0].id).unwrap().added().to_vec();
    let [localpdf_engine::Added { content: localpdf_engine::AddedContent::Image(img), .. }] = added.as_slice() else { panic!("one picture") };
    assert_eq!((img.rect[2] - img.rect[0], img.rect[3] - img.rect[1]), (30.0, 20.0));
}

#[test]
fn an_empty_clipboard_says_so_and_places_nothing() {
    let mut h = open();
    press(&mut h, Key::V, CTRL);
    assert_eq!((added(&h), notice(&h)), (0, Some(NOTHING)));
}

#[test]
fn a_dialog_a_menu_or_a_text_field_keeps_the_paste_from_the_page() {
    for (over, placed) in [("a dialog", 0), ("a menu", 0), ("a text field", 0), ("nothing", 2)] {
        let mut h = open();
        match over {
            "a dialog" => h.state_mut().dialog = Some(crate::Dialog::About),
            "a menu" => {
                let pos = h.state().views[0].page_screen_rect(0).unwrap().center();
                h.hover_at(pos);
                h.run_steps(1);
                for pressed in [true, false] {
                    h.event(Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE });
                }
                h.run_steps(3);
                assert!(egui::Popup::is_any_open(&h.ctx), "the menu of the page");
            }
            "a text field" => {
                assert!(h.state_mut().execute("edit.find"));
                h.run_steps(3);
                assert!(h.ctx.egui_wants_keyboard_input(), "Find has the keyboard");
            }
            _ => {}
        }
        h.run_steps(3);
        h.state_mut().clipboard_override = Some(Clip::Files(vec![picture_file("shot.png")]));
        press(&mut h, Key::V, CTRL);
        h.event(image_event());
        h.run_steps(3);
        assert_eq!(added(&h), placed, "under {over}");
    }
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

/// On X11 the pages leave an empty text, which another copy takes the place of.
#[test]
fn copying_pages_leaves_an_empty_text_on_x11_alone() {
    for last_copy in [LastCopy::EmptyText, LastCopy::Count, LastCopy::Unknown] {
        let mut h = organize(last_copy);
        assert!(h.state_mut().execute("page.copy"));
        let emptied =
            |h: &App| h.output().platform_output.commands.iter().any(|c| matches!(c, egui::OutputCommand::CopyText(text) if text.is_empty()));
        h.step();
        assert_eq!(emptied(&h), last_copy == LastCopy::EmptyText, "{last_copy:?}");
        h.step();
        assert!(!emptied(&h), "{last_copy:?}: once");
    }
}

#[test]
fn the_copied_pages_are_pasted_once_however_long_the_key_is_held() {
    for last_copy in [LastCopy::Count, LastCopy::EmptyText, LastCopy::Unknown] {
        let mut h = page_copied(last_copy);
        press(&mut h, Key::V, CTRL);
        assert_eq!(pages(&h), 2, "{last_copy:?}");
        press(&mut h, Key::V, CTRL);
        assert_eq!(pages(&h), 3, "{last_copy:?}: pressed again");
    }
}

/// What was copied after the pages is what the person means: the pages don't come in its place.
#[test]
fn pages_copied_before_something_else_are_not_pasted_in_its_place() {
    for last_copy in [LastCopy::Count, LastCopy::EmptyText] {
        for (what, clip, event) in [
            ("text", Clip::Text("later".into()), Event::Paste("later".into())),
            ("a picture", pixels(), image_event()),
            ("a file", Clip::Files(vec![PathBuf::from("later.pdf")]), key(Key::V, true, CTRL)),
        ] {
            let mut h = page_copied(last_copy);
            copied_elsewhere(&mut h, Some(clip));
            h.event(event);
            h.run_steps(3);
            assert_eq!((pages(&h), notice(&h)), (1, Some(NEWER)), "{last_copy:?}: {what}");
            // Asked for by name, they are.
            assert!(h.state_mut().execute("page.paste"));
            assert_eq!(pages(&h), 2, "{last_copy:?}: {what}");
        }
    }
}

/// A password manager that forgets the password, a program that leaves an empty text beside its picture: an empty
/// clipboard is not the pages'.
#[test]
fn a_clipboard_another_program_emptied_is_not_the_pages() {
    let mut h = page_copied(LastCopy::Count);
    copied_elsewhere(&mut h, None);
    press(&mut h, Key::V, CTRL);
    assert_eq!((pages(&h), notice(&h)), (1, Some(NEWER)));
    h.state_mut().toast = None;
    let ctx = h.ctx.clone();
    h.state_mut().run_menu_command(&ctx, &craft_menu::CommandRef::new(crate::menus::PASTE));
    h.run_steps(3);
    assert_eq!((pages(&h), notice(&h)), (1, Some(NEWER)), "Edit > Paste");
    // Copied again, they are the last copy again.
    assert!(h.state_mut().execute("page.copy"));
    press(&mut h, Key::V, CTRL);
    assert_eq!(pages(&h), 2);
}

/// The clipboard another program holds open can't be emptied: the copy says so, and the pages are still the last copy
/// until that program changes it.
#[test]
fn a_clipboard_that_cannot_be_emptied_is_said_when_copying() {
    let mut h = organize(LastCopy::Count);
    h.state_mut().clipboard_override = Some(Clip::Text("before".into()));
    h.state_mut().clipboard_count_override = Some(ClipboardCount { changes: 7, busy: true });
    assert!(h.state_mut().execute("page.copy"));
    assert_eq!(notice(&h), Some(format!("Copied 1 page\nThe clipboard couldn't be emptied: {BUSY}").as_str()));
    h.event(Event::Paste("before".into()));
    h.run_steps(3);
    assert_eq!(pages(&h), 2);
    copied_elsewhere(&mut h, Some(Clip::Text("after".into())));
    h.event(Event::Paste("after".into()));
    h.run_steps(3);
    assert_eq!((pages(&h), notice(&h)), (2, Some(NEWER)));
}

/// Copied in the Pages panel, with the document open to read: the shortcut says where the pages go.
#[test]
fn outside_organize_pages_the_paste_of_copied_pages_says_where_they_go() {
    for last_copy in [LastCopy::Count, LastCopy::EmptyText] {
        let mut h = open_on(last_copy);
        h.state_mut().views[0].select_pages(&[0]);
        assert!(h.state_mut().execute("page.copy"));
        h.run_steps(2);
        press(&mut h, Key::V, CTRL);
        assert_eq!((pages(&h), added(&h), notice(&h)), (1, 0, Some(WHERE)), "{last_copy:?}");
        // A picture copied since is what goes on the page.
        copied_elsewhere(&mut h, Some(pixels()));
        h.event(image_event());
        h.run_steps(3);
        assert_eq!(added(&h), 1, "{last_copy:?}");
    }
}

/// Both keys in one frame: the paste is of the new copy, and doesn't take its place.
#[test]
fn a_copy_and_its_paste_in_one_frame_both_count() {
    for last_copy in [LastCopy::Count, LastCopy::EmptyText] {
        let mut h = organize(last_copy);
        // egui read the clipboard as the key went down, before the pages took it.
        h.state_mut().clipboard_override = Some(Clip::Text("before".into()));
        h.input_mut().events.extend([Event::Copy, Event::Paste("before".into())]);
        h.run_steps(3);
        assert!(h.state().page_clipboard.is_some(), "{last_copy:?}: copied");
        assert_eq!(pages(&h), 2, "{last_copy:?}: pasted");
    }
}

/// On Wayland an empty text is no event: a text, which may be from before, pastes the pages, and a picture doesn't.
#[test]
fn where_nothing_tells_a_text_pastes_the_pages() {
    let mut h = page_copied(LastCopy::Unknown);
    h.event(Event::Paste("from before".into()));
    h.run_steps(3);
    assert_eq!(pages(&h), 2);
    h.event(image_event());
    h.run_steps(3);
    assert_eq!((pages(&h), notice(&h)), (2, Some(NEWER)));
}

#[test]
fn the_paste_of_the_edit_menu_pastes_the_copied_pages() {
    for last_copy in [LastCopy::Count, LastCopy::EmptyText, LastCopy::Unknown] {
        let mut h = page_copied(last_copy);
        let ctx = h.ctx.clone();
        h.state_mut().run_menu_command(&ctx, &craft_menu::CommandRef::new(crate::menus::PASTE));
        h.run_steps(3);
        assert_eq!(pages(&h), 2, "{last_copy:?}");
    }
}
