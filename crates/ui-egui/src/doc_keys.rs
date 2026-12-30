//! Whether the document hears the keyboard: the one place that decides.
//!
//! Delete, Backspace, the arrows and the plain letters act on what is selected on the page. With a dialog or a menu open
//! they are not for the page, even when nothing has the focus: a menu opened with the mouse takes none, and neither does a
//! question that just came up. Every reader of a plain key asks [`free`] (or [`kept`], where a focused button may stay
//! focused), and none decides by itself.
//!
//! What is open is seen at the start of the pass ([`begin_pass`]), before anything reads a key: the Esc that closes a menu
//! is then the menu's only, whichever of the two is drawn first.

use egui::{Context, Id};

use crate::LocalPDFApp;

/// The areas (`egui::Area`) drawn as a menu, which egui doesn't know to be one: each says so with [`menu`] as it is drawn.
/// A new `Area::new` needs its row here or in [`NOT_MENUS`]: a test reads the crate for them.
#[cfg(test)]
const MENUS: &[(&str, &str)] =
    &[("combine_ui.rs", "combine-unlock"), ("forms_ui.rs", "date-picker"), ("forms_ui.rs", "form-choices"), ("palette.rs", "palette")];

/// The areas that leave the keys alone: what shows something, a bar of buttons, and an editor on the page, whose text field
/// has the focus.
#[cfg(test)]
const NOT_MENUS: &[(&str, &str)] = &[
    ("camera_ui.rs", "camera-bar"),
    ("canvas.rs", "canvas-hover"),
    ("canvas.rs", "text-selection-actions"),
    ("canvas.rs", "page-size-hint"),
    ("canvas.rs", "find-bar"),
    ("canvas.rs", "quick-bar"),
    ("comments.rs", "comment-composer"),
    ("content_ui.rs", "added-text"),
    ("edit_text_ui.rs", "edit-text-line"),
    ("fill_sign.rs", "fill-text"),
    ("forms_ui.rs", "form-editor"),
    ("forms_ui.rs", "form-toggle"),
    ("widgets.rs", "toast"),
    ("widgets.rs", "progress-notice"),
    ("window_controls.rs", "window_resize_edges"),
    ("window_controls.rs", "window-buttons-over-dialog"),
];

fn kept_id() -> Id {
    Id::unique("doc-keys-kept")
}

fn menu_id() -> Id {
    Id::unique("doc-keys-menu")
}

/// Called as a menu of our own is drawn: it has the keys until a pass goes by without it.
pub(crate) fn menu(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(menu_id(), pass));
}

/// What is on the screen now, over the document.
fn covered(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let ours = ctx.data(|d| d.get_temp::<u64>(menu_id())).is_some_and(|drawn| drawn + 1 >= pass);
    ours || egui::Popup::is_any_open(ctx)
        || ctx.memory(|m| m.top_modal_layer().is_some())
        || craft_menu::bar::is_open(ctx)
        || craft_menu::bar::is_focused(ctx)
}

/// Start of a pass, before anything reads the keyboard.
pub(crate) fn begin_pass(app: &LocalPDFApp, ctx: &Context) {
    let kept = app.modal_open() || app.palette_open || covered(ctx);
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(kept_id(), (pass, kept)));
}

/// A dialog, a question or a menu keeps the keys of this pass from the document.
pub(crate) fn kept(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, bool)>(kept_id())).is_some_and(|(at, kept)| kept && at == pass) || covered(ctx)
}

/// The keys of this pass are the document's: nothing over it has them, and nothing has the focus.
pub(crate) fn free(ctx: &Context) -> bool {
    !ctx.egui_wants_keyboard_input() && !kept(ctx)
}

#[cfg(test)]
#[path = "doc_keys_tests.rs"]
mod tests;
