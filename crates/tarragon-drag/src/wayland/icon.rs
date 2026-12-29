//! The surface that shows the drag picture.

use std::fs::File;
use std::io::{self, Write as _};
use std::os::fd::AsFd as _;

use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::QueueHandle;
use wayland_client::globals::{BindError, GlobalList};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use super::state::State;
use crate::DragImage;

/// Makes icons. It holds the globals that a picture needs.
pub(super) struct IconMaker {
    compositor: WlCompositor,
    shm: WlShm,
    /// Shows a picture at a size that differs from its pixel size.
    viewporter: Option<WpViewporter>,
}

impl IconMaker {
    pub(super) fn new(globals: &GlobalList, queue: &QueueHandle<State>) -> Result<Self, BindError> {
        Ok(Self {
            // From surface version 5 on, `attach` no longer takes an offset.
            compositor: globals.bind(queue, 4..=4, ())?,
            shm: globals.bind(queue, 1..=1, ())?,
            viewporter: globals.bind(queue, 1..=1, ()).ok(),
        })
    }

    /// Copies the picture into shared memory and makes a surface for it. The
    /// surface stays empty until [`Icon::show`].
    pub(super) fn make(&self, queue: &QueueHandle<State>, image: &DragImage) -> io::Result<Icon> {
        let pixels = argb(&image.rgba);
        let mut file = File::from(memfd_create("tarragon-drag", MemfdFlags::CLOEXEC)?);
        file.write_all(&pixels)?;

        let (width, height) = (int(image.width), int(image.height));
        let pool = self
            .shm
            .create_pool(file.as_fd(), width * height * 4, queue, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, Format::Argb8888, queue, ());
        // The buffer keeps the memory of the pool alive.
        pool.destroy();

        let surface = self.compositor.create_surface(queue, ());
        let viewport = self.viewporter.as_ref().map(|viewporter| {
            let viewport = viewporter.get_viewport(&surface, queue, ());
            viewport.set_destination(
                points(image.width, image.scale),
                points(image.height, image.scale),
            );
            viewport
        });
        Ok(Icon {
            surface,
            buffer,
            viewport,
            offset: image.offset,
        })
    }

    pub(super) fn release(self) {
        if let Some(viewporter) = self.viewporter {
            viewporter.destroy();
        }
    }
}

/// The picture of one drag.
pub(super) struct Icon {
    surface: WlSurface,
    buffer: WlBuffer,
    viewport: Option<WpViewport>,
    offset: (i32, i32),
}

impl Icon {
    pub(super) fn surface(&self) -> &WlSurface {
        &self.surface
    }

    /// Fills the surface. Call it after the surface became the drag icon.
    pub(super) fn show(&self) {
        self.surface
            .attach(Some(&self.buffer), self.offset.0, self.offset.1);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
    }

    pub(super) fn destroy(self) {
        if let Some(viewport) = self.viewport {
            viewport.destroy();
        }
        self.surface.destroy();
        self.buffer.destroy();
    }
}

/// `DragImage` limits both sides, so the conversion never saturates.
fn int(edge: u32) -> i32 {
    i32::try_from(edge).unwrap_or(i32::MAX)
}

/// The length in points of `pixels`. It is at least one, because a viewport
/// refuses zero.
#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "an edge is at most 2048 pixels, and a float cast saturates"
)]
fn points(pixels: u32, scale: f32) -> i32 {
    ((pixels as f32 / scale).round() as i32).max(1)
}

/// Turns RGBA bytes into the `Argb8888` format: one little-endian word per
/// pixel, so the bytes are blue, green, red, alpha.
fn argb(rgba: &[u8]) -> Vec<u8> {
    let mut pixels = rgba.to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_swap_red_and_blue() {
        assert_eq!(argb(&[1, 2, 3, 4, 5, 6, 7, 8]), [3, 2, 1, 4, 7, 6, 5, 8]);
    }

    #[test]
    fn the_size_in_points_follows_the_scale() {
        assert_eq!(points(96, 1.0), 96);
        assert_eq!(points(96, 1.5), 64);
        assert_eq!(points(1, 4.0), 1);
    }
}
