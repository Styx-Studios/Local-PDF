//! What a close would lose, and what is written when there is no time to ask.
//!
//! An update closes the app through the normal path, whose question covers the documents alone, so it waits while anything
//! else would go too ([`LocalPDFApp::open_work`]). The end of the Windows session asks nothing at all: what can be
//! written then is written ([`LocalPDFApp::save_for_session_end`]).

use std::time::{Duration, Instant};

use craft_update::updater::{Action, Updater};

use crate::comments::Gesture;
use crate::{Dialog, LocalPDFApp, QuickTool, RightPanel};

/// How long background work that reports nothing new still holds an update. It should end by itself; a printer driver or a
/// network folder that never answers must not hold every update from then on.
const STUCK: Duration = Duration::from_secs(10 * 60);

/// The background work as it was last seen, and since when it has said the same.
#[derive(Default)]
pub(crate) struct Progress(Option<(String, Instant)>);

impl Progress {
    /// Takes what the work says at `now`; whether it is still worth waiting for.
    fn moving(&mut self, says: String, now: Instant) -> bool {
        if says.is_empty() {
            self.0 = None;
            return false;
        }
        match &self.0 {
            Some((last, since)) if *last == says => now.saturating_duration_since(*since) < STUCK,
            _ => {
                self.0 = Some((says, now));
                true
            }
        }
    }
}

impl LocalPDFApp {
    /// The update card for this frame (`show` is [`Updater::show_unless`]), and what it asks for.
    pub(crate) fn update_step(&mut self, ctx: &egui::Context, show: impl FnOnce(&mut Updater, &egui::Context, Option<&str>) -> Action) {
        let held_by = self.open_work(ctx, Instant::now());
        match show(&mut self.updates.updater, ctx, held_by) {
            Action::None => {}
            Action::OpenUrl(url) => self.open_url(&url),
            // The update waits for the window to close: the normal path, which still asks about a document changed since.
            Action::Close => {
                self.request_quit(ctx);
            }
        }
    }

