//! Tests for the link cache and its download worker.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use image::{ImageFormat, RgbaImage};

use super::{Downloaded, LinkState, Links, hash, image_url, redacted, sniff};

static FOLDERS: AtomicU64 = AtomicU64::new(0);

/// A fresh folder per test, removed when the test ends.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new() -> Self {
        let number = FOLDERS.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("trg-links-{}-{number}", std::process::id()));
        std::fs::create_dir_all(&path).expect("the test folder is made");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The bytes of a 2 by 1 PNG.
fn png() -> Vec<u8> {
    let image = RgbaImage::from_pixel(2, 1, image::Rgba([200, 40, 40, 255]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("the test PNG encodes");
    bytes
}

/// Wait for the worker to finish one download.
fn wait(links: &mut Links) -> Vec<super::LinkDone> {
    for _ in 0..4000 {
        let done = links.pump();
        if !done.is_empty() {
            return done;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the download did not finish");
}

#[test]
fn a_link_is_an_http_url_and_nothing_else() {
    assert_eq!(
        image_url("https://example.com/a.png"),
        Some("https://example.com/a.png")
    );
    assert_eq!(
        image_url("  HTTP://example.com/a.png \n"),
        Some("HTTP://example.com/a.png")
    );
    assert_eq!(image_url("http://example.com"), Some("http://example.com"));
    assert_eq!(image_url("ftp://example.com/a.png"), None);
    assert_eq!(image_url("https://"), None);
    assert_eq!(image_url("https://?token=secret"), None);
    assert_eq!(image_url("https:///a.png"), None);
    assert_eq!(image_url("https://#frag"), None);
    assert_eq!(image_url("https://example.com/a b.png"), None);
    assert_eq!(image_url("https://example.com/\na.png"), None);
    assert_eq!(image_url("example.com/a.png"), None);
    assert_eq!(image_url(""), None);
    assert_eq!(image_url(&format!("https://e/{}", "a".repeat(9000))), None);
}

#[test]
fn a_url_keeps_the_same_hash_across_calls() {
    assert_eq!(
        hash("https://example.com/a.png"),
        hash("https://example.com/a.png")
    );
    assert_ne!(
        hash("https://example.com/a.png"),
        hash("https://example.com/b.png")
    );
}

#[test]
fn the_extension_follows_the_bytes_not_the_link() {
    assert_eq!(sniff(&png()), Some("png"));
    assert_eq!(sniff(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpg"));
    assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
    assert_eq!(sniff(b"II*\0rest"), Some("tif"));
    assert_eq!(sniff(b"MM\0*rest"), Some("tif"));
    assert_eq!(sniff(b"8BPS\0\x01"), Some("psd"));
    assert_eq!(sniff(b"<html></html>"), None);
    assert_eq!(sniff(b""), None);
}

#[test]
fn a_download_stores_one_file_and_reports_its_size() {
    let folder = TempFolder::new();
    let bytes = png();
    let fetch = Arc::new(move |_: &str| Ok(bytes.clone()));
    let mut links = Links::with_fetch(folder.path(), fetch);
    let url = "https://example.com/a.png";

    assert!(links.download(url));
    assert_eq!(links.state(url), LinkState::Downloading);
    let done = wait(&mut links);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].url, url);
    let downloaded = done[0].result.as_ref().expect("the download succeeded");
    assert_eq!(downloaded.size, Some((2, 1)));
    assert!(downloaded.path.is_file());
    assert_eq!(
        downloaded.path.parent(),
        Some(folder.path().join("links").as_path())
    );
    assert_eq!(links.state(url), LinkState::Ready(downloaded.clone()));

    // A cached link is not fetched again.
    assert!(!links.download(url));
}

#[test]
fn a_failed_download_leaves_no_file_and_can_be_retried() {
    let folder = TempFolder::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let fetch = Arc::new(move |_: &str| {
        if counter.fetch_add(1, Ordering::Relaxed) == 0 {
            Err("the server refused".to_owned())
        } else {
            Ok(png())
        }
    });
    let mut links = Links::with_fetch(folder.path(), fetch);
    let url = "https://example.com/a.png";

    assert!(links.download(url));
    let done = wait(&mut links);
    assert_eq!(done[0].result.as_ref().unwrap_err(), "the server refused");
    assert_eq!(
        links.state(url),
        LinkState::Failed("the server refused".to_owned())
    );
    let links_folder = folder.path().join("links");
    assert!(
        !links_folder.exists() || std::fs::read_dir(&links_folder).unwrap().next().is_none(),
        "a failed download leaves no file"
    );

    links.retry(url);
    let done = wait(&mut links);
    let downloaded: &Downloaded = done[0].result.as_ref().expect("the retry succeeded");
    assert!(downloaded.path.is_file());
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

#[test]
fn a_stored_link_resolves_without_the_network() {
    let folder = TempFolder::new();
    let bytes = png();
    let fetch = Arc::new(move |_: &str| Ok(bytes.clone()));
    let mut first = Links::with_fetch(folder.path(), fetch);
    let url = "https://example.com/a.png";
    first.download(url);
    let path = wait(&mut first)[0]
        .result
        .as_ref()
        .expect("the download succeeded")
        .path
        .clone();

    // A restart: another cache over the same folder finds the file.
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let fetch = Arc::new(move |_: &str| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    });
    let mut second = Links::with_fetch(folder.path(), fetch);
    assert_eq!(
        second.state(url),
        LinkState::Ready(Downloaded {
            path,
            size: Some((2, 1)),
        })
    );
    assert!(!second.download(url));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

#[test]
fn a_retry_replaces_a_corrupt_cached_file() {
    let folder = TempFolder::new();
    let links_folder = folder.path().join("links");
    std::fs::create_dir_all(&links_folder).unwrap();
    let url = "https://example.com/a.png";
    let corrupt = links_folder.join(format!("{:016x}.png", hash(url)));
    std::fs::write(&corrupt, b"not an image").unwrap();

    let bytes = png();
    let fetch = Arc::new(move |_: &str| Ok(bytes.clone()));
    let mut links = Links::with_fetch(folder.path(), fetch);
    assert_eq!(
        links.state(url),
        LinkState::Ready(Downloaded {
            path: corrupt.clone(),
            size: None,
        })
    );

    links.retry(url);
    let done = wait(&mut links);
    let path = &done[0].result.as_ref().expect("the retry succeeded").path;
    assert_eq!(path, &corrupt);
    assert_eq!(std::fs::read(path).unwrap(), png());
}

#[test]
fn a_stored_file_is_not_downloaded_after_a_restart() {
    let folder = TempFolder::new();
    let url = "https://example.com/a.png";
    let links_folder = folder.path().join("links");
    std::fs::create_dir_all(&links_folder).unwrap();
    std::fs::write(links_folder.join(format!("{:016x}.png", hash(url))), png()).unwrap();

    // A fresh store starts with an empty state map; the disk must still
    // decide that the link is stored.
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let fetch = Arc::new(move |_: &str| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    });
    let mut links = Links::with_fetch(folder.path(), fetch);
    assert!(!links.download(url));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(matches!(links.state(url), LinkState::Ready(_)));
}

#[test]
fn a_leftover_temp_file_is_not_a_stored_link() {
    let folder = TempFolder::new();
    let url = "https://example.com/a.png";
    let links_folder = folder.path().join("links");
    std::fs::create_dir_all(&links_folder).unwrap();
    std::fs::write(links_folder.join(format!("{:016x}.tmp", hash(url))), png()).unwrap();

    let fetch = Arc::new(|_: &str| Err("no fetch expected".to_owned()));
    let mut links = Links::with_fetch(folder.path(), fetch);
    assert_eq!(links.state(url), LinkState::Missing);
}

#[test]
fn a_log_line_names_the_host_but_not_the_path_or_credentials() {
    assert_eq!(
        redacted("https://user:secret@example.com/a.png?token=abc"),
        "https://example.com"
    );
    assert_eq!(
        redacted("http://example.com:8765/a.png"),
        "http://example.com:8765"
    );
    assert_eq!(redacted("https://example.com"), "https://example.com");
}

#[test]
fn a_fourth_download_waits_while_three_run() {
    let folder = TempFolder::new();
    let fetch = Arc::new(|_: &str| {
        std::thread::sleep(Duration::from_millis(30));
        Ok(png())
    });
    let mut links = Links::with_fetch(folder.path(), fetch);
    for index in 0..3 {
        assert!(links.download(&format!("https://example.com/{index}.png")));
    }
    assert!(!links.download("https://example.com/extra.png"));

    // Drain the worker so the test folder is quiet when it leaves.
    while links.is_busy() {
        links.pump();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_https_client_reports_a_refused_connection_without_the_link() {
    let error = super::fetch::fetch_https("https://127.0.0.1:9/secret.png?token=abc")
        .expect_err("a closed port refuses the connection");
    assert!(!error.contains("token"), "{error}");
}
