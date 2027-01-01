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
    open_at(0.25)
}

/// The same, where a frame takes `frame` seconds.
fn open_at(frame: f32) -> App {
    let mut app = LocalPDFApp::new();
    app.set_option("language", "en").unwrap();
    app.open_bytes("text.pdf", None, crate::pickers::tests::text_pdf(NEW_TEXT)).unwrap();
    app.clipboard_count_override = Some(ClipboardCount::default());
    assert!(app.apply_edit(Edit::InsertBlankPage { at: 1, width: 200.0, height: 200.0 }));
    let text = AddedText { rect: [20.0, 20.0, 120.0, 40.0], text: "Added".into(), size: 12.0, ..Default::default() };
    assert!(app.apply_edit(Edit::AddText { page: 0, text }));
    (app.left, app.left_open) = (LeftPanel::Tool("edit"), true);
    let mut h = Harness::builder().with_size(egui::vec2(1400.0, 900.0)).with_step_dt(frame).build_eframe(move |_cc| app);
    h.run_steps(4);
    h.state_mut().views[0].content.selected = Some((0, 0));
    h.run_steps(2);
    h
}

/// Organize Pages with the first page selected, as with a click on its thumbnail.
fn organize() -> App {
    organize_at(0.25)
}

fn organize_at(frame: f32) -> App {
    let mut h = open_at(frame);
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

const TYPED: &str = "Typed here";

/// The text boxes a person types in on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum TextBox {
    /// Edit a PDF ▸ Text.
    Content,
    FillSign,
}

const BOXES: [TextBox; 2] = [TextBox::Content, TextBox::FillSign];

/// Two pages, and [`TYPED`] being typed in a box on the first.
fn typing(text_box: TextBox) -> App {
    let mut h = with_box(text_box, "", true);
    write(&mut h, TYPED);
    h
}

/// The same with the keyboard elsewhere, as after a click in the panel that formats the text.
fn left_open(text_box: TextBox) -> App {
    let h = with_box(text_box, TYPED, false);
    assert!(!h.ctx.text_edit_focused());
    h
}

fn with_box(text_box: TextBox, text: &str, focus: bool) -> App {
    let mut h = open();
    let view = &mut h.state_mut().views[0];
    view.content.selected = None;
    view.select_pages(&[0]);
    match text_box {
        TextBox::Content => view.content.draft = Some(crate::content_ui::TextDraft { focus, ..draft(None, text) }),
        TextBox::FillSign => {
            view.fill_text = Some(crate::fill_sign::TypeBox { page: 0, at: [60.0, 150.0], text: text.into(), size: 10.0, focus });
        }
    }
    h.run_steps(2);
    h
}

fn draft(index: Option<usize>, text: &str) -> crate::content_ui::TextDraft {
    let rect = [20.0, 20.0, 120.0, 40.0];
    let style = AddedText { rect, text: text.into(), ..crate::content_ui::default_style() };
    crate::content_ui::TextDraft { page: 0, index, rect, text: text.into(), style, focus: true }
}

/// Types `text` in the field that was just opened.
fn write(h: &mut App, text: &str) {
    h.run_steps(3);
    assert!(h.ctx.text_edit_focused(), "the text box has the keyboard");
    h.event(Event::Text(text.into()));
    h.run_steps(3);
}

/// The text added to the pages and written in comments, by page, once what is still open is finished where it is.
fn written(h: &mut App) -> Vec<(usize, String)> {
    assert!(h.state_mut().commit_typing());
    let doc = h.state().session.get(h.state().views[0].id).unwrap();
    let added = doc.added().iter().filter_map(|a| match &a.content {
        localpdf_engine::AddedContent::Text(text) => Some((a.page, text.text.clone())),
        localpdf_engine::AddedContent::Image { .. } => None,
    });
    let comments = doc.info.annotations.iter().filter_map(|a| Some((a.page, a.contents.clone()?)));
    added.chain(comments).collect()
}

fn here(page: usize, text: &str) -> (usize, String) {
    (page, text.to_owned())
}

/// Runs a command of the menus that is in a submenu, as its row does.
fn run(h: &mut App, command: &str) {
    let ctx = h.ctx.clone();
    h.state_mut().run_menu_command(&ctx, &CommandRef::new(command));
    h.run_steps(4);
}

