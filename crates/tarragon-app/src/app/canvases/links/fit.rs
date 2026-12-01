//! Fitting a URL item to its image once the size is known.

use std::path::Path;

use tarragon_canvas::{ImageSource, ItemKind};

use super::{App, PLACEHOLDER_SIZE};
use crate::links::LinkState;

impl App {
    /// Fit every untouched URL item whose stored file is `path`, using a size
    /// the pipeline reported for a fresh render.
    pub(in crate::app::canvases) fn fit_links_for_path(
        &mut self,
        path: &Path,
        size: Option<(u32, u32)>,
    ) {
        let Some(size) = size else {
            return;
        };
        let mut matching = Vec::new();
        for url in self.canvas_urls() {
            if let LinkState::Ready(downloaded) = self.canvas_links.state(&url)
                && downloaded.path == path
            {
                matching.push(url);
            }
        }
        for url in matching {
            self.fit_link_aspect(&url, Some(size));
        }
    }

    /// Fit every untouched URL item whose stored file is there.
    ///
    /// A download that lands while its item is away, and an undo or redo
    /// that restores a placeholder, leave an item at the placeholder size
    /// with no download left to fix it.
    pub(in crate::app::canvases) fn refit_ready_links(&mut self) {
        let mut ready = Vec::new();
        for url in self.canvas_urls() {
            if let LinkState::Ready(downloaded) = self.canvas_links.state(&url) {
                ready.push((url, downloaded.size));
            }
        }
        for (url, size) in ready {
            self.fit_link_aspect(&url, size);
        }
    }

    /// Give each untouched placeholder of `url` the image's aspect, keeping
    /// its centre. A user who resized the item keeps their size.
    pub(in crate::app::canvases) fn fit_link_aspect(
        &mut self,
        url: &str,
        size: Option<(u32, u32)>,
    ) {
        let Some((width, height)) = size else {
            return;
        };
        if width == 0 || height == 0 {
            return;
        }
        let aspect = super::super::strip::drop::aspect_of_size(width, height);
        let target = if aspect >= PLACEHOLDER_SIZE[0] / PLACEHOLDER_SIZE[1] {
            [PLACEHOLDER_SIZE[0], PLACEHOLDER_SIZE[0] / aspect]
        } else {
            [PLACEHOLDER_SIZE[1] * aspect, PLACEHOLDER_SIZE[1]]
        };
        // A 4:3 image fits the placeholder exactly; nothing changes and the
        // save mark stays as it was.
        if (target[0] - PLACEHOLDER_SIZE[0]).abs() < 0.5
            && (target[1] - PLACEHOLDER_SIZE[1]).abs() < 0.5
        {
            return;
        }
        let Some(open) = &mut self.canvas else {
            return;
        };
        let untouched: Vec<usize> = open
            .document
            .canvas()
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| match &item.kind {
                ItemKind::Image {
                    source: ImageSource::Url { url: item_url },
                } => {
                    item_url == url
                        && (item.transform.size[0] - PLACEHOLDER_SIZE[0]).abs() < 0.5
                        && (item.transform.size[1] - PLACEHOLDER_SIZE[1]).abs() < 0.5
                }
                _ => false,
            })
            .map(|(index, _)| index)
            .collect();
        if untouched.is_empty() {
            return;
        }
        open.document.change_without_history(|canvas| {
            for index in untouched {
                if let Some(item) = canvas.items.get_mut(index) {
                    let size = item.transform.size;
                    let centre = [
                        item.transform.pos[0] + size[0] / 2.0,
                        item.transform.pos[1] + size[1] / 2.0,
                    ];
                    item.transform.size = target;
                    item.transform.pos = [centre[0] - target[0] / 2.0, centre[1] - target[1] / 2.0];
                }
            }
        });
        self.mark_canvas_edit();
    }
}
