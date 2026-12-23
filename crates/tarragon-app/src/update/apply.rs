//! Change the installed copy to another version.
//!
//! The link to the active program changes last. Every failure before that
//! leaves the old version active.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ring::digest::{Context, SHA256};

use super::{Source, UpdateError, Version};
use crate::install::backup::{Scratch, back_up};
use crate::install::{PROGRAM, PROGRAM_FILES, Places};
use crate::process::{kill_and_reap, read_capped, remaining, wait_until};

/// How long the download of the archive may take.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_mins(30);
/// How long the download of the checksum may take.
const CHECKSUM_TIMEOUT: Duration = Duration::from_secs(20);
/// The largest checksum file.
const MAX_CHECKSUM_BYTES: u64 = 4 * 1024;
/// The largest archive, and the largest file in it.
const MAX_BYTES: u64 = 512 * 1024 * 1024;
/// How long the new program may take to print its version.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// The wait before a new try when the new program is still open elsewhere.
const BUSY_WAIT: Duration = Duration::from_millis(50);
/// The most output that is read from the new program.
const MAX_OUTPUT_BYTES: usize = 4 * 1024;
/// The bytes one read of the download takes.
const CHUNK: usize = 64 * 1024;

/// Told how many bytes are here, and how many there will be when known.
pub type Progress<'a> = &'a mut dyn FnMut(u64, Option<u64>);

/// Download `version`, check it, and make it the active version. The database
/// at `db` is copied first. Nothing changes when `version` or a later one is
/// active already, because another update was faster.
///
/// # Errors
///
/// Returns [`UpdateError`]. The version from before is then still active.
pub fn update(
    places: &Places,
    source: &Source,
    version: Version,
    db: &Path,
    progress: Progress<'_>,
) -> Result<(), UpdateError> {
    places.check_installed()?;
    let lock = places.lock()?;
    places.check_link()?;
    let active: Option<Version> = places.active().and_then(|text| text.parse().ok());
    if active.is_some_and(|active| active >= version) {
        return Ok(());
    }
    let version_text = version.to_string();
    let name = format!("tarragon-{version_text}-linux-x86_64-portable");
    let url = format!("{}/v{version_text}/{name}.zip", source.download);

    let expected = checksum(source, &format!("{url}.sha256"), &format!("{name}.zip"))?;
    let archive = Scratch(places.scratch("download"));
    let found = download(source, &url, &archive.0, progress)?;
    if found != expected {
        return Err(UpdateError::Checksum);
    }

    let fresh = Scratch(places.scratch("new"));
    unpack(&archive.0, &name, &fresh.0)?;
    check_start(&fresh.0.join(PROGRAM), &version_text)?;
    back_up(db)?;
    places.put_version(&fresh.0, &version_text)?;
    places.switch_to(&version_text)?;
    places.set_skipped(None);
    places.prune_versions();
    // The new program takes the lock itself.
    drop(lock);
    finish(places, &version_text);
    Ok(())
}

/// Let the new program install itself once more from its own folder. It
/// writes the menu entry and the icon in its own form, which this older
/// program does not know. The update is done without it, so a failure is only
/// logged.
fn finish(places: &Places, version: &str) {
    let done = Command::new(places.program(version))
        .arg("install")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .and_then(|mut child| {
            let status = wait_until(&mut child, Instant::now() + START_TIMEOUT);
            if !matches!(status, Ok(Some(_))) {
                kill_and_reap(&mut child);
            }
            status
        });
    match done {
        Ok(Some(status)) if status.success() => {}
        other => tracing::warn!("the menu entry may be from the version before: {other:?}"),
    }
}

/// Make the previous version the active one, and skip the version that was
/// left when the app looks for updates. Gives the version that is now active.
///
/// The database stays as it is.
///
/// # Errors
///
/// Returns [`UpdateError::NoPrevious`] when no previous version is kept.
pub fn roll_back(places: &Places) -> Result<String, UpdateError> {
    places.check_installed()?;
    let _lock = places.lock()?;
    let previous = places.previous().ok_or(UpdateError::NoPrevious)?;
    let left = places.active();
    places.switch_to(&previous)?;
    places.set_skipped(left.as_deref());
    Ok(previous)
}

/// The published SHA-256 of `name`, from a line in the `sha256sum` form.
fn checksum(source: &Source, url: &str, name: &str) -> Result<Vec<u8>, UpdateError> {
    let text = source
        .agent(CHECKSUM_TIMEOUT)
        .get(url)
        .call()?
        .body_mut()
        .with_config()
        .limit(MAX_CHECKSUM_BYTES)
        .read_to_string()?;
    parse_checksum(&text, name)
        .ok_or_else(|| UpdateError::Answer("the checksum file is not valid".to_owned()))
}