#[test]
fn a_command_on_the_pages_leaves_the_open_text_on_its_own_page() {
    for text_box in BOXES {
        let mut h = typing(text_box);
        run(&mut h, "page.delete");
        assert_eq!(pages(&h), 1, "{text_box:?}");
        assert_eq!(written(&mut h), [], "{text_box:?}: the text was of the page that went");
        h.state_mut().undo();
        assert_eq!(written(&mut h), [here(0, "Added"), here(0, TYPED)], "{text_box:?}: and came back with it");

        let mut h = typing(text_box);
        h.state_mut().views[0].selected.clear();
        run(&mut h, "page.reverse");
        assert_eq!(written(&mut h), [here(1, "Added"), here(1, TYPED)], "{text_box:?}: reversed");

        let mut h = typing(text_box);
        run(&mut h, "page.duplicate");
        let both = written(&mut h).iter().filter(|(_, text)| text == TYPED).count();
        assert_eq!((pages(&h), both), (3, 2), "{text_box:?}: the copy of the page has it too");
    }
}

/// The key acts in Organize Pages, where the box isn't drawn; the palette runs the command by its name.
#[test]
fn a_shortcut_or_the_palette_leaves_the_open_text_on_its_own_page() {
    for text_box in BOXES {
        for key in [true, false] {
            let mut h = left_open(text_box);
            if key {
                h.state_mut().set_option("organize", "on").unwrap();
                h.run_steps(2);
                h.state_mut().views[0].select_pages(&[0]);
                h.run_steps(2);
                press(&mut h, Key::Delete);
            } else {
                h.state_mut().execute("page.delete");
            }
            h.run_steps(2);
            assert_eq!(pages(&h), 1, "{text_box:?}, the key: {key}");
            assert_eq!(written(&mut h), [], "{text_box:?}, the key: {key}");
            h.state_mut().undo();
            assert_eq!(written(&mut h), [here(0, "Added"), here(0, TYPED)], "{text_box:?}, the key: {key}");
        }
    }
}

/// A drag ends no text, as a click does, and the page goes with the box still open. Delete there is the key with the pointer
/// over the panel.
#[test]
fn the_pages_panel_leaves_the_open_text_on_its_own_page() {
    for text_box in BOXES {
        for drag in [true, false] {
            let mut h = if drag { typing(text_box) } else { left_open(text_box) };
            h.state_mut().right = Some(RightPanel::Pages);
            h.run_steps(4);
            // The panel is on the right; the document may label its pages too.
            let thumbnail = |h: &App, label: &str| {
                h.get_all_by_label(label).map(|n| n.rect()).max_by(|a, b| a.left().total_cmp(&b.left())).expect("the thumbnail")
            };
            let (first, second) = (thumbnail(&h, "Page 1"), thumbnail(&h, "Page 2"));
            h.hover_at(first.center());
            h.run_steps(1);
            if drag {
                let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
                h.event(button(first.center(), true));
                h.run_steps(1);
                let below = second.center_bottom() - egui::vec2(0.0, 4.0);
                for pos in [first.center() + egui::vec2(0.0, 20.0), second.center(), below] {
                    h.hover_at(pos);
                    h.run_steps(1);
                }
                h.event(button(below, false));
                h.run_steps(4);
                assert_eq!(written(&mut h), [here(1, "Added"), here(1, TYPED)], "{text_box:?}: dragged");
            } else {
                press(&mut h, Key::Delete);
                h.run_steps(2);
                assert_eq!((pages(&h), written(&mut h)), (1, vec![]), "{text_box:?}: deleted");
            }
        }
    }
}

#[test]
fn a_comment_being_written_goes_to_its_own_page_before_the_pages_move() {
    use crate::comments::{Composer, ComposerKind};
    let mut h = open();
    let note = Composer { page: 0, at: [50.0, 50.0], kind: ComposerKind::Note, text: TYPED.into(), focus: false };
    h.state_mut().views[0].comments.composer = Some(note);
    h.run_steps(2);
    assert!(h.state_mut().apply_edit(Edit::InsertBlankPage { at: 0, width: 200.0, height: 200.0 }));
    h.run_steps(2);
    assert!(h.state().views[0].comments.composer.is_none());
    assert_eq!(written(&mut h), [here(1, "Added"), here(1, TYPED)]);
}

