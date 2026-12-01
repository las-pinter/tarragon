//! URL image links: the stored file of each link, its download state, and the
//! one worker that fetches it.
//!
//! A link's bytes live in one file under `<data root>/links`, named by a hash
//! of the URL and the image extension the bytes show. The render pipeline
//! serves that file like any local image, so a downloaded link works offline.
//! The folder sits outside the thumbnail cache, so the cache cap and the cache
//! purge never count or remove a saved board's images.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use fetch::{Fetch, fetch_https};
pub use url::{image_url, redacted};

mod fetch;
mod url;

/// The folder under the data root that holds the downloaded links.
const LINKS_FOLDER: &str = "links";
/// The extensions a link may take, in the order a lookup tries them. The
/// render registry gates on the extension, so the file is named after the
/// bytes it holds. Only the plain raster formats and PSD are sniffed; the
/// ZIP containers (`.kra`, `.clip`) share magic bytes with any archive, so a
/// link to one is refused.
const LINK_EXTENSIONS: [&str; 5] = ["png", "jpg", "webp", "tif", "psd"];
/// The downloads one store keeps queued or running.
const MAX_INFLIGHT: usize = 3;

/// The download state of one link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    /// No stored file exists and no download runs.
    Missing,
    /// A download runs.
    Downloading,
    /// The stored file to show, with the image size when its header reads.
    Ready(Downloaded),
    /// The last download failed; the text is the reason.
    Failed(String),
}

/// One finished download.
pub struct LinkDone {
    /// The link the download was for.
    pub url: String,
    /// The cached file and its image size, or the failure reason.
    pub result: Result<Downloaded, String>,
}

/// The stored file of a finished download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Downloaded {
    /// The file under the links folder.
    pub path: PathBuf,
    /// The image's pixel size, or none when the header could not be read.
    pub size: Option<(u32, u32)>,
}

/// The link cache and its worker.
pub struct Links {
    /// The folder the cached files live in.
    dir: PathBuf,
    /// How bytes are fetched. Tests replace the HTTPS client.
    fetch: Arc<Fetch>,
    /// Where jobs go, once the worker started.
    jobs: Option<Sender<String>>,
    /// Where the worker sends finished downloads.
    done: Receiver<LinkDone>,
    /// The sender the worker keeps.
    done_tx: Sender<LinkDone>,
    /// The state of every link seen since the last canvas open.
    states: HashMap<String, LinkState>,
    /// The links a download runs for.
    inflight: HashSet<String>,
}

impl Links {
    /// A link store under `data_root` that downloads with ureq.
    #[must_use]
    pub fn new(data_root: &Path) -> Self {
        Self::with_fetch(data_root, Arc::new(fetch_https))
    }

    /// A link store that fetches through `fetch`.
    #[must_use]
    pub fn with_fetch(data_root: &Path, fetch: Arc<Fetch>) -> Self {
        let (done_tx, done) = mpsc::channel();
        Self {
            dir: data_root.join(LINKS_FOLDER),
            fetch,
            jobs: None,
            done,
            done_tx,
            states: HashMap::new(),
            inflight: HashSet::new(),
        }
    }

    /// The state of `url`, reading the links folder once when it is unknown.
    pub fn state(&mut self, url: &str) -> LinkState {
        if let Some(state) = self.states.get(url) {
            return state.clone();
        }
        let state = self.cached_file(url).map_or(LinkState::Missing, |path| {
            LinkState::Ready(Downloaded {
                size: image_size(&path),
                path,
            })
        });
        self.states.insert(url.to_owned(), state.clone());
        state
    }

    /// Start a download of `url`; false when one already runs, the stored
    /// file is still there, or [`MAX_INFLIGHT`] downloads wait already.
    pub fn download(&mut self, url: &str) -> bool {
        if self.inflight.contains(url) {
            return false;
        }
        // The map can be empty after a restart or a canvas switch, so the
        // disk decides whether a link is still stored.
        if let LinkState::Ready(downloaded) = self.state(url)
            && downloaded.path.is_file()
        {
            return false;
        }
        if self.inflight.len() >= MAX_INFLIGHT {
            return false;
        }
        if !self.start_worker() {
            self.states.insert(
                url.to_owned(),
                LinkState::Failed("cannot start the download worker".to_owned()),
            );
            return false;
        }
        let Some(jobs) = &self.jobs else {
            return false;
        };
        if jobs.send(url.to_owned()).is_err() {
            self.states.insert(
                url.to_owned(),
                LinkState::Failed("the download worker is gone".to_owned()),
            );
            return false;
        }
        self.states.insert(url.to_owned(), LinkState::Downloading);
        self.inflight.insert(url.to_owned());
        true
    }

