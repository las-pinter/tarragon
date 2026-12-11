//! Pick the program and arguments that open a file in an editor.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

use tarragon_db::{Database, DbError};

use self::exec::{ExecLine, ListKind};
pub use self::many::{OpenReport, open_many};

/// The key that holds the fallback template for every extension.
const FALLBACK_KEY: &str = "*";
/// The text in a template that stands for the file path.
const PLACEHOLDER: &str = "{file}";
/// The argument in a template that stands for the whole list of files.
const LIST_PLACEHOLDER: &str = "{files}";

/// A program and its arguments, ready to hand to a process builder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// The program to run.
    pub program: OsString,
    /// The arguments, with the file path already in place.
    pub args: Vec<OsString>,
}

/// Find how to open `file`.
///
/// The template for the file extension wins, then the `*` template, then the
/// system opener. A blank template counts as no template.
///
/// # Errors
///
/// Returns the [`DbError`] of a failed template read.
pub fn resolve(db: &Database, file: &Path) -> Result<Launch, DbError> {
    let extension = template_extension(file);
    for key in template_keys(extension.as_deref()) {
        let Some(template) = db.editor_command(key)? else {
            continue;
        };
        if let Some(launch) = expand(&template, file) {
            return Ok(launch);
        }
    }
    Ok(system_opener(file))
}

/// How a file opens: once for this file, or once for a list of files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// Start the app for this one file.
    Single(Launch),
    /// Start the app once for all the files that share the template.
    List {
        /// The template text, so callers can group files by template.
        key: String,
        /// The parsed line; its slot takes the files.
        line: ExecLine,
    },
}

/// Find how to open `file`, and say whether the template takes many files.
///
/// The lookup order is that of [`resolve`]. A template with an argument that
/// is exactly `{files}` and no `{file}` gives [`Route::List`]. Every other
/// template, and the system opener, gives [`Route::Single`].
///
/// # Errors
///
/// Returns the [`DbError`] of a failed template read.
pub fn resolve_route(db: &Database, file: &Path) -> Result<Route, DbError> {
    let extension = template_extension(file);
    for key in template_keys(extension.as_deref()) {
        let Some(template) = db.editor_command(key)? else {
            continue;
        };
        if let Some(line) = list_line(&template) {
            return Ok(Route::List {
                key: template,
                line,
            });
        }
        if let Some(launch) = expand(&template, file) {
            return Ok(Route::Single(launch));
        }
    }
    Ok(Route::Single(system_opener(file)))
}

/// The lower-case extension of `file`, or `None` when it has none.
fn template_extension(file: &Path) -> Option<String> {
    file.extension()
        .map(|ext| ext.to_string_lossy().to_lowercase())
        .filter(|ext| !ext.is_empty())
}

/// The template keys to try, in order: the extension, then the fallback.
fn template_keys(extension: Option<&str>) -> impl Iterator<Item = &str> {
    extension.into_iter().chain([FALLBACK_KEY])
}

/// Why an editor could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The editor template could not be read.
    #[error("cannot read the editor command: {0}")]
    Db(#[from] DbError),
    /// The program did not start.
    #[error("cannot start `{program}`: {source}")]
    Spawn {
        /// The program that failed to start.
        program: String,
        /// The error from the operating system.
        source: io::Error,
    },
}

/// Open `file` in its editor without waiting for the editor to end.
///
/// # Errors
///
/// Returns [`OpenError::Db`] when the template read fails, and
/// [`OpenError::Spawn`] when the program does not start.
pub fn open(db: &Database, file: &Path) -> Result<(), OpenError> {
    open_with_path(db, file, None)
}

/// [`open`] with an optional `PATH` for the child, so tests need not change the
/// environment of the whole process.
fn open_with_path(db: &Database, file: &Path, path: Option<&OsStr>) -> Result<(), OpenError> {
    let launch = resolve(db, file)?;
    spawn_with_path(&launch, path).map_err(|source| OpenError::Spawn {
        program: launch.program.to_string_lossy().into_owned(),
        source,
    })?;
    let name = file.file_name().unwrap_or(file.as_os_str());
    tracing::info!("user opened editor for {}", name.to_string_lossy());
    Ok(())
}

/// Show the folder of `file` in the file manager, without waiting for it.
///
/// The system opener runs on the folder, so the manager does not open the
/// file itself.
///
/// # Errors
///
/// Returns [`OpenError::Spawn`] when the program does not start.
pub fn open_folder_in_manager(file: &Path) -> Result<(), OpenError> {
    open_folder_with_path(file, None)
}

/// [`open_folder_in_manager`] with an optional `PATH` for the child.
fn open_folder_with_path(file: &Path, path: Option<&OsStr>) -> Result<(), OpenError> {
    open_system_with_path(file.parent().unwrap_or(file), path)
}

/// Open `file` in the default application of the system, without waiting.
///
/// The editor templates are not read, so a text file such as a crash report
/// never opens in an image editor that the `*` template names. `path` is the
/// `PATH` for the child, or none to inherit the process one.
///
/// # Errors
///
/// Returns [`OpenError::Spawn`] when the program does not start.
pub fn open_with_system(file: &Path, path: Option<&OsStr>) -> Result<(), OpenError> {
    open_system_with_path(file, path)
}

