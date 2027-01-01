//! ⌘V / Ctrl+V over the document: a picture goes on the page, and in Organize Pages the copied pages go in.
//!
//! egui turns the shortcut into an event of what it found, text or a picture, and only when it found neither does the key
//! itself come (`PATCHES.md` of the egui fork, S5): files copied in the file manager, or nothing. One press is an event or
//! a key, never both, and the release says nothing: it does not come after an event.
//!
//! Pages copied here can't go on the clipboard, so they are pasted only while nothing was copied after them, which
//! [`LastCopy`] is the way to know.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Event, Key, Modifiers};

use crate::create_ui::{Clip, png_from_rgba};
use crate::system::ClipboardBusy;
use crate::{LocalPDFApp, doc_keys};

/// The picture files the app takes, by extension.
pub(crate) const PICTURES: [&str; 10] = ["png", "jpg", "jpeg", "tif", "tiff", "gif", "bmp", "jp2", "j2k", "jpx"];
/// The most copied files one paste places.
const MAX_FILES: usize = 20;
/// The largest picture file pasted, in MB.
const MAX_FILE_MB: u64 = 200;
/// The clipboard has something, and nothing for the page.
const ONLY_IMAGES: &str = "Only images can be pasted on the page";

/// What the paste shortcut brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Came {
    Text,
    Picture,
    /// The key alone: egui found nothing it has an event for.
    Key,
}

/// A clipboard key pressed in Organize Pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageKey {
    Copy,
    Cut,
    Paste(Came),
}

/// How the app knows whether something was copied after the pages it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LastCopy {
    /// Windows counts the changes of the clipboard. Copying pages empties it and keeps the count, and they are the last
    /// copy until it is another: an empty clipboard says nothing, other programs empty it too.
    Count,
    /// X11: copying pages leaves an empty text, and they are the last copy while the clipboard has nothing.
    EmptyText,
    /// Wayland, where the clipboard answers too late for an empty text to come as the key, and macOS, where the shortcut is
    /// the menu bar's. The clipboard is left alone, and only a picture or files are known to be newer.
    Unknown,
}

impl LastCopy {
    pub(crate) fn of_this_system() -> LastCopy {
        let wayland = || ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
        if cfg!(windows) {
            LastCopy::Count
        } else if cfg!(target_os = "macos") || wayland() {
            LastCopy::Unknown
        } else {
            LastCopy::EmptyText
        }
    }
}

/// Stands in for the clipboard's count of its changes (tests).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipboardCount {
    pub changes: u32,
    /// Another program has the clipboard open: it can't be read or emptied.
    pub busy: bool,
}

/// Whether `key` with `modifiers` is the paste shortcut, as egui takes it: ⌘V or Ctrl+V, Shift+Insert, the Paste key.
fn is_paste(key: Key, modifiers: Modifiers) -> bool {
    !modifiers.alt
        && match key {
            Key::V => modifiers.command && !modifiers.shift,
            Key::Insert => modifiers.shift && !modifiers.command,
            Key::Paste => !modifiers.shift,
            _ => false,
        }
}

/// The paste `event` asks for. A key held down asks once; a text comes again for as long as the key is held.
fn paste(event: &Event) -> Option<Came> {
    match event {
        Event::Paste(_) => Some(Came::Text),
        Event::PasteImage(_) => Some(Came::Picture),
        Event::Key { key, pressed: true, repeat: false, modifiers, .. } if is_paste(*key, *modifiers) => Some(Came::Key),
        _ => None,
    }
}

/// The clipboard keys of this pass, in the order they were pressed: a copy and its paste can come in one.
pub(crate) fn page_keys(ctx: &egui::Context) -> Vec<PageKey> {
    let mut keys: Vec<PageKey> = ctx.input(|i| {
        let key = |event: &Event| match event {
            Event::Copy => Some(PageKey::Copy),
            Event::Cut => Some(PageKey::Cut),
            event => paste(event).map(PageKey::Paste),
        };
        i.events.iter().filter_map(key).collect()
    });
    keys.dedup();
    keys
}