    /// Delete the cached file of `url` and download it again. A download that
    /// already runs is left alone.
    pub fn retry(&mut self, url: &str) {
        if self.inflight.contains(url) {
            return;
        }
        for path in self.candidates(url) {
            let _ = std::fs::remove_file(path);
        }
        self.states.remove(url);
        self.download(url);
    }

    /// Forget the remembered states, so a canvas open reads the links folder
    /// again. A running download keeps running.
    pub fn forget_states(&mut self) {
        self.states.clear();
    }

    /// Take the downloads finished since the last call.
    pub fn pump(&mut self) -> Vec<LinkDone> {
        let mut finished = Vec::new();
        while let Ok(item) = self.done.try_recv() {
            self.inflight.remove(&item.url);
            let state = match &item.result {
                Ok(downloaded) => LinkState::Ready(downloaded.clone()),
                Err(message) => LinkState::Failed(message.clone()),
            };
            self.states.insert(item.url.clone(), state);
            finished.push(item);
        }
        finished
    }

    /// Whether a download runs.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        !self.inflight.is_empty()
    }

    /// Start the worker on the first download.
    fn start_worker(&mut self) -> bool {
        if self.jobs.is_some() {
            return true;
        }
        let (jobs, incoming) = mpsc::channel::<String>();
        let done = self.done_tx.clone();
        let dir = self.dir.clone();
        let fetch = Arc::clone(&self.fetch);
        let worker = std::thread::Builder::new()
            .name("tarragon-link".to_owned())
            .spawn(move || serve(incoming, &done, &dir, fetch.as_ref()));
        match worker {
            Ok(_) => {
                self.jobs = Some(jobs);
                true
            }
            Err(error) => {
                tracing::warn!("cannot start the link worker: {error}");
                false
            }
        }
    }

    /// The stored file of `url`, when one of the known extensions exists. The
    /// temp file of a killed download is not a stored image.
    fn cached_file(&self, url: &str) -> Option<PathBuf> {
        let stem = format!("{:016x}", hash(url));
        LINK_EXTENSIONS
            .iter()
            .map(|extension| self.dir.join(format!("{stem}.{extension}")))
            .find(|path| path.is_file())
    }

    /// Every path the link may occupy: one per extension, and the temp file a
    /// retry removes.
    fn candidates(&self, url: &str) -> Vec<PathBuf> {
        let stem = format!("{:016x}", hash(url));
        let mut paths: Vec<PathBuf> = LINK_EXTENSIONS
            .iter()
            .map(|extension| self.dir.join(format!("{stem}.{extension}")))
            .collect();
        paths.push(self.dir.join(format!("{stem}.tmp")));
        paths
    }
}

/// Download links one at a time until the jobs channel closes.
fn serve(incoming: Receiver<String>, done: &Sender<LinkDone>, dir: &Path, fetch: &Fetch) {
    for url in incoming {
        let result = download_one(&url, dir, fetch);
        if done.send(LinkDone { url, result }).is_err() {
            break;
        }
    }
}

/// Fetch one link and store its bytes in the links folder.
fn download_one(url: &str, dir: &Path, fetch: &Fetch) -> Result<Downloaded, String> {
    let bytes = fetch(url)?;
    let extension = sniff(&bytes).ok_or_else(|| "the link is not a supported image".to_owned())?;
    let path = dir.join(format!("{:016x}.{extension}", hash(url)));
    write_atomically(&path, &bytes)?;
    let size = image_size(&path);
    Ok(Downloaded { path, size })
}

/// The image's pixel size. The image crate reads every format but PSD, whose
/// header carries the height and width at fixed offsets.
fn image_size(path: &Path) -> Option<(u32, u32)> {
    image::image_dimensions(path)
        .ok()
        .or_else(|| psd_size(path))
}

/// The height and width in a PSD header, or none when `path` is not one.
fn psd_size(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;

    let mut header = [0_u8; 26];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut header)
        .ok()?;
    if &header[..4] != b"8BPS" {
        return None;
    }
    let height = u32::from_be_bytes(header[14..18].try_into().ok()?);
    let width = u32::from_be_bytes(header[18..22].try_into().ok()?);
    (width > 0 && height > 0).then_some((width, height))
}

/// Write `bytes` to `path` through a temp file, so a half-written image never
/// replaces a good one.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("cannot make the links folder: {error}"))?;
    }
    let temp = path.with_extension("tmp");
    if let Err(error) = std::fs::write(&temp, bytes) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("cannot write the downloaded image: {error}"));
    }
    if let Err(error) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("cannot store the downloaded image: {error}"));
    }
    Ok(())
}

/// The extension of the image `bytes` hold, or none for anything else.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some("jpg");
    }
    if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Some("tif");
    }
    if bytes.starts_with(b"8BPS") {
        return Some("psd");
    }
    None
}

/// A stable hash of `url`, so a link keeps its file across runs.
fn hash(url: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in url.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests;
