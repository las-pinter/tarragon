//! The native folder and file dialog, run on its own thread.
//!
//! A dialog blocks until the user answers. The interface thread must not
//! wait, so [`Picker`] runs the dialog on a worker thread and the interface
//! polls for the answer each frame.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use crate::pipeline::Repaint;

/// The environment variable that replaces the native folder dialog with a
/// fixed answer. A native dialog cannot run under a virtual display, so smoke
/// runs set it to a folder path.
const FAKE_PICK_VAR: &str = "TARRAGON_FAKE_PICK";
/// The environment variable that answers a file pick with a fixed file, for
/// the same reason as [`FAKE_PICK_VAR`].
const FAKE_FILE_VAR: &str = "TARRAGON_FAKE_FILE";
/// The environment variable that answers a save dialog with a fixed path, for
/// the same reason as [`FAKE_PICK_VAR`].
const FAKE_SAVE_VAR: &str = "TARRAGON_FAKE_SAVE";

/// What the user is picking a folder or a file for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A folder to open as a library.
    OpenFolder,
    /// The folder that holds the thumbnail cache.
    CacheDir,
    /// The folder the canvas image strip shows.
    CanvasStrip,
    /// The image file a missing canvas item is relinked to.
    CanvasRelink,
    /// Where the exported PNG of the open canvas goes.
    CanvasExport,
}

/// The dialog a purpose opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A folder pick.
    Folder,
    /// A file pick.
    File,
    /// A save dialog with a suggested name.
    Save,
}

impl Purpose {
    /// The dialog this purpose opens.
    fn kind(self) -> Kind {
        match self {
            Self::CanvasRelink => Kind::File,
            Self::CanvasExport => Kind::Save,
            Self::OpenFolder | Self::CacheDir | Self::CanvasStrip => Kind::Folder,
        }
    }
}

/// Something that asks the user for a folder or a file and waits for the
/// answer.
pub trait Dialog: Send + 'static {
    /// Shows the folder dialog, opened at `start` when given. Returns the
    /// chosen folder, or `None` when the user cancels or no dialog can open.
    fn pick(&self, start: Option<&Path>) -> Option<PathBuf>;

    /// Shows the file dialog, opened at `start` when given. Returns the
    /// chosen file; the default answer is a cancel.
    fn pick_file(&self, _start: Option<&Path>) -> Option<PathBuf> {
        None
    }

    /// Shows the save dialog, opened at `start` and suggesting `file_name`.
    /// Returns the chosen path; the default answer is a cancel.
    fn save_file(&self, _start: Option<&Path>, _file_name: &str) -> Option<PathBuf> {
        None
    }
}

/// The desktop folder dialog, reached through the desktop portal.
pub struct NativeDialog;

impl Dialog for NativeDialog {
    fn pick(&self, start: Option<&Path>) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_folder()
    }

    fn pick_file(&self, start: Option<&Path>) -> Option<PathBuf> {
        let extensions: Vec<&str> = tarragon_core::format::SUPPORTED_EXTENSIONS
            .iter()
            .filter_map(|extension| extension.strip_prefix('.'))
            .collect();
        let mut dialog = rfd::FileDialog::new().add_filter("Images", &extensions);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.pick_file()
    }

    fn save_file(&self, start: Option<&Path>, file_name: &str) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new()
            .add_filter("PNG", &["png"])
            .set_file_name(file_name);
        if let Some(start) = start {
            dialog = dialog.set_directory(start);
        }
        dialog.save_file()
    }
}

/// A dialog that always answers with the same folder, file, or save path.
struct FixedDialog {
    folder: Option<PathBuf>,
    file: Option<PathBuf>,
    save: Option<PathBuf>,
}

impl Dialog for FixedDialog {
    fn pick(&self, _start: Option<&Path>) -> Option<PathBuf> {
        self.folder.clone()
    }

    fn pick_file(&self, _start: Option<&Path>) -> Option<PathBuf> {
        self.file.clone()
    }

    fn save_file(&self, _start: Option<&Path>, _file_name: &str) -> Option<PathBuf> {
        self.save.clone()
    }
}

