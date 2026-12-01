//! Writing an export: the PNG goes through a temp file and a rename, so a
//! failed write leaves the chosen path as it was. The image is opaque, so the
//! file holds RGB and no alpha channel.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;

use super::Failure;

/// The prefix of an export's temp file.
const TEMP_PREFIX: &str = ".tarragon-export-";

/// Write the image as a PNG through a temp file and a rename.
pub(crate) fn save(image: &RgbaImage, destination: &Path) -> Result<(), Failure> {
    let temp = temp_path(destination);
    let (width, height) = image.dimensions();
    let capacity = width as usize * height as usize * 3;
    let mut rgb: Vec<u8> = Vec::with_capacity(capacity);
    for pixel in image.pixels() {
        rgb.extend_from_slice(&pixel.0[..3]);
    }
    if let Err(error) = image::save_buffer_with_format(
        &temp,
        &rgb,
        width,
        height,
        image::ExtendedColorType::Rgb8,
        image::ImageFormat::Png,
    ) {
        let _ = std::fs::remove_file(&temp);
        return Err(Failure {
            destination: destination.to_path_buf(),
            reason: error.to_string(),
        });
    }
    if let Err(error) = std::fs::rename(&temp, destination) {
        let _ = std::fs::remove_file(&temp);
        return Err(Failure {
            destination: destination.to_path_buf(),
            reason: error.to_string(),
        });
    }
    Ok(())
}

/// The temp path a save writes beside `destination`.
fn temp_path(destination: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    parent.join(format!("{TEMP_PREFIX}{}-{seq}", std::process::id()))
}