/// The pixels that came with the shortcut.
fn picture(ctx: &egui::Context) -> Option<Clip> {
    let image = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::PasteImage(image) => Some(Arc::clone(image)),
            _ => None,
        })
    })?;
    let [width, height] = image.size;
    Some(Clip::Image { width, height, rgba: image.pixels.iter().flat_map(egui::Color32::to_srgba_unmultiplied).collect() })
}

fn is_picture_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURES.iter().any(|p| p.eq_ignore_ascii_case(e)))
}

/// The bytes of the picture file at `path`: a regular file, and not one of any size.
fn read_picture(path: &Path) -> Result<Vec<u8>, String> {
    let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !about.is_file() {
        return Err(tl!("not a file").to_string());
    }
    if about.len() > MAX_FILE_MB << 20 {
        return Err(crate::i18n::fmt(tl!("larger than {n} MB"), &[("n", &MAX_FILE_MB.to_string())]));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

impl LocalPDFApp {
    /// The paste shortcut over the page of tab `i`: a picture on the clipboard (a screenshot, one copied in a browser) or
    /// copied picture files are placed on the current page, as Add Image does. Text has no place there.
    /// Organize Pages keeps the shortcut for pages, Prepare Form for fields, and text fields for text.
    pub(crate) fn paste_on_page(&mut self, i: usize, ctx: &egui::Context) {
        let Some(came) = ctx.input(|i| i.events.iter().find_map(paste)).filter(|came| *came != Came::Text) else { return };
        let Some(view) = self.views.get(i) else { return };
        if !doc_keys::free(ctx) || view.organize || view.forms.focus.is_some() || self.is_preparing() {
            return;
        }
        if self.pages_are_the_last_copy(came) {
            let args = [("place", tl!("Organize pages")), ("command", tl!("Paste after"))];
            self.notify_fmt("To paste the copied pages, open “{place}” or use “{command}” on a page thumbnail.", &args);
            return;
        }
        let found = if came == Came::Picture { Ok(picture(ctx)) } else { self.clipboard() };
        let Ok(found) = found.map_err(|busy| self.notify(busy.message())) else { return };
        match found {
            Some(Clip::Image { width, height, rgba }) => match png_from_rgba(width, height, &rgba) {
                Ok(png) => {
                    self.add_image("Pasted image.png".into(), png);
                }
                Err(e) => self.notify_fmt("Couldn't read {name}: {e}", &[("name", tl!("Clipboard")), ("e", &e)]),
            },
            Some(Clip::Files(files)) => self.add_picture_files(files),
            // From the menu: the shortcut comes as an event of its own.
            Some(Clip::Text(_)) => self.notify_tr(ONLY_IMAGES),
            None => self.notify_tr("The clipboard has no image or text"),
        }
    }

    /// Places the pictures among the copied `files` on the current page, each as a step to undo, and says which files were
    /// not placed: the first and why, and how many.
    fn add_picture_files(&mut self, files: Vec<PathBuf>) {
        if !files.iter().any(|path| is_picture_file(path)) {
            self.notify_tr(ONLY_IMAGES);
            return;
        }
        // A document that takes no picture refuses them all for the same reason.
        if localpdf_engine::commands::command("edit.image").is_some_and(|add| !self.command_enabled(add)) {
            self.execute("edit.image");
            return;
        }
        let (mut tried, mut left_out) = (0, 0);
        let mut missed: Vec<(String, String)> = Vec::new();
        for path in files {
            let name = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
            if !is_picture_file(&path) {
                missed.push((name, tl!("not an image").to_string()));
            } else if tried == MAX_FILES {
                left_out += 1;
            } else {
                tried += 1;
                if let Err(e) = read_picture(&path).and_then(|bytes| self.place_image(name.clone(), bytes)) {
                    missed.push((name, e));
                }
            }
        }
        let mut said = Vec::new();
        if let Some((name, e)) = missed.first() {
            // What reads the picture names it too. The catalogs have what it says of a file that is no picture inside.
            let e = tl!(e.strip_prefix(&format!("{name}: ")).unwrap_or(e));
            said.push(crate::i18n::fmt(tl!("Couldn't read {name}: {e}"), &[("name", name), ("e", e)]));
        }
        if missed.len() > 1 {
            said.push(crate::i18n::fmt(tl!("Files not pasted: {n}"), &[("n", &missed.len().to_string())]));
        }
        if left_out > 0 {
            let args = [("max", &*MAX_FILES.to_string()), ("n", &*left_out.to_string())];
            said.push(crate::i18n::fmt(tl!("Only {max} images are pasted at once. Left out: {n}"), &args));
        }
        if !said.is_empty() {
            self.notify(said.join("\n"));
        }
    }

    /// The clipboard keys pressed in Organize Pages.
    pub(crate) fn run_page_key(&mut self, key: PageKey) {
        match key {
            PageKey::Copy => self.copy_pages(false),
            PageKey::Cut => self.copy_pages(true),
            // With none copied, `paste_pages` says so.
            PageKey::Paste(came) if self.page_clipboard.is_none() || self.pages_are_the_last_copy(came) => self.paste_pages(),
            PageKey::Paste(_) => {
                let args = [("command", tl!("Paste after"))];
                self.notify_fmt("Something else was copied after the pages. “{command}” still pastes them.", &args);
            }
        }
    }

    /// Whether pages were copied here and nothing was copied since, in any program.
    fn pages_are_the_last_copy(&self, came: Came) -> bool {
        self.page_clipboard.is_some()
            && match self.last_copy {
                LastCopy::Count => self.pages_count.is_some() && self.pages_count == self.clipboard_count(),
                // Copied in this frame, they have yet to take the clipboard.
                LastCopy::EmptyText => self.pages_copied || (came == Came::Key && self.clipboard() == Ok(None)),
                LastCopy::Unknown => match came {
                    Came::Text => true,
                    Came::Picture => false,
                    Came::Key => !matches!(self.clipboard(), Ok(Some(Clip::Image { .. } | Clip::Files(_)))),
                },
            }
    }

    /// The pages just copied take the place of what was on the clipboard, which can't hold them: it is emptied. An error
    /// says that it still has what it had.
    pub(crate) fn take_clipboard_for_pages(&mut self) -> Result<(), String> {
        // A newer copy wins over a whole-document copy still reading its pages.
        self.document_copy = None;
        match self.last_copy {
            LastCopy::Count => {
                let before = self.clipboard_count();
                let emptied = match (&mut self.clipboard_count_override, self.system) {
                    (Some(count), _) if count.busy => Err(ClipboardBusy.message().to_owned()),
                    (Some(count), _) => {
                        count.changes += 1;
                        Ok(())
                    }
                    (None, Some(system)) => system.empty_clipboard(),
                    (None, None) => Ok(()),
                };
                // Refused, the count is the one from before: what the other program puts there is newer than the pages.
                self.pages_count = if emptied.is_ok() { self.clipboard_count() } else { before };
                emptied
            }
            LastCopy::EmptyText => {
                self.pages_copied = true;
                Ok(())
            }
            LastCopy::Unknown => Ok(()),
        }
    }

    /// How many times the clipboard changed: `clipboard_count_override` (tests), else that of the person at the window.
    fn clipboard_count(&self) -> Option<u32> {
        self.clipboard_count_override.map(|count| count.changes).or_else(|| self.system?.clipboard_count())
    }

    /// End of a frame: the empty text of the pages just copied ([`LastCopy::EmptyText`]).
    pub(crate) fn leave_empty_text_for_pages(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.pages_copied) {
            ctx.copy_text(String::new());
        }
    }
}

#[cfg(test)]
#[path = "paste_tests.rs"]
mod tests;