/// Read one `sha256sum` line for `name`.
pub(super) fn parse_checksum(text: &str, name: &str) -> Option<Vec<u8>> {
    let mut words = text.split_whitespace();
    let hex = words.next().filter(|hex| hex.len() == 64)?;
    // The binary mode of the tool puts a star before the name.
    let named = words.next()?.trim_start_matches('*');
    if named != name || words.next().is_some() || !hex.is_ascii() {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok())
        .collect()
}

/// Download `url` to `target` and give the SHA-256 of what was written.
fn download(
    source: &Source,
    url: &str,
    target: &Path,
    progress: Progress<'_>,
) -> Result<Vec<u8>, UpdateError> {
    let mut response = source.agent(DOWNLOAD_TIMEOUT).get(url).call()?;
    let total = response.body().content_length();
    let mut body = response.body_mut().with_config().limit(MAX_BYTES).reader();
    let mut file = File::create(target)?;
    let mut hash = Context::new(&SHA256);
    let mut chunk = vec![0; CHUNK];
    let mut done = 0;
    progress(done, total);
    loop {
        let count = body.read(&mut chunk).map_err(net_error)?;
        if count == 0 {
            break;
        }
        hash.update(&chunk[..count]);
        file.write_all(&chunk[..count])?;
        done += count as u64;
        progress(done, total);
    }
    file.flush()?;
    Ok(hash.finish().as_ref().to_vec())
}

/// The body reader wraps the network error in an I/O error.
fn net_error(error: io::Error) -> UpdateError {
    UpdateError::from(ureq::Error::from(error))
}

/// Unpack the program files of the archive into the new folder `target`.
///
/// Only the known file names in the folder `top` are taken, so no entry can
/// name another place, and the empty data folder stays out.
fn unpack(archive: &Path, top: &str, target: &Path) -> Result<(), UpdateError> {
    let broken = |error: zip::result::ZipError| UpdateError::Unpack(error.to_string());
    let mut archive = zip::ZipArchive::new(File::open(archive)?).map_err(broken)?;
    if target.exists() {
        fs::remove_dir_all(target)?;
    }
    fs::create_dir(target)?;
    for name in PROGRAM_FILES {
        let entry = match archive.by_name(&format!("{top}/{name}")) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) if name != PROGRAM => continue,
            Err(error) => return Err(broken(error)),
        };
        let path = target.join(name);
        let mut file = File::create(&path)?;
        let size = io::copy(&mut entry.take(MAX_BYTES), &mut file)
            .map_err(|error| UpdateError::Unpack(error.to_string()))?;
        if size == MAX_BYTES {
            return Err(UpdateError::Unpack(format!("{name} is too large")));
        }
        let mode = if name == PROGRAM { 0o755 } else { 0o644 };
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        file.sync_all()?;
    }
    Ok(())
}

/// Run the new program once: it must print its version.
fn check_start(program: &Path, version: &str) -> Result<(), UpdateError> {
    let failed = |error: io::Error| UpdateError::Start(error.to_string());
    let deadline = Instant::now() + START_TIMEOUT;
    let mut child = loop {
        let started = Command::new(program)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        match started {
            // Another process that starts now can still hold the new file open.
            Err(error)
                if error.kind() == io::ErrorKind::ExecutableFileBusy
                    && Instant::now() < deadline =>
            {
                std::thread::sleep(BUSY_WAIT);
            }
            other => break other.map_err(failed)?,
        }
    };
    let output = child
        .stdout
        .take()
        .ok_or_else(|| UpdateError::Start("it has no output".to_owned()))
        .and_then(|pipe| read_capped("update-check", pipe, MAX_OUTPUT_BYTES).map_err(failed));
    let status = wait_until(&mut child, deadline);
    if !matches!(status, Ok(Some(_))) {
        kill_and_reap(&mut child);
        return Err(UpdateError::Start("it did not end in time".to_owned()));
    }
    let bytes = output?
        .recv_timeout(remaining(deadline))
        .map_err(|error| UpdateError::Start(error.to_string()))?
        .map_err(failed)?;
    let said = String::from_utf8_lossy(&bytes);
    let good = matches!(status, Ok(Some(status)) if status.success());
    if !good || said.trim() != format!("tarragon {version}") {
        return Err(UpdateError::Start(format!("it said {:?}", said.trim())));
    }
    Ok(())
}

/// Whether the installed copy may tell the user about `version`: a version
/// left by a rollback stays silent.
pub fn is_skipped(places: &Places, version: Version) -> bool {
    places
        .skipped()
        .is_some_and(|left| left == version.to_string())
}

/// The places of the installed copy that runs as this process, or `None` for
/// a portable copy.
pub fn installed_here() -> Option<Places> {
    let program = std::env::current_exe().and_then(fs::canonicalize).ok()?;
    Places::from_env()
        .ok()
        .filter(|places| places.runs(&program))
}
