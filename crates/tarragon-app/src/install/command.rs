//! The terminal commands of an installed copy.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::{InstallError, Installed, Places, Tools, install, uninstall};
use crate::instance;

/// Run `tarragon install`. Gives the text for the user.
///
/// # Errors
///
/// Returns the text for stderr when the install fails.
pub fn run_install(import: Option<&Path>) -> Result<String, String> {
    let version = env!("CARGO_PKG_VERSION");
    let run = || {
        let places = Places::from_env()?;
        let source = program_folder()?;
        if let Some(folder) = import {
            println!("Copying the data of {}...", folder.display());
        }
        let done = install(
            &places,
            &source,
            version,
            import,
            &Tools::system(),
            &instance::hold,
        )?;
        Ok::<_, InstallError>(install_text(
            &places,
            version,
            &done,
            std::env::var_os("PATH").as_deref(),
        ))
    };
    run().map_err(|error| format!("tarragon: cannot install: {error}\n"))
}

/// Run `tarragon uninstall`. Gives the text for the user.
///
/// # Errors
///
/// Returns the text for stderr when the uninstall fails.
pub fn run_uninstall() -> Result<String, String> {
    let run = || {
        let places = Places::from_env()?;
        uninstall(&places, &Tools::system(), &instance::hold)?;
        Ok::<_, InstallError>(uninstall_text(&places))
    };
    run().map_err(|error| format!("tarragon: cannot uninstall: {error}\n"))
}

/// The folder of the running program, with links resolved.
fn program_folder() -> Result<PathBuf, InstallError> {
    let failed = |source| InstallError::Io {
        action: "find",
        path: PathBuf::from("the running program"),
        source,
    };
    let program = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(failed)?;
    Ok(program.parent().unwrap_or(Path::new("/")).to_path_buf())
}

/// What the user reads after an install.
pub(super) fn install_text(
    places: &Places,
    version: &str,
    done: &Installed,
    path: Option<&OsStr>,
) -> String {
    let mut text = format!(
        "Tarragon {version} is installed. Start it from the applications menu, or with:\n  {}\n",
        places.link().display()
    );
    if let Some(imported) = &done.imported {
        let _ = writeln!(
            text,
            "Copied {} files ({} MB) to {}. The portable copy did not change.",
            imported.files,
            imported.bytes / 1_000_000,
            places.data_root().display()
        );
        if let Some(cache) = &imported.shared_cache {
            let _ = writeln!(
                text,
                "Both copies now use the thumbnail folder {}. \
                 You can choose another one in Preferences.",
                cache.display()
            );
        }
    }
    if !done.opens_folders {
        text.push_str(
            "File managers do not offer Tarragon for folders, \
             because it would have become the default for them.\n",
        );
    }
    let bin = places.link().parent().unwrap_or(places.link());
    let on_path = path.is_some_and(|path| std::env::split_paths(path).any(|dir| dir == bin));
    if !on_path {
        let _ = writeln!(
            text,
            "{} is not on your PATH. Add it to run \"tarragon\" in a terminal.",
            bin.display()
        );
    }
    text
}

/// What the user reads after an uninstall.
fn uninstall_text(places: &Places) -> String {
    let data = places.data_root();
    if data.exists() {
        format!(
            "Tarragon is removed. Your tags, canvases, and settings are still in:\n  {}\n",
            data.display()
        )
    } else {
        "Tarragon is removed.\n".to_owned()
    }
}
