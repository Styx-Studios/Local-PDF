//! What egui remembers of a text field after the app is done with it: the history of `Ctrl+Z`.
//!
//! egui drops the history of a field by itself when another text shows in it, and that of a password field when the focus
//! leaves. Three cases it cannot see:
//!
//! * a password field that goes away with the focus (Enter in the dialog): [`secret`];
//! * a field that keeps the focus while the document under it changes (`Ctrl+Tab` in the find bar): [`begin_pass`];
//! * a button that writes in a field: `TextEditState::record_edit`, where the button is.
//!
//! All of them lock the egui context: never call one from inside `ctx.data`, `ctx.input` or their `_mut` forms.

use egui::text_edit::TextEditState;
use egui::{Context, Id, Response};

use crate::LocalPDFApp;

/// The password fields shown, each with the last pass it was in.
#[derive(Clone, Default)]
struct Secrets(Vec<(Id, u64)>);

fn secrets_id() -> Id {
    Id::unique("password fields shown")
}

/// Marks a field just drawn as one for a password: once it is no longer shown nothing typed in it stays in memory, whether
/// it was hidden by dots or not.
pub(crate) fn secret(response: Response) -> Response {
    let pass = response.ctx.cumulative_pass_nr();
    response.ctx.data_mut(|d| {
        let shown = d.get_temp_mut_or_default::<Secrets>(secrets_id());
        shown.0.retain(|(id, _)| *id != response.id);
        shown.0.push((response.id, pass));
    });
    response
}

/// At the start of each pass, before anything is drawn.
pub(crate) fn begin_pass(app: &mut LocalPDFApp, ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let shown = std::mem::take(&mut d.get_temp_mut_or_default::<Secrets>(secrets_id()).0);
        let (kept, gone): (Vec<_>, Vec<_>) = shown.into_iter().partition(|(_, last)| last + 1 >= pass);
        for (id, _) in gone {
            d.remove::<TextEditState>(id);
        }
        d.get_temp_mut_or_default::<Secrets>(secrets_id()).0 = kept;
    });
    let document = app.active_ids().map(|(_, id)| id);
    if document != app.typed_over {
        app.typed_over = document;
        if let Some(field) = ctx.memory(|m| m.focused())
            && let Some(mut state) = TextEditState::load(ctx, field)
        {
            state.clear_undoer();
            state.store(ctx, field);
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::{Event, Key, Modifiers, RawInput};

    use super::*;

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    /// One frame with a focused field on `text`, or without the field.
    fn frame(app: &mut LocalPDFApp, ctx: &Context, text: Option<&mut String>, password: bool, events: Vec<Event>) -> Option<Id> {
        let (mut id, mut text) = (None, text);
        let input = RawInput { events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            begin_pass(app, ui.ctx());
            if let Some(text) = text.as_deref_mut() {
                let r = ui.add(egui::TextEdit::singleline(text).id(Id::unique("the field")).password(password));
                let r = if password { secret(r) } else { r };
                r.request_focus();
                id = Some(r.id);
            }
        });
        output.textures_delta.clear();
        id
    }

    #[test]
    fn a_password_field_that_goes_away_with_the_focus_leaves_nothing() {
        let (mut app, ctx) = (LocalPDFApp::new(), Context::default());
        let mut text = String::new();
        let id = frame(&mut app, &ctx, Some(&mut text), true, Vec::new()).unwrap();
        for part in ["Open", "Sesame"] {
            frame(&mut app, &ctx, Some(&mut text), true, vec![Event::Text(part.into())]);
        }
        assert_eq!(text, "OpenSesame");
        assert!(TextEditState::load(&ctx, id).is_some(), "still being typed");
        for _ in 0..2 {
            frame(&mut app, &ctx, None, true, Vec::new());
        }
        assert!(TextEditState::load(&ctx, id).is_none());
    }

    /// The find bar keeps the focus over `Ctrl+Tab`: undo there must not bring what was searched in the other document.
    #[test]
    fn another_document_under_the_field_being_typed_in_starts_its_undo_anew() {
        let (mut app, ctx) = (LocalPDFApp::new(), Context::default());
        let mut first = String::new();
        frame(&mut app, &ctx, Some(&mut first), false, Vec::new());
        for part in ["one", "two"] {
            frame(&mut app, &ctx, Some(&mut first), false, vec![Event::Text(part.into())]);
        }
        app.open_bytes("form.pdf", None, include_bytes!("../tests/data/form.pdf").to_vec()).unwrap();
        let mut second = String::from("other");
        for _ in 0..3 {
            frame(&mut app, &ctx, Some(&mut second), false, Vec::new());
        }
        for _ in 0..3 {
            frame(&mut app, &ctx, Some(&mut second), false, vec![key(Key::Z, Modifiers::COMMAND)]);
        }
        assert_eq!(second, "other");
    }

    /// Every password field of the app is one of [`secret`]'s.
    #[test]
    fn every_password_field_is_forgotten() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = 0;
        for entry in std::fs::read_dir(src).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("field_undo.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // `f.password()` of a file in Combine takes nothing: not a field.
            let fields = text.matches(".password(").count() - text.matches(".password()").count();
            assert_eq!(fields, text.matches("field_undo::secret(").count(), "{}", path.display());
            found += fields;
        }
        assert!(found >= 7, "the fields are still found: {found}");
    }
}
