//! What a close would lose.

use std::time::Instant;

use craft_update::updater::{Action, Updater};

use crate::LocalPDFApp;

impl LocalPDFApp {
    /// The update card for this frame (`show` is [`Updater::show_if`]), and what it asks for.
    pub(crate) fn update_step(&mut self, ctx: &egui::Context, show: impl FnOnce(&mut Updater, &egui::Context, bool) -> Action) {
        let can_close = !self.holds_open_work(ctx, Instant::now());
        match show(&mut self.updates.updater, ctx, can_close) {
            Action::None => {}
            Action::OpenUrl(url) => self.open_url(&url),
            Action::Close => {
                self.request_quit(ctx);
            }
        }
    }

    /// Whether closing the app now would lose something the person started.
    pub(crate) fn holds_open_work(&mut self, _ctx: &egui::Context, _now: Instant) -> bool {
        self.first_dirty().is_some()
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
