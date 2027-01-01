//! ⌘V / Ctrl+V over the document: a picture goes on the page, and in Organize Pages the copied pages go in.
//!
//! egui turns the shortcut into an event of what it found, text or a picture, and only when it found neither does the key
//! itself come (`PATCHES.md` of the egui fork, S5): files copied in the file manager, the empty text that
//! [`LocalPDFApp::copy_pages`] leaves, or nothing. One press is an event or a key, never both, and the release says
//! nothing: it does not come after an event.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Event, Key, Modifiers};

use crate::create_ui::{Clip, png_from_rgba};
use crate::{LocalPDFApp, doc_keys};

/// The picture files the app takes, by extension.
pub(crate) const PICTURES: [&str; 10] = ["png", "jpg", "jpeg", "tif", "tiff", "gif", "bmp", "jp2", "j2k", "jpx"];
/// The most copied files one paste places.
const MAX_FILES: usize = 20;
/// The largest picture file pasted.
const MAX_FILE_BYTES: u64 = 200 << 20;

/// What the paste shortcut brought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Came {
    Text,
    Picture,
    /// The key alone: egui found nothing it has an event for.
    Key,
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

/// The paste asked for in this pass. A key held down asks once.
pub(crate) fn came(ctx: &egui::Context) -> Option<Came> {
    ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            Event::Paste(_) => Some(Came::Text),
            Event::PasteImage(_) => Some(Came::Picture),
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } if is_paste(*key, *modifiers) => Some(Came::Key),
            _ => None,
        })
    })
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

/// Whether a paste that finds an empty text comes as the key. Not on Wayland, where the clipboard answers too late for it,
/// nor on macOS, where ⌘V is the menu bar's.
pub(crate) fn empty_text_comes_as_the_key() -> bool {
    let wayland = || ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].iter().any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()));
    !cfg!(target_os = "macos") && (cfg!(windows) || !wayland())
}

fn is_picture_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURES.iter().any(|p| p.eq_ignore_ascii_case(e)))
}

/// The bytes of the picture file at `path`: a regular file, and not one of any size.
fn read_picture(path: &Path) -> Result<Vec<u8>, String> {
    let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !about.is_file() {
        return Err("not a file".into());
    }
    if about.len() > MAX_FILE_BYTES {
        return Err("larger than 200 MB".into());
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

impl LocalPDFApp {
    /// The paste shortcut over the page of tab `i`: a picture on the clipboard (a screenshot, one copied in a browser) or
    /// copied picture files are placed on the current page, as Add Image does. Text has no place there.
    /// Organize Pages keeps the shortcut for pages, Prepare Form for fields, and text fields for text.
    pub(crate) fn paste_on_page(&mut self, i: usize, ctx: &egui::Context) {
        let Some(came) = came(ctx).filter(|came| *came != Came::Text) else { return };
        let Some(view) = self.views.get(i) else { return };
        if !doc_keys::free(ctx) || view.organize || view.forms.focus.is_some() || self.is_preparing() {
            return;
        }
        // The pixels of the event are second best: egui's colours lose some of a translucent one.
        let found = match (came, self.clipboard()) {
            (Came::Picture, Some(image @ Clip::Image { .. })) => Some(image),
            (Came::Picture, _) => picture(ctx),
            (_, found) => found,
        };
        match found {
            Some(Clip::Image { width, height, rgba }) => match png_from_rgba(width, height, &rgba) {
                Ok(png) => {
                    self.add_image("Pasted image.png".into(), png);
                }
                Err(e) => self.notify_fmt("Couldn't read {name}: {e}", &[("name", tl!("Clipboard")), ("e", &e)]),
            },
            Some(Clip::Files(files)) => self.add_picture_files(files),
            // The clipboard changed since the key was pressed.
            Some(Clip::Text(_)) => {}
            None => self.notify_tr("The clipboard has no image or text"),
        }
    }

    /// Places the pictures among the copied `files` on the current page, each as a step to undo.
    fn add_picture_files(&mut self, files: Vec<PathBuf>) {
        let pictures: Vec<PathBuf> = files.into_iter().filter(|path| is_picture_file(path)).take(MAX_FILES).collect();
        if pictures.is_empty() {
            self.notify_tr("The clipboard has no image or text");
        }
        for path in pictures {
            match read_picture(&path) {
                Ok(bytes) => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    // Why it was refused is on the screen, and the next one would cover it.
                    if !self.add_image(name, bytes) {
                        return;
                    }
                }
                Err(e) => {
                    self.notify_fmt("Couldn't read {name}: {e}", &[("name", &path.display().to_string()), ("e", &e)]);
                    return;
                }
            }
        }
    }

    /// The paste shortcut in Organize Pages: the pages copied here, unless something else was copied since. Copying them
    /// left the clipboard with an empty text, so whatever is there now is newer.
    pub(crate) fn paste_pages_key(&mut self, came: Came) {
        let ours = if self.empty_text_comes_as_the_key { came == Came::Key && self.clipboard().is_none() } else { came != Came::Picture };
        if ours {
            self.paste_pages();
        } else {
            self.notify_tr("Copy or cut pages first");
        }
    }

    /// End of a frame: empties the clipboard for the pages just copied, which it can't hold.
    pub(crate) fn empty_clipboard_for_pages(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.pages_copied) && self.empty_text_comes_as_the_key {
            ctx.copy_text(String::new());
        }
    }
}

#[cfg(test)]
#[path = "paste_tests.rs"]
mod tests;
