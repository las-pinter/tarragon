//! `tarragon update` and `tarragon update --rollback` in a terminal.

use std::io::{IsTerminal, Write};
use std::path::Path;

use super::apply::{roll_back, update};
use super::{Source, UpdateError, Version};
use crate::data_dir;
use crate::install::Places;
use crate::install::backup::backup_path;

/// Run `tarragon update`. Gives the text for the user.
///
/// # Errors
///
/// Returns the text for stderr when the update fails.
pub fn run_update() -> Result<String, String> {
    let run = || {
        let places = Places::from_env()?;
        update_to_latest(&places, &Source::from_env(), &database(&places))
    };
    run().map_err(|error| format!("tarragon: cannot update: {error}\n"))
}

/// Update the installed copy when the server has a later version. Gives the
/// text for the user.
pub(super) fn update_to_latest(
    places: &Places,
    source: &Source,
    db: &Path,
) -> Result<String, UpdateError> {
    if places.check_installed().is_err() {
        return Err(UpdateError::Portable);
    }
    let latest = source.latest()?;
    // The running program may be a portable copy, so the link counts.
    let active = places.active();
    let current: Option<Version> = active.as_deref().and_then(|text| text.parse().ok());
    if current.is_some_and(|current| current >= latest) {
        return Ok(format!(
            "Tarragon {} is the latest version.\n",
            active.unwrap_or_default()
        ));
    }
    let mut meter = Meter::default();
    let done = update(places, source, latest, db, &mut |done, total| {
        meter.show(done, total);
    });
    meter.end();
    done?;
    Ok(format!(
        "Tarragon {latest} is installed. A running Tarragon changes at its next start.\n"
    ))
}

/// Run `tarragon update --rollback`. Gives the text for the user.
///
/// # Errors
///
/// Returns the text for stderr when there is no version to go back to.
pub fn run_rollback() -> Result<String, String> {
    let run = || {
        let places = Places::from_env()?;
        let version = roll_back(&places)?;
        Ok::<_, UpdateError>(rollback_text(&version, &backup_path(&database(&places))))
    };
    run().map_err(|error| format!("tarragon: cannot go back: {error}\n"))
}

/// The database the installed app uses.
fn database(places: &Places) -> std::path::PathBuf {
    data_dir::override_path(std::env::var_os("TARRAGON_DB")).unwrap_or_else(|| places.db())
}

/// What the user reads after a rollback.
pub(super) fn rollback_text(version: &str, backup: &Path) -> String {
    let mut text = format!(
        "Tarragon {version} is active again. A running Tarragon changes at its next start.\n"
    );
    if backup.is_file() {
        text.push_str("Your data did not change. The database from before the update is in:\n  ");
        text.push_str(&backup.display().to_string());
        text.push('\n');
    }
    text
}

/// One line on a terminal that counts the download.
#[derive(Default)]
struct Meter {
    /// The last percentage on the line.
    shown: Option<u64>,
}

impl Meter {
    /// Show the progress when it moved by a whole percent.
    fn show(&mut self, done: u64, total: Option<u64>) {
        let Some(total) = total.filter(|total| *total > 0) else {
            return;
        };
        let percent = done.saturating_mul(100) / total;
        if self.shown == Some(percent) || !std::io::stderr().is_terminal() {
            return;
        }
        self.shown = Some(percent);
        eprint!("\rDownloading {percent}%");
        let _ = std::io::stderr().flush();
    }

    /// End the line.
    fn end(&self) {
        if self.shown.is_some() {
            eprintln!();
        }
    }
}
