//! The window with the drag picture.

use x11rb::connection::{Connection as _, RequestConnection as _};
use x11rb::errors::{ConnectionError, ReplyOrIdError};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::{
    AtomEnum, ClipOrdering, Colormap, ColormapAlloc, ConfigureWindowAux, ConnectionExt as _,
    CreateGCAux, CreateWindowAux, ImageFormat, ImageOrder, PropMode, Screen, VisualClass, Visualid,
    Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::Atoms;
use crate::DragImage;

/// Bytes of pixels in one request. Every server takes requests of this size.
const CHUNK: usize = 128 * 1024;

/// What a window with an alpha channel needs.
pub(super) struct Alpha {
    visual: Visualid,
    colormap: Colormap,
}

impl Alpha {
    /// Returns `None` when the screen has no visual with an alpha channel, or
    /// when the server cannot make the picture invisible to the pointer.
    pub(super) fn new(
        conn: &RustConnection,
        screen: &Screen,
    ) -> Result<Option<Self>, ReplyOrIdError> {
        let shapes = conn.extension_information(shape::X11_EXTENSION_NAME)?;
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|depth| depth.depth == 32)
            .flat_map(|depth| &depth.visuals)
            .find(|visual| visual.class == VisualClass::TRUE_COLOR && visual.red_mask == 0xff_0000);
        let (Some(_), Some(visual)) = (shapes, visual) else {
            return Ok(None);
        };
        let visual = visual.visual_id;
        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual)?;
        Ok(Some(Self { visual, colormap }))
    }
}

/// A picture on the screen. The pointer passes through it.
pub(super) struct Picture {
    window: Window,
    /// The distance in pixels from the pointer to the top left corner.
    offset: (i32, i32),
}

impl Picture {
    pub(super) fn show(
        conn: &RustConnection,
        atoms: &Atoms,
        root: Window,
        alpha: &Alpha,
        image: &DragImage,
        pointer: (i16, i16),
    ) -> Result<Self, ReplyOrIdError> {
        let width = u16::try_from(image.width).unwrap_or(u16::MAX);
        let height = u16::try_from(image.height).unwrap_or(u16::MAX);
        let pixmap = conn.generate_id()?;
        conn.create_pixmap(32, pixmap, root, width, height)?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let pixels = pixels(&image.rgba, conn.setup().image_byte_order);
        let line = usize::from(width) * 4;
        let rows = (CHUNK / line).max(1);
        let mut top = 0;
        for part in pixels.chunks(rows * line) {
            let lines = u16::try_from(part.len() / line).unwrap_or(u16::MAX);
            conn.put_image(
                ImageFormat::Z_PIXMAP,
                pixmap,
                gc,
                width,
                lines,
                0,
                top,
                0,
                32,
                part,
            )?;
            top = top.saturating_add_unsigned(lines);
        }
        conn.free_gc(gc)?;

        let offset = offset_in_pixels(image);
        let window = conn.generate_id()?;
        let place = place(pointer, offset);
        let aux = CreateWindowAux::new()
            .background_pixmap(pixmap)
            .border_pixel(0)
            .colormap(alpha.colormap)
            .override_redirect(1);
        conn.create_window(
            32,
            window,
            root,
            clamp(place.0),
            clamp(place.1),
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            alpha.visual,
            &aux,
        )?;
        conn.free_pixmap(pixmap)?;
        // With no input area the window under the picture is still found.
        conn.shape_rectangles(
            shape::SO::SET,
            shape::SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &[],
        )?;
        // Compositors may read the type only when the window appears.
        conn.change_property32(
            PropMode::REPLACE,
            window,
            atoms._NET_WM_WINDOW_TYPE,
            AtomEnum::ATOM,
            &[atoms._NET_WM_WINDOW_TYPE_DND],
        )?;
        conn.map_window(window)?;
        Ok(Self { window, offset })
    }

    pub(super) fn follow(
        &self,
        conn: &RustConnection,
        pointer: (i16, i16),
    ) -> Result<(), ConnectionError> {
        let (x, y) = place(pointer, self.offset);
        conn.configure_window(self.window, &ConfigureWindowAux::new().x(x).y(y))?;
        Ok(())
    }

    pub(super) fn remove(self, conn: &RustConnection) -> Result<(), ConnectionError> {
        conn.destroy_window(self.window)?;
        Ok(())
    }
}

/// X11 counts in pixels, the offset is in points.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "a small distance on the screen"
)]
fn offset_in_pixels(image: &DragImage) -> (i32, i32) {
    let pixels = |points: i32| (points as f32 * image.scale).round() as i32;
    (pixels(image.offset.0), pixels(image.offset.1))
}

fn place(pointer: (i16, i16), offset: (i32, i32)) -> (i32, i32) {
    (
        i32::from(pointer.0).saturating_add(offset.0),
        i32::from(pointer.1).saturating_add(offset.1),
    )
}

fn clamp(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
}

/// Turns RGBA bytes into 32-bit ARGB numbers in the byte order of the server.
fn pixels(rgba: &[u8], order: ImageOrder) -> Vec<u8> {
    let (pixels, _) = rgba.as_chunks::<4>();
    pixels
        .iter()
        .flat_map(|&[r, g, b, a]| {
            if order == ImageOrder::MSB_FIRST {
                [a, r, g, b]
            } else {
                [b, g, r, a]
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_follow_the_byte_order_of_the_server() {
        let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
        assert_eq!(
            pixels(&rgba, ImageOrder::LSB_FIRST),
            [3, 2, 1, 4, 7, 6, 5, 8]
        );
        assert_eq!(
            pixels(&rgba, ImageOrder::MSB_FIRST),
            [4, 1, 2, 3, 8, 5, 6, 7]
        );
    }

    #[test]
    fn the_offset_grows_with_the_scale() {
        let image = DragImage::new(1, 1, 1.5, (12, -4), vec![0; 4]).unwrap();
        assert_eq!(offset_in_pixels(&image), (18, -6));
    }
}
