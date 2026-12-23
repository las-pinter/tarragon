//! Find a newer release and, in an installed copy, change to it.
//!
//! The addresses are fixed: the answer of the server gives only a version
//! number, and every download address is built from it.

#[cfg(target_os = "linux")]
pub mod apply;
#[cfg(target_os = "linux")]
pub mod command;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

/// The page with every release, for a copy that does not replace itself.
pub const RELEASES_PAGE: &str = "https://github.com/las-pinter/tarragon/releases/latest";
/// The address that names the latest release.
const LATEST_URL: &str = "https://api.github.com/repos/las-pinter/tarragon/releases/latest";
/// The address below which each release keeps its files.
const DOWNLOAD_URL: &str = "https://github.com/las-pinter/tarragon/releases/download";
/// A test hook: a server on this computer to use in place of GitHub.
const URL_VARIABLE: &str = "TARRAGON_UPDATE_URL";
/// The only start [`URL_VARIABLE`] may have, so it cannot lead to a network.
const LOCAL_PREFIX: &str = "http://127.0.0.1:";
/// How long the question for the latest release may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
/// The largest answer to that question.
const MAX_ANSWER_BYTES: u64 = 4 * 1024 * 1024;

/// Why an update failed.
#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// The server could not be asked.
    #[error("cannot reach the download server: {0}")]
    Net(#[from] Box<ureq::Error>),
    /// The answer is not what a release looks like.
    #[error("the download server gave an answer that makes no sense: {0}")]
    Answer(String),
    /// This copy is not an installed one.
    #[error("this copy does not update itself; get the new version from {RELEASES_PAGE}")]
    Portable,
    /// The download is not the published file.
    #[cfg(target_os = "linux")]
    #[error("the download is damaged: its checksum is wrong")]
    Checksum,
    /// The downloaded archive cannot be unpacked.
    #[cfg(target_os = "linux")]
    #[error("cannot unpack the download: {0}")]
    Unpack(String),
    /// The new program does not run here.
    #[cfg(target_os = "linux")]
    #[error("the new version does not start on this system: {0}")]
    Start(String),
    /// There is no version to go back to.
    #[cfg(target_os = "linux")]
    #[error("no previous version is kept")]
    NoPrevious,
    /// A change in the installed copy failed.
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    Install(#[from] crate::install::InstallError),
    /// A file operation failed.
    #[cfg(target_os = "linux")]
    #[error("cannot write the download: {0}")]
    Io(#[from] std::io::Error),
}

impl From<ureq::Error> for UpdateError {
    fn from(error: ureq::Error) -> Self {
        Self::Net(Box::new(error))
    }
}

/// A request to start the installed version after the window closed.
#[derive(Debug, Clone, Default)]
pub struct Restart(Arc<Mutex<Option<Next>>>);

/// The start that follows.
#[derive(Debug, PartialEq, Eq)]
pub struct Next {
    /// The folder to open.
    pub folder: Option<PathBuf>,
}

impl Restart {
    /// Ask for a start that opens `folder`.
    pub fn request(&self, folder: Option<PathBuf>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Next { folder });
    }

    /// The request, once.
    pub fn take(&self) -> Option<Next> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// How the running copy updates.
#[derive(Debug, Clone)]
pub struct Updater {
    /// Where the releases are.
    pub source: Source,
    /// The installed copy that runs, or none for a portable one.
    #[cfg(target_os = "linux")]
    pub places: Option<crate::install::Places>,
    /// The database that is copied before an update.
    #[cfg(target_os = "linux")]
    pub db: PathBuf,
    /// The way to ask for a restart.
    pub restart: Restart,
}

#[cfg(target_os = "linux")]
impl Updater {
    /// Whether this copy can replace itself.
    pub fn installs(&self) -> bool {
        self.places.is_some()
    }

    /// The version the next start runs.
    pub fn active(&self) -> Option<Version> {
        self.places.as_ref()?.active()?.parse().ok()
    }

    /// Whether the user went back from `version`.
    pub fn skips(&self, version: Version) -> bool {
        self.places
            .as_ref()
            .is_some_and(|places| apply::is_skipped(places, version))
    }

    /// Download `version` and make it the active one.
    ///
    /// # Errors
    ///
    /// Returns [`UpdateError`]. The next start then runs the old version.
    pub fn install(
        &self,
        version: Version,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<(), UpdateError> {
        let places = self.places.as_ref().ok_or(UpdateError::Portable)?;
        apply::update(places, &self.source, version, &self.db, progress)
    }
}

/// Only Linux has an installed copy, so the bar offers the download page.
#[cfg(not(target_os = "linux"))]
#[expect(clippy::unused_self, reason = "the calls are the same as on Linux")]
impl Updater {
    /// Whether this copy can replace itself.
    pub fn installs(&self) -> bool {
        false
    }

    /// The version the next start runs.
    pub fn active(&self) -> Option<Version> {
        None
    }

    /// Whether the user went back from `version`.
    pub fn skips(&self, _version: Version) -> bool {
        false
    }

    /// A copy that is not installed never updates itself.
    ///
    /// # Errors
    ///
    /// Always returns [`UpdateError::Portable`].
    pub fn install(
        &self,
        _version: Version,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<(), UpdateError> {
        Err(UpdateError::Portable)
    }
}

/// A release version: three numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// The version of this program.
    pub fn own() -> Option<Self> {
        env!("CARGO_PKG_VERSION").parse().ok()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl FromStr for Version {
    type Err = ();

    /// Read exactly three plain numbers. The text becomes part of paths and
    /// addresses, so nothing else may pass.
    fn from_str(text: &str) -> Result<Self, ()> {
        let mut parts = text.split('.').map(|part| {
            let plain = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            part.parse::<u32>().ok().filter(|_| plain)
        });
        let mut next = || parts.next().flatten().ok_or(());
        let version = Self(next()?, next()?, next()?);
        if parts.next().is_some() {
            return Err(());
        }
        Ok(version)
    }
}

/// Where the releases are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The address that names the latest release.
    latest: String,
    /// The address below which each release keeps its files.
    download: String,
    /// Whether every address must use HTTPS.
    https_only: bool,
}

impl Source {
    /// GitHub, or the server on this computer that a test names.
    pub fn from_env() -> Self {
        std::env::var(URL_VARIABLE)
            .ok()
            .and_then(|url| Self::local(&url))
            .unwrap_or_else(|| Self {
                latest: LATEST_URL.to_owned(),
                download: DOWNLOAD_URL.to_owned(),
                https_only: true,
            })
    }

    /// A server on this computer. Any other address gives `None`.
    pub(crate) fn local(url: &str) -> Option<Self> {
        let port = url.strip_prefix(LOCAL_PREFIX)?.trim_end_matches('/');
        let port: u16 = port.parse().ok()?;
        Some(Self {
            latest: format!("{LOCAL_PREFIX}{port}/releases/latest"),
            download: format!("{LOCAL_PREFIX}{port}/releases/download"),
            https_only: false,
        })
    }

    /// An HTTP client for this source.
    fn agent(&self, timeout: Duration) -> Agent {
        Agent::config_builder()
            .timeout_global(Some(timeout))
            .https_only(self.https_only)
            .user_agent(concat!("tarragon/", env!("CARGO_PKG_VERSION")))
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .build()
            .new_agent()
    }

    /// The version of the latest published release.
    ///
    /// # Errors
    ///
    /// Returns [`UpdateError`] when the server cannot be reached or its answer
    /// names no version.
    pub fn latest(&self) -> Result<Version, UpdateError> {
        let text = self
            .agent(CHECK_TIMEOUT)
            .get(&self.latest)
            .header("Accept", "application/vnd.github+json")
            .call()?
            .body_mut()
            .with_config()
            .limit(MAX_ANSWER_BYTES)
            .read_to_string()?;
        let answer: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| UpdateError::Answer(error.to_string()))?;
        let tag = answer["tag_name"]
            .as_str()
            .ok_or_else(|| UpdateError::Answer("it names no version".to_owned()))?;
        tag.strip_prefix('v')
            .and_then(|version| version.parse().ok())
            .ok_or_else(|| UpdateError::Answer(format!("{tag:?} is not a version")))
    }
}
