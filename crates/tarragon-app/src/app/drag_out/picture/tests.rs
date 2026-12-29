use super::*;
use crate::app::tests::{TempDir, new_dir};
use std::path::PathBuf;

const RED: Rgba<u8> = Rgba([255, 0, 0, 255]);

/// A context after one frame, so that it has fonts.
fn context() -> Context {
    let ctx = Context::default();
    tarragon_ui::install(&ctx);
    ctx.run_ui(eframe::egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    ctx
}

fn saved(dir: &TempDir, image: &RgbaImage) -> PathBuf {
    let path = dir.0.join("tier.png");
    image.save(&path).expect("write the thumbnail");
    path
}

#[test]
fn a_thumbnail_shrinks_to_the_edge_and_keeps_its_shape() {
    let dir = new_dir();
    let tier = saved(&dir, &RgbaImage::from_pixel(320, 160, RED));

    let image = thumbnail(Some(&tier), 96);

    assert_eq!(image.dimensions(), (96, 48));
    assert_eq!(*image.get_pixel(48, 24), RED);
}

#[test]
fn a_half_clear_thumbnail_gets_premultiplied_alpha() {
    let dir = new_dir();
    let half = Rgba([255, 255, 255, 128]);
    let tier = saved(&dir, &RgbaImage::from_pixel(8, 8, half));

    let image = thumbnail(Some(&tier), 96);

    assert_eq!(*image.get_pixel(4, 4), Rgba([128, 128, 128, 128]));
}

#[test]
fn a_missing_or_broken_thumbnail_gives_a_plain_square() {
    let dir = new_dir();
    let broken = dir.0.join("broken.png");
    std::fs::write(&broken, b"no picture").expect("write the broken file");
    let plain = Rgba(tokens::BG_TERTIARY.to_array());

    for tier in [None, Some(broken.as_path())] {
        let image = thumbnail(tier, 96);
        assert_eq!(image.dimensions(), (96, 96));
        assert!(image.pixels().all(|pixel| *pixel == plain));
    }
}

#[test]
fn the_count_covers_only_the_top_right_corner() {
    let image = RgbaImage::from_pixel(96, 96, RED);

    let image = with_count(image, &context(), 12, 1.0);

    assert_eq!(image.dimensions(), (96, 96));
    let badge = Rgba(tokens::CORAL_STRONG.to_array());
    assert!(image.pixels().any(|pixel| *pixel == badge), "no badge");
    // The dark ink shows that the number is there.
    let dark = |pixel: &&Rgba<u8>| pixel.0[0] < 160 && pixel.0[3] == 255;
    assert!(image.pixels().filter(dark).count() > 5, "no number");
    let outside = |x: u32, y: u32| x < 48 || y > 32;
    for (x, y, pixel) in image.enumerate_pixels() {
        assert!(!outside(x, y) || *pixel == RED, "painted at {x}, {y}");
    }
}

#[test]
fn a_thin_picture_grows_to_hold_the_count() {
    let image = RgbaImage::from_pixel(96, 2, RED);

    let image = with_count(image, &context(), 3, 1.0);

    assert_eq!(image.width(), 96);
    assert!(image.height() > 10, "{}", image.height());
    assert_eq!(*image.get_pixel(0, 0), RED);
    assert_eq!(*image.get_pixel(0, 5), Rgba([0; 4]));
}