/// Start the system opener on `target` with an optional `PATH` for the child.
fn open_system_with_path(target: &Path, path: Option<&OsStr>) -> Result<(), OpenError> {
    let launch = system_opener(target);
    spawn_with_path(&launch, path).map_err(|source| OpenError::Spawn {
        program: launch.program.to_string_lossy().into_owned(),
        source,
    })
}

/// Start the program of `launch` and return at once, with an optional `PATH`
/// for the child.
///
/// A small thread waits for the child, so it does not stay a zombie.
///
/// # Errors
///
/// Returns the error of the failed process start.
fn spawn_with_path(launch: &Launch, path: Option<&OsStr>) -> io::Result<()> {
    let mut command = Command::new(&launch.program);
    add_args(&mut command, launch);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(path) = path {
        command.env("PATH", path);
    }
    let mut child = command.spawn()?;
    let waiter = std::thread::Builder::new()
        .name("tarragon-editor-wait".into())
        .spawn(move || {
            let _ = child.wait();
        });
    if let Err(error) = waiter {
        tracing::warn!("cannot start the editor wait thread: {error}");
    }
    Ok(())
}

/// Build a launch from a template, or `None` when it names no program.
fn expand(template: &str, file: &Path) -> Option<Launch> {
    let mut parts = split_template(template);
    if parts.first().is_none_or(String::is_empty) {
        return None;
    }
    let program = OsString::from(parts.remove(0));
    let has_placeholder = parts.iter().any(|part| part.contains(PLACEHOLDER));
    let mut args: Vec<OsString> = parts.iter().map(|part| substitute(part, file)).collect();
    if !has_placeholder {
        args.push(file.as_os_str().to_owned());
    }
    Some(Launch { program, args })
}

/// Build a many-file line from a template, or `None` when the template is not
/// one. It needs a program, an argument that is exactly `{files}`, and no
/// `{file}` anywhere, so a `{file}` template keeps its one-file meaning.
fn list_line(template: &str) -> Option<ExecLine> {
    let mut parts = split_template(template);
    if parts.first().is_none_or(String::is_empty) {
        return None;
    }
    if parts.iter().any(|part| part.contains(PLACEHOLDER)) {
        return None;
    }
    let program = parts.remove(0);
    let slot = parts.iter().position(|part| part == LIST_PLACEHOLDER)?;
    let after = parts.split_off(slot + 1);
    parts.pop();
    Some(ExecLine {
        program,
        before: parts,
        after,
        list: ListKind::Many,
        uri: false,
    })
}

/// Replace each placeholder in `part` with the path. The path goes in as an
/// `OsStr`, so a name that is not valid text reaches the program unchanged.
fn substitute(part: &str, file: &Path) -> OsString {
    let mut out = OsString::with_capacity(part.len() + file.as_os_str().len());
    let mut pieces = part.split(PLACEHOLDER);
    if let Some(first) = pieces.next() {
        out.push(first);
    }
    for piece in pieces {
        out.push(file.as_os_str());
        out.push(piece);
    }
    out
}

/// Split a template on white space. A double-quoted part is one argument with
/// the quotes removed, and an unclosed quote runs to the end. No shell runs, so
/// there are no escapes.
fn split_template(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    for ch in text.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            c if c.is_whitespace() && !quoted => {
                if started {
                    parts.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        parts.push(current);
    }
    parts
}

/// Add the arguments of `launch` to `command`.
///
/// `explorer.exe` reads a comma as a switch separator, and the standard
/// library quotes only an argument with a space or a tab. Its arguments are
/// quoted here instead; a Windows path cannot hold a `"`.
fn add_args(command: &mut Command, launch: &Launch) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if launch.program == OsStr::new(WINDOWS_OPENER) {
            for arg in &launch.args {
                command.raw_arg(quoted(arg));
            }
            return;
        }
    }
    command.args(&launch.args);
}

/// `arg` in double quotes.
///
/// Trailing backslashes are doubled, so a drive root such as `C:\` does not
/// escape the closing quote.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows opener quotes")
)]
fn quoted(arg: &OsStr) -> OsString {
    let trailing = arg
        .as_encoded_bytes()
        .iter()
        .rev()
        .take_while(|&&byte| byte == b'\\')
        .count();
    let mut text = OsString::from("\"");
    text.push(arg);
    text.push("\\".repeat(trailing));
    text.push("\"");
    text
}

/// The program that opens a file in its default application on Windows.
const WINDOWS_OPENER: &str = "explorer.exe";

/// The opener the operating system ships for the default application.
///
/// On Windows it is `explorer.exe`, not `cmd /C start`: `cmd` parses the
/// path, so a name with `&` would run a second command. `add_args` quotes the
/// path, so a comma in it is not a switch separator. The exit code is not
/// read, so the code `explorer.exe` returns does not matter.
fn system_opener(file: &Path) -> Launch {
    let path = file.as_os_str().to_owned();
    if cfg!(target_os = "windows") {
        Launch {
            program: WINDOWS_OPENER.into(),
            args: vec![path],
        }
    } else if cfg!(target_os = "macos") {
        Launch {
            program: "open".into(),
            args: vec![path],
        }
    } else {
        Launch {
            program: "xdg-open".into(),
            args: vec![path],
        }
    }
}

pub mod choices;
#[cfg(target_os = "linux")]
mod desktop;
// Only the Linux desktop entries are parsed; elsewhere the parser runs in
// its tests alone. The Linux lint still catches dead code here.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod exec;
mod many;
mod plan;
#[cfg(target_os = "linux")]
mod xdg;

#[cfg(test)]
mod tests;