    /// What the person started that closing the app now would lose, in the words the update's card refuses with: what to do
    /// about it, the nearest to them first. `None`: nothing. Each line ends by itself in a bounded time or is on the screen
    /// for the person to end: what can stay for good out of sight is not here, or an update would never install and nobody
    /// would know why. What a close loses all the same is in `AGENTS.md`.
    pub(crate) fn open_work(&mut self, ctx: &egui::Context, now: Instant) -> Option<&'static str> {
        // Unsaved documents, and what is typed on their pages and in their fields.
        let documents = self.first_dirty().is_some();
        let questions = self.close_request.is_some()
            || self.pending_overwrite.is_some()
            || self.password_prompt.as_ref().is_some_and(|p| !p.input.is_empty())
            || self.unlock_prompt.as_ref().is_some_and(|p| !p.input.is_empty())
            || self.image_import.is_some()
            // A file dialog of the system.
            || self.pickers.pending();
        let dialogs = self.dialog.is_some_and(holds) || self.ai.settings_open;
        let combining = self.combine_tab.open && !self.combine_draft.is_empty();
        let dragging = ctx.input(|i| i.pointer.any_down());
        // The AI's requests have their own time limits; background work gets one here.
        let says = self.background_work();
        let working = self.closing_progress.moving(says, now) || self.ai.working();
        if questions || dialogs {
            Some(tl!("Answer or close the open dialog first; the update restarts the app."))
        } else if dragging || self.typing_a_comment() || self.typing_a_bookmark() || self.measuring() {
            Some(tl!("Finish or cancel what you are drawing or typing first; the update restarts the app."))
        } else if documents || combining {
            Some(tl!("Save or close your documents first; the update restarts the app."))
        } else if working {
            Some(tl!("Wait for the work in progress to finish first; the update restarts the app."))
        } else {
            None
        }
    }

    /// A comment being written or drawn where the person sees it: the document in front.
    fn typing_a_comment(&self) -> bool {
        let Some(view) = self.active.and_then(|i| self.views.get(i)) else { return false };
        let comments = &view.comments;
        let typed = |text: &str| !text.trim().is_empty();
        let panel = self.right == Some(RightPanel::Comments) && (typed(&comments.reply) || typed(&comments.add_box) || comments.editing.is_some());
        // The points clicked so far of a polygon or connected lines: no button is down between them.
        let drawing = matches!(&comments.gesture, Some(Gesture::Draw { tool, .. }) if tool.clicks_points());
        panel || drawing || comments.composer.as_ref().is_some_and(|c| typed(&c.text))
    }

    /// Whether the document in front has points of a measurement on the screen: they are drawn while its tool is chosen.
    fn measuring(&self) -> bool {
        let QuickTool::Measure(tool) = self.quick_tool else { return false };
        self.active.and_then(|i| self.views.get(i)).is_some_and(|view| view.measure.tool == Some(tool) && !view.measure.points.is_empty())
    }

    fn typing_a_bookmark(&self) -> bool {
        self.active.is_some() && self.right == Some(RightPanel::Bookmarks) && self.bookmark_rename.is_some()
    }

    /// What the work on other threads says of itself, empty when there is none.
    fn background_work(&self) -> String {
        let mut says = String::new();
        let mut say = |what: String| says.push_str(&what);
        for (sent, sheets) in self.print_tasks.sent() {
            say(format!("print {sent}/{sheets};"));
        }
        if let Some(Ok(status)) = self.export_status.as_ref().map(|s| s.lock()) {
            say(format!("export {:?};", status.as_ref().map(|(done, total, _)| (done, total))));
        }
        // An automatic run was started by Edit, not by the person: it starts again by itself.
        if let Some(Ok(p)) = self.ocr_run.as_ref().filter(|run| run.automatic.is_none()).map(|run| run.progress.lock()) {
            say(format!("ocr {}/{};", p.done, p.total));
        }
        if let Some(Ok(p)) = self.ocr_batch.as_ref().map(|b| b.lock()) {
            say(format!("batch {}/{};", p.done, p.total));
        }
        if let Some(Ok(p)) = self.optimize_run.as_ref().map(|run| run.progress.lock()) {
            say(format!("optimize {:?};", p.stage));
        }
        if let Some(Ok(p)) = self.action_run.as_ref().map(|run| run.lock()) {
            say(format!("action {}/{};", p.done, p.total));
        }
        if self.document_copy.is_some() {
            say("copy;".into());
        }
        says
    }

    /// Asks whether to save before a close. What would cover the question, or take its keys, goes first: the update card, the
    /// menus and lists that are open, and the palette.
    pub(crate) fn ask_to_save(&mut self, request: crate::CloseRequest) {
        self.updates.updater.dismiss_offer();
        if let Some(ctx) = &self.ctx {
            egui::Popup::close_all(ctx);
        }
        self.palette_open = false;
        self.close_request = Some(request);
    }

    /// The Windows session is ending, and nothing else of the app may run again: the documents changed since the last
    /// autosave go to the recovery folder. The session can still go on, so nothing is closed, committed or asked.
    pub(crate) fn save_for_session_end(&mut self) {
        self.autosave_now();
    }
}

/// Whether `dialog` holds something typed or chosen. The others show what is there, or a question asked again at no cost.
fn holds(dialog: Dialog) -> bool {
    match dialog {
        Dialog::WordCount
        | Dialog::About
        | Dialog::Shortcuts
        | Dialog::Revert
        | Dialog::RedactApply
        | Dialog::Sanitize
        // Its snapshots stay on the disk, and the next start offers them again.
        | Dialog::Recovery
        | Dialog::AuditSpace
        | Dialog::CertificateViewer
        // Its settings apply as they are changed.
        | Dialog::Preferences => false,
        Dialog::CreateImages
        | Dialog::Properties(_)
        | Dialog::Split
        | Dialog::NumberPages
        | Dialog::Protect
        | Dialog::PageBoxes
        | Dialog::Marks(_)
        | Dialog::Export(_)
        | Dialog::Signature
        | Dialog::CommentProps
        | Dialog::ReplacePages
        | Dialog::FieldProps
        | Dialog::BulkFieldProps
        | Dialog::RedactPages
        | Dialog::RedactSearch
        | Dialog::RedactProps
        | Dialog::Print
        | Dialog::OverwriteChanged
        | Dialog::LinkProps
        | Dialog::Extract
        | Dialog::RotatePages
        | Dialog::RemoveHidden
        | Dialog::SummarizeComments
        | Dialog::Sign
        | Dialog::Optimize
        | Dialog::DuplicateField
        | Dialog::FieldTable
        | Dialog::AccessibilityOptions
        | Dialog::RecognizeText
        | Dialog::JsConsole
        | Dialog::DocumentJs
        | Dialog::CompareFiles
        | Dialog::ActionWizard
        | Dialog::PdfA
        | Dialog::CreateStamp
        | Dialog::AltText => true,
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
