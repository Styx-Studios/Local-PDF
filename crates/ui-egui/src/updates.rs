//! Help ▸ Check for updates and the check at start, through `craft_update`: the flow itself is its
//! `Updater`; this module supplies the suite, the quit path and the status dialog.

use craft_update::updater::{CheckSource, Status, Updater};
use egui::{Align, Layout};

use crate::{LocalPDFApp, theme, widgets};

/// Where every LocalPDF release is listed.
pub const RELEASES_PAGE: &str = "https://github.com/Styx-Studios/Local-PDF/releases";

/// Stands in for the network in tests.
pub type UpdateSource = CheckSource;

/// Whether the check at start runs: the preference, on by default. The decision is a function of
/// its own because really calling the check goes to the network, which tests don't.
pub fn check_at_start_enabled(app: &LocalPDFApp) -> bool {
    app.check_updates_at_startup
}

pub(crate) struct Updates {
    pub(crate) updater: Updater,
    /// The Updates dialog is showing.
    pub(crate) open: bool,
    /// Ask for a newer release at start; the desktop app turns it on, so tests never reach the network.
    startup_check: bool,
    check_requested: bool,
}

/// An updater with the folders of `root`, for a test of the real card.
#[cfg(test)]
pub(crate) fn updater_in(root: &std::path::Path) -> Updater {
    Updater::new(&craft_update::suite::LOCALPDF, env!("CARGO_PKG_VERSION")).with_paths(craft_update::Paths::under(root))
}

/// An updater that asks `source` in the place of the network, and touches no folder.
fn stood_in(source: UpdateSource) -> Updater {
    Updater::new(&craft_update::suite::LOCALPDF, env!("CARGO_PKG_VERSION")).with_source(source)
}

impl Updates {
    /// The real updater from now on: the network and the app's folders ([`LocalPDFApp::use_system`]).
    pub(crate) fn use_system(&mut self) {
        self.updater = crate::system::updater();
        self.startup_check = true;
    }
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            updater: stood_in(std::sync::Arc::new(|| Err("this window does not look for updates".into()))),
            open: false,
            startup_check: false,
            check_requested: false,
        }
    }
}

impl LocalPDFApp {
    /// Whether the app asks for a newer release on its first frame (off until the desktop app turns it on).
    pub fn set_startup_update_check(&mut self, on: bool) {
        self.updates.startup_check = on;
    }

    /// Replaces the network with `source` (tests).
    pub fn set_update_source(&mut self, source: UpdateSource) {
        self.updates.updater = stood_in(source);
    }

    /// Help ▸ Check for updates: ask for the latest release and show the outcome.
    pub fn check_for_updates(&mut self) {
        {
            self.updates.open = true;
            self.updates.check_requested = true;
        }
    }

    /// Starts the checks and picks up their answers (each frame).
    pub(crate) fn poll_updates(&mut self) {
        {
            let Some(ctx) = self.ctx.clone() else { return };
            let enabled = check_at_start_enabled(self);
            let updates = &mut self.updates;
            if std::mem::take(&mut updates.check_requested) {
                updates.updater.check_now(&ctx);
            } else if updates.startup_check && enabled {
                updates.updater.check_at_start(&ctx);
            }
            updates.updater.tick(&ctx);
        }
    }
}

/// The startup prompt, and the Updates dialog that answers Help ▸ Check for updates.
pub(crate) fn dialog(app: &mut LocalPDFApp, ctx: &egui::Context) {
    {
        // The restart helper is scheduled before the app closes, so no update starts over open work.
        app.update_step(ctx, Updater::show_unless);
        // A requested check that found a release is answered by the prompt, not by this dialog.
        if app.updates.open && !app.updates.check_requested && matches!(app.updates.updater.status(), Status::Idle) {
            app.updates.open = false;
        }
    }
    if !app.updates.open {
        return;
    }
    let t = theme::Tokens::get(ctx);
    let current = env!("CARGO_PKG_VERSION");
    let mut close = false;
    let modal = crate::widgets::show_modal(ctx, "updates", |ui| {
        ui.set_width(420.0);
        ui.horizontal(|ui| {
            ui.add(crate::icons::image(craft_icons::Icon::CheckForUpdates.name(), 22.0, t.accent));
            ui.label(egui::RichText::new(tl!("Check for updates")).font(theme::semibold(16.0)));
        });
        ui.add_space(8.0);
        match app.updates.updater.status() {
            Status::Idle => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tl!("Checking for a newer version…"));
                });
            }
            Status::Checking => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tl!("Checking for a newer version…"));
                });
            }
            Status::UpToDate => {
                ui.label(crate::i18n::fmt(tl!("Local PDF {c} is up to date."), &[("c", current)]));
            }
            Status::Failed(e) => {
                ui.label(crate::i18n::fmt(tl!("Couldn't check for updates: {e}"), &[("e", e)]));
                ui.label(
                    egui::RichText::new(crate::i18n::fmt(
                        tl!("You have version {c}. All releases are listed at {page}."),
                        &[("c", current), ("page", RELEASES_PAGE)],
                    ))
                    .color(t.text_muted),
                );
            }
        }
        ui.add_space(10.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::pill_button(ui, tl!("Close"), true).clicked() {
                close = true;
            }
        });
    });
    if modal.should_close() {
        close = true;
    }
    if close {
        app.updates.open = false;
        app.updates.updater.dismiss_status();
    }
}