/// A page that turns stays where it is, and so does the comment being written on it.
#[test]
fn a_comment_being_written_is_left_alone_by_an_undo_that_moves_no_page() {
    use crate::comments::{Composer, ComposerKind};
    let rotation = |h: &App| h.state().session.get(h.state().views[0].id).unwrap().info.pages[0].rotation;
    let note = || Some(Composer { page: 0, at: [50.0, 50.0], kind: ComposerKind::Note, text: TYPED.into(), focus: false });
    let writing = |h: &App| h.state().views[0].comments.composer.as_ref().is_some_and(|c| c.text == TYPED);

    let mut h = open();
    assert!(h.state_mut().apply_edit(Edit::RotatePages { pages: vec![0], degrees: 90 }));
    h.state_mut().views[0].comments.composer = note();
    h.run_steps(2);
    h.state_mut().undo();
    h.run_steps(2);
    assert_eq!((rotation(&h), writing(&h)), (0, true), "undone under the comment");
    h.state_mut().redo();
    h.run_steps(2);
    assert_eq!((rotation(&h), writing(&h)), (90, true), "and redone");
}

/// Where the redo would move the pages, the comment is finished first, and that is a new step.
#[test]
fn a_redo_that_finishing_a_text_takes_away_says_so() {
    use crate::comments::{Composer, ComposerKind};
    for comment in [true, false] {
        let mut h = open();
        assert!(h.state_mut().apply_edit(Edit::InsertBlankPage { at: 0, width: 200.0, height: 200.0 }));
        h.state_mut().undo();
        if comment {
            let note = Composer { page: 0, at: [50.0, 50.0], kind: ComposerKind::Note, text: TYPED.into(), focus: false };
            h.state_mut().views[0].comments.composer = Some(note);
        } else {
            h.state_mut().views[0].content.draft = Some(draft(None, TYPED));
        }
        h.run_steps(2);
        h.state_mut().toast = None;
        h.state_mut().redo();
        assert_eq!(h.state().toast.as_ref().map(|(text, _)| text.as_str()), Some("Nothing to redo"), "a comment: {comment}");
        h.run_steps(2);
        assert_eq!((pages(&h), written(&mut h)), (2, vec![here(0, "Added"), here(0, TYPED)]), "a comment: {comment}");
    }
}

/// Undo in the menu is the field's while a text is typed; anywhere else it finishes the text, and takes that back.
#[test]
fn undo_with_a_text_open_again_takes_back_the_typing_and_not_the_document() {
    for by in BOTH {
        let mut h = open();
        h.state_mut().views[0].content.draft = Some(draft(Some(0), "Added"));
        write(&mut h, " more");
        let text = |h: &App| h.state().views[0].content.draft.as_ref().map(|d| d.text.clone());
        let typed = text(&h).unwrap();
        assert_ne!(typed, "Added");
        let label = |h: &App, id: &str| {
            let Node::Item(item) = h.state().menu_item(commands::command(id).unwrap().id, None) else { panic!("a command is an item") };
            item.label
        };
        let undo = label(&h, "edit.undo");
        choose(&mut h, by, &undo);
        h.run_steps(4);
        assert_eq!(text(&h).as_deref(), Some("Added"), "{by:?}");
        let redo = label(&h, "edit.redo");
        choose(&mut h, by, &redo);
        h.run_steps(4);
        assert_eq!(text(&h), Some(typed.clone()), "{by:?}");
        assert!(h.ctx.text_edit_focused());
        assert_eq!(added(&h), 1, "{by:?}: the document has what it had");
        h.state_mut().undo();
        h.run_steps(2);
        assert_eq!(written(&mut h), [here(0, "Added")], "{by:?}");
        h.state_mut().redo();
        assert_eq!(written(&mut h), [here(0, &typed)], "{by:?}: nothing typed was lost");
    }
}

