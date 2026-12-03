//! URL image wiring: the paste, the link dialog, the downloads, and the
//! placeholder retry.
//! The fitting helpers live in [`fit`].

use std::time::Duration;

use eframe::egui::Context;
use tarragon_canvas::{ImageSource, Item, ItemKind, Transform, image_url};
use tarragon_ui::shell::Workspace;

use super::App;
use crate::clipboard;
use crate::links::{LinkState, redacted};

mod fit;

/// The box a pasted link starts with, in scene points.
pub(super) const PLACEHOLDER_SIZE: [f32; 2] = [240.0, 180.0];
/// The notice a paste leaves when the clipboard holds no link.
pub(super) const NO_LINK_NOTICE: &str = "The clipboard holds no image link";
/// How often a running download is checked for its result.
const LINK_POLL: Duration = Duration::from_millis(200);

impl App {
    /// Read the clipboard for a pasted link and put it at `at`.
    pub(super) fn paste_link(&mut self, ctx: &Context, at: Option<[f32; 2]>) {
        match clipboard::read_text() {
            Ok(text) => self.paste_clipboard_text(ctx, text.as_deref(), at),
            Err(error) => {
                tracing::warn!("cannot read the clipboard for a link: {error}");
                self.shell
                    .canvas_mut()
                    .set_notice(Some("Cannot read the clipboard".to_owned()));
                ctx.request_repaint();
            }
        }
    }

    /// Put the link in the clipboard `text` at `at`. Text that holds no link
    /// leaves a notice, so the paste does not fail silently.
    pub(super) fn paste_clipboard_text(
        &mut self,
        ctx: &Context,
        text: Option<&str>,
        at: Option<[f32; 2]>,
    ) {
        if let Some(url) = text.and_then(image_url) {
            self.add_link(ctx, url, at);
        } else {
            self.shell
                .canvas_mut()
                .set_notice(Some(NO_LINK_NOTICE.to_owned()));
            ctx.request_repaint();
        }
    }

    /// Open the link dialog, prefilled with the clipboard's link.
    pub(super) fn ask_link(&mut self, ctx: &Context, at: Option<[f32; 2]>) {
        // An unreadable clipboard only leaves the field empty.
        let text = clipboard::read_text().unwrap_or_else(|error| {
            tracing::warn!("cannot read the clipboard for a link: {error}");
            None
        });
        self.open_link_dialog(text.as_deref(), at);
        ctx.request_repaint();
    }

    /// Open the link dialog with the link in `clipboard`, if it holds one.
    fn open_link_dialog(&mut self, clipboard: Option<&str>, at: Option<[f32; 2]>) {
        self.shell
            .canvas_mut()
            .open_link_dialog(link_prefill(clipboard), at);
    }

    /// Put the link `url` on the board at `at`, else the visible centre, and
    /// start its download. With no canvas open, one is created first, as a
    /// drop does. The item is one undo step.
    pub(super) fn add_link(&mut self, ctx: &Context, url: &str, at: Option<[f32; 2]>) {
        let Some(url) = image_url(url) else {
            return;
        };
        if self.canvas.is_none() {
            self.create_canvas(ctx);
        }
        if self.canvas.is_none() {
            return;
        }
        let at = at.unwrap_or_else(|| {
            let scene = self.shell.canvas().visible_scene();
            [scene.center().x, scene.center().y]
        });
        let pos = [
            at[0] - PLACEHOLDER_SIZE[0] / 2.0,
            at[1] - PLACEHOLDER_SIZE[1] / 2.0,
        ];
        let index = {
            let Some(open) = &mut self.canvas else {
                return;
            };
            open.document.edit(|canvas| {
                canvas.items.push(Item {
                    transform: Transform::new(pos, PLACEHOLDER_SIZE),
                    locked: false,
                    kind: ItemKind::Image {
                        source: ImageSource::Url {
                            url: url.to_owned(),
                        },
                    },
                });
            });
            open.document.canvas().items.len() - 1
        };
        self.canvas_selection = vec![index];
        self.shell
            .canvas_mut()
            .set_selection(&self.canvas_selection);
        self.shell.canvas_mut().set_notice(None);
        self.mark_canvas_edit();
        // A link that is already stored fits at once; a new one fits when
        // its download lands. The state reads the disk, so a restart still
        // counts as stored.
        if !self.canvas_links.download(url)
            && let LinkState::Ready(downloaded) = self.canvas_links.state(url)
        {
            self.fit_link_aspect(url, downloaded.size);
        }
        ctx.request_repaint();
    }