/// Runs one dialog at a time off the interface thread.
///
/// [`Picker::new`] uses the native dialog. When the `TARRAGON_FAKE_PICK`
/// environment variable holds a path, it uses a dialog that answers that
/// path instead, so smoke runs work without a screen to click on;
/// `TARRAGON_FAKE_FILE` answers a file pick and `TARRAGON_FAKE_SAVE` a save
/// dialog the same way. The variables are read once, when the picker is
/// built, and they work in every build. It only chooses a path the user could
/// have chosen, and the caller still normalizes whatever path comes back.
pub struct Picker {
    dialog: Arc<Mutex<Box<dyn Dialog>>>,
    repaint: Repaint,
    /// The purpose and the answer channel of the open dialog, if any.
    pending: Option<(Purpose, Receiver<Option<PathBuf>>)>,
}

impl Picker {
    /// Builds a picker. `repaint` runs on the worker thread each time a
    /// dialog answers.
    pub fn new(repaint: impl Fn() + Send + Sync + 'static) -> Self {
        Self::from_env_value(
            std::env::var_os(FAKE_PICK_VAR),
            std::env::var_os(FAKE_FILE_VAR),
            std::env::var_os(FAKE_SAVE_VAR),
            repaint,
        )
    }

    /// Builds a picker from the values of the fake variables.
    fn from_env_value(
        folder: Option<OsString>,
        file: Option<OsString>,
        save: Option<OsString>,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let dialog: Box<dyn Dialog> = match (folder, file, save) {
            (None, None, None) => Box::new(NativeDialog),
            (folder, file, save) => Box::new(FixedDialog {
                folder: folder.map(PathBuf::from),
                file: file.map(PathBuf::from),
                save: save.map(PathBuf::from),
            }),
        };
        Self::with_dialog(dialog, repaint)
    }

    /// Builds a picker around any dialog.
    pub fn with_dialog(
        dialog: Box<dyn Dialog>,
        repaint: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            dialog: Arc::new(Mutex::new(dialog)),
            repaint: Arc::new(repaint),
            pending: None,
        }
    }

    /// Opens a folder or file dialog for `purpose` at `start`. Returns false,
    /// and starts nothing, while an earlier dialog has no answer yet. A save
    /// purpose opens nothing here; [`Picker::ask_save`] carries its name.
    pub fn ask(&mut self, purpose: Purpose, start: Option<PathBuf>) -> bool {
        match purpose.kind() {
            Kind::Save => false,
            kind => self.start(purpose, kind, start, None),
        }
    }

    /// Opens a save dialog for `purpose` at `start`, suggesting `file_name`.
    /// Returns false, and starts nothing, while an earlier dialog has no
    /// answer yet.
    pub fn ask_save(
        &mut self,
        purpose: Purpose,
        start: Option<PathBuf>,
        file_name: String,
    ) -> bool {
        self.start(purpose, Kind::Save, start, Some(file_name))
    }

    /// Opens the dialog `kind` names, carrying the purpose and the answer.
    fn start(
        &mut self,
        purpose: Purpose,
        kind: Kind,
        start: Option<PathBuf>,
        save_name: Option<String>,
    ) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let (tx, rx) = mpsc::channel();
        let dialog = Arc::clone(&self.dialog);
        let repaint = Arc::clone(&self.repaint);
        let spawned = thread::Builder::new()
            .name("tarragon-picker".into())
            .spawn(move || {
                let dialog = dialog.lock().unwrap_or_else(PoisonError::into_inner);
                let answer = match kind {
                    Kind::Save => {
                        dialog.save_file(start.as_deref(), save_name.as_deref().unwrap_or_default())
                    }
                    Kind::File => dialog.pick_file(start.as_deref()),
                    Kind::Folder => dialog.pick(start.as_deref()),
                };
                // The picker may be gone by now; a lost answer is fine.
                let _ = tx.send(answer);
                repaint();
            });
        if let Err(err) = spawned {
            // The closure and its sender are dropped, so `poll` reports a
            // cancelled dialog. The repaint makes the interface poll now.
            tracing::warn!("cannot start the dialog thread: {err}");
            (self.repaint)();
        }
        self.pending = Some((purpose, rx));
        true
    }

    /// Returns the answer of the open dialog once, then `None` until the
    /// next `ask`. The path is `None` when the user cancelled or the dialog
    /// could not run.
    pub fn poll(&mut self) -> Option<(Purpose, Option<PathBuf>)> {
        let (purpose, rx) = self.pending.as_ref()?;
        let purpose = *purpose;
        let answer = match rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                tracing::warn!("the dialog ended without an answer");
                None
            }
        };
        self.pending = None;
        Some((purpose, answer))
    }
}

#[cfg(test)]
mod tests;
