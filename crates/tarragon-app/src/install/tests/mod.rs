//! Tests for the installed copy. Each one works in its own home folder and
//! with its own desktop tools.

mod import;
mod layout;
mod menu;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{InstallError, Installed, Places, Tools, install, uninstall};
use crate::instance::hold_under;

/// A home folder that removes itself on drop.
pub(crate) struct Home {
    pub(crate) dir: PathBuf,
    pub(crate) places: Places,
}

impl Home {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "tarragon-install-{}-{id}",
            tarragon_core::testing::run_tag()
        ));
        fs::create_dir_all(dir.join("run")).expect("create the home");
        let dir = fs::canonicalize(dir).expect("resolve the home");
        let places = Places::from_values(Some(dir.clone().into()), None).expect("the places");
        Self { dir, places }
    }

    /// An unpacked release whose program holds `text`.
    fn release(&self, text: &str) -> PathBuf {
        let folder = self.dir.join(format!("release-{text}"));
        fs::create_dir_all(folder.join("data")).expect("create the release");
        fs::write(folder.join("tarragon"), text).expect("write the program");
        fs::write(folder.join("LICENSE"), "license").expect("write the license");
        folder
    }

    /// Install a release with quiet desktop tools.
    pub(crate) fn install(
        &self,
        version: &str,
        import: Option<&Path>,
    ) -> Result<Installed, InstallError> {
        let release = self.release(version);
        let done = quiet(|tools| {
            install(&self.places, &release, version, import, tools, &|db| {
                hold_under(db, &self.dir.join("run"))
            })
        });
        fs::remove_dir_all(&release).expect("remove the release");
        done
    }

    /// Uninstall with quiet desktop tools.
    pub(crate) fn uninstall(&self) -> Result<(), InstallError> {
        quiet(|tools| {
            uninstall(&self.places, tools, &|db| {
                hold_under(db, &self.dir.join("run"))
            })
        })
    }

    /// What the program behind the link holds.
    pub(crate) fn active_text(&self) -> String {
        fs::read_to_string(&self.places.link).expect("read through the link")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Call `run` with tools that find another file manager and change nothing.
fn quiet<T>(run: impl FnOnce(&Tools<'_>) -> T) -> T {
    run(&Tools {
        refresh: &|_| {},
        folder_app: &|| Some("files.desktop".to_owned()),
        set_folder_app: &|_| panic!("the folder app was changed"),
    })
}

/// Every file below `root` with its bytes and time. A folder has no bytes.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (Option<Vec<u8>>, std::time::SystemTime)> {
    let mut found = BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).expect("list the folder").flatten() {
            let path = entry.path();
            let meta = fs::symlink_metadata(&path).expect("read the entry");
            let time = meta.modified().expect("the time");
            if meta.is_dir() {
                open.push(path.clone());
                found.insert(path, (None, time));
            } else {
                let bytes = fs::read(&path).expect("read the file");
                found.insert(path, (Some(bytes), time));
            }
        }
    }
    found
}
