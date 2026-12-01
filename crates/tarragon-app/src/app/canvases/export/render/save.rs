//! Writing an export: the PNG goes through a temp file and a rename, so a
//! failed write leaves the chosen path as it was.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::RgbaImage;

/// The prefix of an export's temp file.
const TEMP_PREFIX: &str = ".tarragon-export-";

/// Write the image as a PNG through a temp file and a rename.
pub(crate) fn save(image: &RgbaImage, destination: &Path) -> Result<(), String> {
    let temp = temp_path(destination);
    let (width, height) = image.dimensions();
    if let Err(error) = image::save_buffer_with_format(
        &temp,
        image.as_raw(),
        width,
        height,
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    ) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.to_string());
    }
    if let Err(error) = std::fs::rename(&temp, destination) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.to_string());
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