#[test]
fn an_export_and_a_smaller_copy_have_the_open_text() {
    type Export = fn(&mut App);
    let exports: [(&str, Export); 4] = [
        ("the menu", |h| run(h, "export.docx")),
        ("the palette", |h| {
            h.state_mut().execute("export.docx");
        }),
        ("Reduce file size, the menu", |h| run(h, "optimize.reduce")),
        ("Reduce file size, the palette", |h| {
            h.state_mut().execute("optimize.reduce");
        }),
    ];
    for text_box in BOXES {
        for (way, export) in exports {
            let mut h = typing(text_box);
            let out = crate::test_temp::temp_dir().join("out");
            let _ = std::fs::remove_file(&out);
            h.state_mut().run_inline = true;
            h.state_mut().save_override = Some(out.to_string_lossy().into_owned());
            export(&mut h);
            let view = &h.state().views[0];
            assert!(view.content.draft.is_none() && view.fill_text.is_none(), "{text_box:?}, {way}: still open");
            if way.starts_with("Reduce") {
                continue;
            }
            // A text of Fill & Sign is a comment, and a Word file is made from what is on the page.
            let text = part(&std::fs::read(&out).unwrap(), "word/document.xml");
            assert_eq!(text.contains(TYPED), text_box == TextBox::Content, "{text_box:?}, {way}: {text}");
            assert!(written(&mut h).contains(&here(0, TYPED)), "{text_box:?}, {way}");
        }
    }
}

/// One part of a Word file, inflated.
fn part(zip: &[u8], name: &str) -> String {
    let at = |i: usize, n: usize| zip[i..i + n].iter().rev().fold(0usize, |v, b| v << 8 | usize::from(*b));
    let mut i = 0;
    while zip[i..].starts_with(b"PK\x03\x04") {
        let (size, name_len) = (at(i + 18, 4), at(i + 26, 2));
        let data = i + 30 + name_len;
        if &zip[i + 30..data] == name.as_bytes() {
            let mut text = String::new();
            std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(&zip[data..data + size]), &mut text).unwrap();
            return text;
        }
        i = data + size;
    }
    panic!("{name} missing")
}

