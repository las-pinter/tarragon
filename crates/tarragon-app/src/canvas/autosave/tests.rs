//! Tests for the autosave timer.

use std::time::{Duration, Instant};

use super::{AUTOSAVE_DELAY, Autosave};

#[test]
fn a_save_is_due_one_second_after_the_last_edit() {
    let mut autosave = Autosave::new();
    let start = Instant::now();
    assert!(!autosave.is_pending());
    assert!(!autosave.take_due(start));

    autosave.mark(start);
    assert!(autosave.is_pending());
    assert!(!autosave.take_due(start + Duration::from_millis(999)));
    assert!(autosave.take_due(start + AUTOSAVE_DELAY));

    // A new edit pushes the save back.
    let second = start + Duration::from_millis(500);
    autosave.mark(second);
    assert!(!autosave.take_due(start + AUTOSAVE_DELAY));
    assert!(autosave.take_due(second + AUTOSAVE_DELAY));

    // A taken save is not due again.
    assert!(!autosave.is_pending());
    assert!(!autosave.take_due(start + 10 * AUTOSAVE_DELAY));
}
