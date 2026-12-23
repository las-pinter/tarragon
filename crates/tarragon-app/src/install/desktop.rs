//! The applications menu entry and its icon.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{InstallError, Places, io_error, remove_file, write_file};
use crate::editor::xdg;
use crate::process::{kill_and_reap, wait_until};
use crate::window::APP_ID;

/// The icon the menu shows.
const ICON: &[u8] = include_bytes!("../../../../assets/icon.svg");
/// The type of a folder.
const FOLDER_TYPE: &str = "inode/directory";
/// How long one desktop tool may take.
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);

/// The desktop tools of the system, so tests never touch the real desktop.
pub struct Tools<'a> {
    /// Rebuild the type index of an applications folder.
    pub refresh: &'a dyn Fn(&Path),
    /// The desktop id of the default app for folders.
    pub folder_app: &'a dyn Fn() -> Option<String>,
    /// Make a desktop id the default app for folders.
    pub set_folder_app: &'a dyn Fn(&str),
}

impl Tools<'static> {
    /// The tools of this system. A missing tool does nothing.
    pub fn system() -> Self {
        Self {
            refresh: &|applications| {
                run("update-desktop-database", &[applications.as_os_str()]);
            },
            folder_app: &|| {
                xdg::default_app_id(FOLDER_TYPE, &xdg::Env::from_process())
                    .ok()
                    .flatten()
            },
            set_folder_app: &|id| {
                run(
                    "xdg-mime",
                    &["default".as_ref(), id.as_ref(), FOLDER_TYPE.as_ref()],
                );
            },
        }
    }
}

/// Run a desktop tool with a deadline and no output. A failure is logged,
/// because the entry works without the tool.
fn run(program: &str, args: &[&std::ffi::OsStr]) {
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            tracing::debug!("cannot run {program}: {error}");
            return;
        }
    };
    match wait_until(&mut child, Instant::now() + TOOL_TIMEOUT) {
        Ok(Some(status)) if status.success() => {}
        Ok(Some(status)) => tracing::warn!("{program} ended with {status}"),
        Ok(None) | Err(_) => {
            tracing::warn!("{program} did not end in time");
            kill_and_reap(&mut child);
        }
    }
}

/// The file name of the entry, which is also its desktop id.
fn entry_id() -> String {
    format!("{APP_ID}.desktop")
}

/// The entry file.
fn entry_path(places: &Places) -> PathBuf {
    places.share.join("applications").join(entry_id())
}

/// The icon file.
fn icon_path(places: &Places) -> PathBuf {
    places
        .share
        .join("icons/hicolor/scalable/apps")
        .join(format!("{APP_ID}.svg"))
}

/// The text of the menu entry that starts `link`. With `folders`, file
/// managers offer Tarragon under "Open with" for a folder.
///
/// The entry names the full path, because `~/.local/bin` may not be on the
/// `PATH` of the desktop.
pub(super) fn entry_text(link: &Path, folders: bool) -> Result<String, InstallError> {
    let program = link
        .to_str()
        .filter(|text| !text.chars().any(char::is_control))
        // The entry format forbids `=` in a program path.
        .filter(|text| !text.contains('='))
        .ok_or_else(|| InstallError::BadPath(link.to_path_buf()))?;
    let mime = if folders {
        format!("MimeType={FOLDER_TYPE};\n")
    } else {
        String::new()
    };
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Version=1.0\n\
         Name=Tarragon\n\
         GenericName=Image Browser\n\
         Comment=Browse and organize images, sketches, and PSD files\n\
         Exec={} %f\n\
         Icon={APP_ID}\n\
         Terminal=false\n\
         Categories=Graphics;Viewer;\n\
         StartupWMClass={APP_ID}\n\
         {mime}",
        exec_word(program)
    ))
}

/// Quote a program path for the `Exec` key. The quoting adds a backslash
/// before four characters, `%` doubles, and then the string value itself
/// doubles every backslash.
fn exec_word(program: &str) -> String {
    let mut quoted = String::from("\"");
    for c in program.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

/// Write the entry and the icon. Gives whether the entry offers folders.
///
/// A system with no chosen folder app takes the first entry that names the
/// type, and entries of the user come first. Tarragon must not become the
/// file manager that way, so the app from before is set again, and when that
/// does not help the entry drops the type.
pub(super) fn add(places: &Places, entry: &str, tools: &Tools<'_>) -> Result<bool, InstallError> {
    let icon = icon_path(places);
    let path = entry_path(places);
    for file in [&icon, &path] {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder).map_err(io_error("create", folder))?;
        }
    }
    let id = entry_id();
    let before = (tools.folder_app)();
    write_file(&icon, ICON)?;
    write_file(&path, entry.as_bytes())?;
    let applications = path.parent().unwrap_or(&places.share);
    (tools.refresh)(applications);
    let took_over = || (tools.folder_app)().as_deref() == Some(id.as_str());
    // The user chose Tarragon before, so it stays.
    if before.as_deref() == Some(id.as_str()) || !took_over() {
        return Ok(true);
    }
    if let Some(before) = before {
        (tools.set_folder_app)(&before);
        if !took_over() {
            return Ok(true);
        }
    }
    write_file(&path, entry_text(&places.link, false)?.as_bytes())?;
    (tools.refresh)(applications);
    Ok(false)
}

/// Remove the entry and the icon.
pub(super) fn remove(places: &Places, tools: &Tools<'_>) -> Result<(), InstallError> {
    let path = entry_path(places);
    remove_file(&path)?;
    remove_file(&icon_path(places))?;
    if let Some(applications) = path.parent().filter(|folder| folder.is_dir()) {
        (tools.refresh)(applications);
    }
    Ok(())
}
