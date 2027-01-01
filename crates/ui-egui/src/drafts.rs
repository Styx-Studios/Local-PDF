//! What a person has begun in a document and that is no edit of it yet: a measurement still being clicked, a comment still
//! being written. A close counts it as a change of the document ([`LocalPDFApp::drafted`]), and its Save makes the edits
//! before the file is written ([`LocalPDFApp::commit_drafts`]). A save in the middle of the work leaves it alone.
//!
//! What is typed on the page and in the fields is committed by every save, in `editing.rs`.

use localpdf_engine::{Edit, NewAnnotation, NoteIcon, Shape};
use localpdf_render::DocInfo;

use crate::comments::{CommentTool, Composer, ComposerKind};
use crate::{LocalPDFApp, QuickTool, RightPanel};

fn typed(text: &str) -> bool {
    !text.trim().is_empty()
}

/// What comment `index` of `page` says in the document.
fn written(info: &DocInfo, page: usize, index: usize) -> &str {
    info.annotations.iter().find(|a| a.page == page && a.index == index).and_then(|a| a.contents.as_deref()).unwrap_or_default()
}

/// Whether the text box on the page has something to keep: a comment opened and left as it was has nothing.
fn composed(info: &DocInfo, composer: &Composer) -> bool {
    match composer.kind {
        ComposerKind::Edit(index) => composer.text.trim_end() != written(info, composer.page, index).trim_end(),
        _ => typed(&composer.text),
    }
}

/// The same of the comment being changed in the panel.
fn rewritten(info: &DocInfo, (page, index, text): &(usize, usize, String)) -> bool {
    text != written(info, *page, *index)
}

impl LocalPDFApp {
    /// Whether tab `index` has such work, and Save would keep it. What nobody sees does not count (a reply under a closed
    /// panel, the points of a tool that was put away), nor what is no measurement yet, like its first point.
    pub(crate) fn drafted(&self, index: usize) -> bool {
        let (Some(view), panel) = (self.views.get(index), self.right == Some(RightPanel::Comments)) else { return false };
        let Some(doc) = self.session.get(view.id) else { return false };
        let comments = &view.comments;
        let composed = comments.composer.as_ref().is_some_and(|c| composed(&doc.info, c));
        let replied = typed(&comments.reply) && comments.selected.is_some();
        let edited = comments.editing.as_ref().is_some_and(|editing| rewritten(&doc.info, editing));
        composed || panel && (typed(&comments.add_box) || replied || edited) || self.measured(index)
    }

    /// Whether the measurement being made in tab `index` has the points it needs.
    fn measured(&self, index: usize) -> bool {
        let QuickTool::Measure(tool) = self.quick_tool else { return false };
        self.views.get(index).is_some_and(|view| view.measure.tool == Some(tool) && view.measure.can_finish())
    }

    /// Makes the edits of [`Self::drafted`] in the active tab, as one step to undo. `false` when the document refused them:
    /// everything stays as it was, and the reason was shown.
    pub(crate) fn commit_drafts(&mut self) -> bool {
        self.commit_drafts_of(true)
    }

    /// [`Self::commit_drafts`] before pages change places, for what has a page already. The box of the Comments panel has
    /// none until its note is made: it goes on.
    pub(crate) fn commit_page_drafts(&mut self) -> bool {
        self.commit_drafts_of(false)
    }

    fn commit_drafts_of(&mut self, closing: bool) -> bool {
        let Some((index, _)) = self.active_ids() else { return true };
        if !self.drafted(index) {
            return true;
        }
        let measured = self.measured(index);
        let panel = self.right == Some(RightPanel::Comments);
        let prefs = self.comment_prefs.clone();
        let units = self.units;
        let Some(view) = self.views.get_mut(index) else { return true };
        let Some(doc) = self.session.get(view.id) else { return true };
        let info = &doc.info;
        let (comments, measure) = (&mut view.comments, &mut view.measure);
        // Each edit, with what to put back if the document refuses them. What was opened and not changed stays open.
        let mut edits: Vec<(Edit, Draft)> = Vec::new();
        // The texts of comments that exist go first: a new comment may move the others of its page along.
        if panel && let Some((page, index, text)) = comments.editing.take_if(|editing| rewritten(info, editing)) {
            edits.push((Edit::SetAnnotationContents { page, index, text: text.clone() }, Draft::Editing((page, index, text))));
        }
        if panel
            && typed(&comments.reply)
            && let Some((page, index)) = comments.selected
        {
            let reply = std::mem::take(&mut comments.reply);
            edits.push((Edit::ReplyToAnnotation { page, index, text: reply.trim().to_string(), author: prefs.author.clone() }, Draft::Reply(reply)));
        }
        if let Some(composer) = comments.composer.take_if(|c| composed(info, c)) {
            let quads = comments.replace.clone();
            if let Some(edit) = crate::comments::posted(comments, info, &prefs, composer.clone()) {
                edits.push((edit, Draft::Composer(composer, quads)));
            }
        }
        if closing && panel && typed(&comments.add_box) {
            let page = view.current.min(info.pages.len().saturating_sub(1));
            if let Some(at) = info.pages.get(page).map(|p| p.view_to_user(p.width - 44.0, 24.0)) {
                let text = std::mem::take(&mut comments.add_box);
                let note = NewAnnotation {
                    page,
                    shape: Shape::Note { at: [f64::from(at[0]), f64::from(at[1])], icon: NoteIcon::Comment },
                    style: prefs.style(CommentTool::Note),
                    contents: text.trim().to_string(),
                    author: prefs.author.clone(),
                };
                edits.push((Edit::AddAnnotation(note), Draft::AddBox(text)));
            }
        }
        if measured {
            let (points, page, scale) = (measure.points.clone(), measure.page, measure.scale.clone());
            if let Some(edit) = measure.finished(doc, &prefs.author, units) {
                edits.push((edit, Draft::Measurement(points, page, scale)));
            }
        }
        let (mut edits, drafts): (Vec<Edit>, Vec<Draft>) = edits.into_iter().unzip();
        let edit = match edits.len() {
            0 => return true,
            1 => edits.remove(0),
            _ => Edit::Batch { label: tl!("Comments").into(), edits },
        };
        if self.apply_edit(edit) {
            return true;
        }
        if let Some(view) = self.views.get_mut(index) {
            for draft in drafts {
                draft.put_back(view);
            }
        }
        false
    }
}

/// What was typed or clicked, kept while its edit is tried.
enum Draft {
    Editing((usize, usize, String)),
    Reply(String),
    Composer(Composer, Option<Vec<[f64; 8]>>),
    AddBox(String),
    Measurement(Vec<localpdf_engine::measure::Point>, Option<usize>, Option<localpdf_engine::measure::Scale>),
}

impl Draft {
    fn put_back(self, view: &mut crate::DocView) {
        match self {
            Self::Editing(editing) => view.comments.editing = Some(editing),
            Self::Reply(reply) => view.comments.reply = reply,
            Self::Composer(composer, quads) => {
                view.comments.composer = Some(composer);
                view.comments.replace = quads;
            }
            Self::AddBox(text) => view.comments.add_box = text,
            Self::Measurement(points, page, scale) => {
                (view.measure.points, view.measure.page, view.measure.scale) = (points, page, scale);
            }
        }
    }
}
