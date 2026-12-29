//! Gives the shell the picture that follows the pointer.

use std::ptr;

use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, DIB_RGB_COLORS, DeleteObject,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IDataObject};
use windows::Win32::UI::Shell::{CLSID_DragDropHelper, IDragSourceHelper, SHDRAGIMAGE};
use windows::core::{Error, Result};

use crate::DragImage;

/// The longest way from the pointer to the picture, in pixels.
const MAX_OFFSET: f32 = 1024.0;

/// "No color is transparent". The alpha channel counts instead.
const NO_COLOR_KEY: COLORREF = COLORREF(0xFFFF_FFFF);

/// The picture as the shell takes it. The shell wants the pointer inside the
/// picture, so clear pixels fill the space between the two.
#[derive(Debug, PartialEq)]
struct Canvas {
    width: i32,
    height: i32,
    /// The place of the pointer.
    hot: (i32, i32),
    /// Rows from top to bottom, with premultiplied alpha.
    bgra: Vec<u8>,
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "`DragImage` limits the size, and the offset is clamped"
)]
fn canvas(image: &DragImage) -> Canvas {
    // Along one axis: the space before the picture, the place of the pointer,
    // and the full length.
    let place = |offset: i32, edge: u32| {
        let offset = (offset as f32 * image.scale).clamp(-MAX_OFFSET, MAX_OFFSET);
        let offset = offset.round() as i32;
        let (space, hot) = (offset.max(0), (-offset).max(0));
        (space, hot, (space + edge as i32).max(hot + 1))
    };
    let (left, hot_x, width) = place(image.offset.0, image.width);
    let (top, hot_y, height) = place(image.offset.1, image.height);
    let mut bgra = vec![0; width as usize * height as usize * 4];
    let rows = bgra.chunks_exact_mut(width as usize * 4).skip(top as usize);
    for (to, from) in rows.zip(image.rgba.chunks_exact(image.width as usize * 4)) {
        let to = &mut to[left as usize * 4..];
        let pixels = to.as_chunks_mut().0.iter_mut();
        for (to, &[red, green, blue, alpha]) in pixels.zip(from.as_chunks().0) {
            *to = [blue, green, red, alpha];
        }
    }
    Canvas {
        width,
        height,
        hot: (hot_x, hot_y),
        bgra,
    }
}

/// Stores the picture in `data`.
#[expect(unsafe_code, reason = "system calls")]
#[expect(clippy::cast_possible_truncation, reason = "the size of a header")]
pub(super) fn attach(image: &DragImage, data: &IDataObject) -> Result<()> {
    let Canvas {
        width,
        height,
        hot,
        bgra,
    } = canvas(image);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // Below zero means that the top row comes first.
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: OLE runs on this thread. `info` lives until the call returns. A
    // new bitmap has `width * height` pixels of four bytes, which is the length
    // of `bgra`. The shell owns the bitmap after a success, and only then.
    unsafe {
        let helper: IDragSourceHelper =
            CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER)?;
        let mut pixels = ptr::null_mut();
        let bitmap = CreateDIBSection(
            None,
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut pixels,
            None,
            0,
        )?;
        if pixels.is_null() {
            let _ = DeleteObject(bitmap.into());
            return Err(Error::from_thread());
        }
        ptr::copy_nonoverlapping(bgra.as_ptr(), pixels.cast(), bgra.len());
        let image = SHDRAGIMAGE {
            sizeDragImage: SIZE {
                cx: width,
                cy: height,
            },
            ptOffset: POINT { x: hot.0, y: hot.1 },
            hbmpDragImage: bitmap,
            crColorKey: NO_COLOR_KEY,
        };
        helper
            .InitializeFromBitmap(&raw const image, data)
            .inspect_err(|_| {
                let _ = DeleteObject(bitmap.into());
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [200, 10, 20, 255];
    const RED_FOR_WINDOWS: [u8; 4] = [20, 10, 200, 255];

    fn red_dot(scale: f32, offset: (i32, i32)) -> Canvas {
        canvas(&DragImage::new(1, 1, scale, offset, RED.to_vec()).unwrap())
    }

    #[test]
    fn a_picture_away_from_the_pointer_gets_clear_pixels_before_it() {
        let canvas = red_dot(2.0, (1, 0));

        let mut bgra = vec![0; 8];
        bgra.extend(RED_FOR_WINDOWS);
        let expected = Canvas {
            width: 3,
            height: 1,
            hot: (0, 0),
            bgra,
        };
        assert_eq!(canvas, expected);
    }

    #[test]
    fn a_picture_that_starts_before_the_pointer_reaches_to_it() {
        let canvas = red_dot(1.0, (0, -1));

        let mut bgra = RED_FOR_WINDOWS.to_vec();
        bgra.extend([0; 4]);
        let expected = Canvas {
            width: 1,
            height: 2,
            hot: (0, 1),
            bgra,
        };
        assert_eq!(canvas, expected);
    }

    #[test]
    fn a_far_picture_does_not_make_a_huge_canvas() {
        assert_eq!(red_dot(1.0, (i32::MAX, 0)).width, 1025);
    }
}