    /// Start the downloads of the visible URL images whose file is gone or
    /// never arrived. The link store keeps three at once.
    pub(super) fn request_canvas_links(&mut self, ctx: &Context) {
        if self.shell.workspace() != Workspace::Canvases {
            return;
        }
        let visible = self.visible_with_margin();
        let urls: Vec<String> = self
            .canvas
            .as_ref()
            .map(|open| {
                open.document
                    .canvas()
                    .items
                    .iter()
                    .filter(|item| super::textures::item_bounds(item).intersects(visible))
                    .filter_map(|item| match &item.kind {
                        ItemKind::Image {
                            source: ImageSource::Url { url },
                        } => Some(url.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        for url in urls {
            match self.canvas_links.state(&url) {
                LinkState::Missing => {
                    self.canvas_links.download(&url);
                }
                LinkState::Ready(downloaded) => {
                    // The stored file can be removed while the app runs.
                    if !downloaded.path.is_file() {
                        self.canvas_links.retry(&url);
                    }
                }
                LinkState::Downloading | LinkState::Failed(_) => {}
            }
        }
        if self.canvas_links.is_busy() {
            ctx.request_repaint_after(LINK_POLL);
        }
    }

    /// Apply the downloads that finished: an untouched placeholder takes the
    /// image's aspect, and a render failure for the old bytes is forgotten.
    pub(super) fn take_canvas_link_results(&mut self, ctx: &Context) {
        let done = self.canvas_links.pump();
        if done.is_empty() {
            if self.canvas_links.is_busy() {
                ctx.request_repaint_after(LINK_POLL);
            }
            return;
        }
        for item in done {
            match item.result {
                Ok(downloaded) => {
                    self.canvas_failed.remove(&downloaded.path);
                    self.canvas_missing.remove(&downloaded.path);
                    // The new bytes must be rendered; the old texture is not
                    // the picture on the board anymore.
                    self.canvas_textures.remove(&downloaded.path);
                    self.canvas_budget.remove(&downloaded.path);
                    self.fit_link_aspect(&item.url, downloaded.size);
                }
                Err(message) => {
                    tracing::warn!(
                        "cannot download the canvas link {}: {message}",
                        redacted(&item.url)
                    );
                }
            }
        }
        ctx.request_repaint_after(LINK_POLL);
    }

    /// The URLs of the open canvas's image items, in item order.
    pub(super) fn canvas_urls(&self) -> Vec<String> {
        self.canvas
            .as_ref()
            .map(|open| {
                open.document
                    .canvas()
                    .items
                    .iter()
                    .filter_map(|item| match &item.kind {
                        ItemKind::Image {
                            source: ImageSource::Url { url },
                        } => Some(url.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Download the failed URL image at `item` again.
    pub(super) fn retry_canvas_link(&mut self, item: usize) {
        let url = self.canvas.as_ref().and_then(|open| {
            match open
                .document
                .canvas()
                .items
                .get(item)
                .map(|item| &item.kind)
            {
                Some(ItemKind::Image {
                    source: ImageSource::Url { url },
                }) => Some(url.clone()),
                _ => None,
            }
        });
        if let Some(url) = url {
            self.canvas_links.retry(&url);
        }
    }
}

/// The text the link dialog opens with: the clipboard's link, else nothing.
fn link_prefill(clipboard: Option<&str>) -> String {
    clipboard.and_then(image_url).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests;