/// What the PDF `bytes` says on its pages and in its comments.
fn said(bytes: &[u8]) -> String {
    let mut app = LocalPDFApp::new();
    app.open_bytes("said.pdf", None, bytes.to_vec()).unwrap();
    let doc = app.session.get(app.views[0].id).unwrap();
    let lines = (0..doc.info.pages.len()).flat_map(|page| doc.text_lines(page)).map(|line| line.text);
    lines.chain(doc.info.annotations.iter().filter_map(|a| a.contents.clone())).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_document_combined_has_its_open_text() {
    for text_box in BOXES {
        let mut h = typing(text_box);
        h.state_mut().add_open_documents(&[0]);
        let files = &h.state().combine_draft;
        assert_eq!(files.len(), 1);
        assert!(said(&files[0].bytes).contains(TYPED), "{text_box:?}");
    }
    // One already in the list stays out, and its text goes on.
    let mut h = typing(TextBox::Content);
    h.state_mut().add_open_documents(&[0]);
    h.state_mut().views[0].content.draft = Some(draft(None, "More"));
    h.state_mut().add_open_documents(&[0]);
    assert_eq!(h.state().combine_draft.len(), 1);
    assert!(h.state().views[0].content.draft.is_some());
}

#[test]
fn documents_are_compared_with_their_open_texts() {
    for old in [true, false] {
        let mut h = typing(TextBox::Content);
        h.state_mut().open_bytes("other.pdf", None, crate::pickers::tests::text_pdf(NEW_TEXT)).unwrap();
        let other = usize::from(old);
        h.state_mut().active = Some(other);
        h.state_mut().compare_old = Some(h.state().views[1 - other].id);
        h.state_mut().run_compare();
        assert_eq!(h.state().active, Some(other), "typed in the old one: {old}");
        let changes = &h.state().compare.as_ref().unwrap().result.changes;
        let side = |change: &localpdf_engine::compare::Change| if old { change.old.text.clone() } else { change.new.text.clone() };
        assert!(changes.iter().any(|change| side(change).contains(TYPED)), "typed in the old one: {old}: {changes:?}");
    }
}

#[test]
fn a_summary_of_the_comments_has_the_open_text() {
    let mut h = typing(TextBox::FillSign);
    h.state_mut().summarize_comments();
    let summary = &h.state().session.get(h.state().views[1].id).unwrap().bytes;
    assert!(said(summary).contains(TYPED), "{}", said(summary));
}

#[test]
fn the_console_runs_once_the_open_text_is_in_the_document() {
    for text_box in BOXES {
        let mut h = typing(text_box);
        h.state_mut().js_console.input = "numPages".into();
        h.state_mut().run_console();
        let view = &h.state().views[0];
        assert!(view.content.draft.is_none() && view.fill_text.is_none(), "{text_box:?}: still open");
        assert_eq!(h.state().js_console.log, ["> numPages", "2"], "{text_box:?}");
        assert!(written(&mut h).contains(&here(0, TYPED)), "{text_box:?}");
    }
    let mut h = with_box(TextBox::Content, "\u{4e2d}", false);
    h.state_mut().js_console.input = "numPages".into();
    h.state_mut().run_console();
    assert!(h.state().js_console.log.is_empty(), "refused, the script doesn't run");
}

/// Another document of the Window menu finds the text in its own; text that can't be drawn keeps the command from running.
#[test]
fn another_document_waits_for_the_open_text() {
    for drawable in [true, false] {
        let mut h = typing(TextBox::Content);
        h.state_mut().open_bytes("other.pdf", None, crate::pickers::tests::text_pdf("Other")).unwrap();
        h.state_mut().active = Some(0);
        h.run_steps(2);
        if !drawable {
            h.state_mut().views[0].content.draft = Some(draft(None, "\u{4e2d}"));
            h.run_steps(2);
        }
        let ctx = h.ctx.clone();
        h.state_mut().run_menu_command(&ctx, &CommandRef::with_params(DOCUMENT, serde_json::json!({ "index": 1 })));
        h.run_steps(2);
        assert_eq!(h.state().active, Some(usize::from(drawable)));
        assert_eq!(h.state().views[0].content.draft.is_some(), !drawable);
        assert_eq!(added(&h), if drawable { 2 } else { 1 });
    }
}

/// It goes with its own page, and stays open when another one is to go or the pages can't be deleted.
#[test]
fn a_text_that_cannot_be_drawn_goes_only_with_its_page() {
    for (pages_to_go, goes) in [(vec![0], true), (vec![1], false), (vec![0, 1], false)] {
        let mut h = open();
        h.state_mut().views[0].content.draft = Some(draft(None, "\u{4e2d}"));
        h.run_steps(2);
        assert_eq!(h.state_mut().apply_edit(Edit::DeletePages { pages: pages_to_go.clone() }), goes, "{pages_to_go:?}");
        h.run_steps(2);
        assert_eq!(h.state().views[0].content.draft.is_none(), goes, "{pages_to_go:?}");
        assert_eq!(pages(&h), if goes { 1 } else { 2 }, "{pages_to_go:?}");
    }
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

/// A composition began in the field: its end is the field's, with a menu open too, and a new one isn't.
#[test]
fn a_composition_ends_in_its_field_with_a_menu_open() {
    let compose = |text: &str| Event::Ime(egui::ImeEvent::Preedit { text: text.into(), active_range_chars: None });
    for (end, left) in [(Event::Ime(egui::ImeEvent::Commit("ka".into())), "thereka"), (compose(""), "there")] {
        let mut h = finding("there");
        h.event(compose("k"));
        h.run_steps(2);
        press(&mut h, Key::F10);
        press(&mut h, Key::ArrowDown);
        assert!(menu_shown(&h.ctx));
        h.event(compose("other"));
        h.event(end);
        h.run_steps(2);
        assert_eq!(found(&h), left);
    }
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

/// Each choice is heard by itself, in the order they were made, and waits for a menu to close, but not for long.
#[test]
fn choices_are_pressed_one_by_one_once_no_menu_is_open() {
    let mut h = organize();
    let ctx = h.ctx.clone();
    for id in [DELETE, SELECT_ALL] {
        h.state_mut().run_menu_command(&ctx, &CommandRef::new(id));
    }
    h.run_steps(4);
    assert_eq!((pages(&h), h.state().views[0].selected.len()), (1, 1), "the page went, and then what is left was selected");

    // At 60 frames a second, as on a screen: the menu takes some to close.
    for (waited, pressed) in [(10, true), (70, false)] {
        let mut h = organize_at(1.0 / 60.0);
        click(&mut h, "Edit");
        h.run_steps(5);
        assert!(menu_shown(&h.ctx));
        let ctx = h.ctx.clone();
        h.state_mut().run_menu_command(&ctx, &CommandRef::new(DELETE));
        h.run_steps(waited);
        assert_eq!(pages(&h), 2, "a menu is open");
        press(&mut h, Key::Escape);
        h.run_steps(20);
        assert!(!menu_shown(&h.ctx));
        assert_eq!(pages(&h), if pressed { 1 } else { 2 }, "after {waited} frames");
    }
}
