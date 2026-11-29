//! The debounced autosave timer.

use std::time::{Duration, Instant};

/// How long after the last edit an autosave runs.
pub const AUTOSAVE_DELAY: Duration = Duration::from_secs(1);

/// A one-second debounce for the canvas autosave.
#[derive(Debug, Default, Clone, Copy)]
pub struct Autosave {
    due: Option<Instant>,
}

impl Autosave {
    /// A timer with no save pending.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Note an edit: the save is due [`AUTOSAVE_DELAY`] from `now`.
    pub fn mark(&mut self, now: Instant) {
        self.due = Some(now + AUTOSAVE_DELAY);
    }

    /// Whether a save waits.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.due.is_some()
    }

    /// True once when the delay has passed; clears the pending save.
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests;
