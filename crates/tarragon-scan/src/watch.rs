//! The event filter and the debounce timing that the folder watchers share.
//!
//! [`crate::watch_set::FolderSetWatcher`] uses them: one burst of filesystem
//! events gives one callback after [`DEBOUNCE`], or after [`MAX_WAIT`] when
//! the events never stop.

use std::time::Duration;

use notify::EventKind;
use notify::event::ModifyKind;

/// The debounce window: one burst of events gives one callback after 500 ms.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// The longest a steady stream of events can delay the callback.
///
/// Without it, a large copy that writes less than [`DEBOUNCE`] apart would
/// hold the callback back until the copy ends.
pub const MAX_WAIT: Duration = Duration::from_secs(5);

/// Return true when the event can change the folder contents.
///
/// Access events are dropped, because our own rescan reads the folder. A
/// content or metadata change on a subfolder is dropped too: some backends
/// report it when a file deeper down changes, and the rescan lists only image
/// files. Create, remove, and rename of a subfolder still count.
/// Keep `Other` and `Any`, because they can carry the rescan-on-drop signal.
pub(crate) fn is_change(event: &notify::Event) -> bool {
    match event.kind {
        EventKind::Access(_) => false,
        EventKind::Modify(ModifyKind::Name(_)) => true,
        EventKind::Modify(_) => {
            event.paths.is_empty() || !event.paths.iter().all(|path| path.is_dir())
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use super::{DEBOUNCE, is_change};
    use notify::EventKind;
    use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind, RenameMode};

    /// A temporary folder that removes itself on drop.
    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        /// Create a unique temp folder with the given tag.
        fn new(tag: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tarragon-watch-{tag}-{}-{id}",
                tarragon_core::testing::run_tag()
            ));
            std::fs::create_dir_all(&path).expect("create the temp folder");
            Self { path }
        }

        /// Return the folder path.
        fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn the_debounce_window_is_500_ms() {
        assert_eq!(DEBOUNCE, Duration::from_millis(500));
    }

    /// Build an event of `kind` for `path`.
    fn event(kind: EventKind, path: &Path) -> notify::Event {
        notify::Event::new(kind).add_path(path.to_path_buf())
    }

    #[test]
    fn only_access_events_are_dropped() {
        let temp = TempDir::new("kinds");
        let file = temp.path().join("art.png");
        assert!(
            !is_change(&event(EventKind::Access(AccessKind::Any), &file)),
            "an access event must be dropped"
        );
        assert!(
            is_change(&event(EventKind::Create(CreateKind::Any), &file)),
            "a create event must rescan"
        );
        assert!(
            is_change(&event(EventKind::Modify(ModifyKind::Any), &file)),
            "a modify event must rescan"
        );
        assert!(
            is_change(&event(EventKind::Remove(RemoveKind::Any), &file)),
            "a remove event must rescan"
        );
        assert!(
            is_change(&event(EventKind::Other, &file)),
            "an other event must rescan"
        );
        assert!(
            is_change(&event(EventKind::Any, &file)),
            "an any event must rescan"
        );
    }

    #[test]
    fn a_subfolder_modify_is_dropped_but_its_other_changes_count() {
        let temp = TempDir::new("dirkinds");
        let dir = temp.path();
        assert!(
            !is_change(&event(EventKind::Modify(ModifyKind::Any), dir)),
            "a subfolder modify must be dropped"
        );
        assert!(
            is_change(&event(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                dir
            )),
            "a subfolder rename must rescan"
        );
        assert!(
            is_change(&event(EventKind::Create(CreateKind::Folder), dir)),
            "a subfolder create must rescan"
        );
        assert!(
            is_change(&event(EventKind::Remove(RemoveKind::Folder), dir)),
            "a subfolder remove must rescan"
        );
    }
}
