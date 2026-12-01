//! Tests for the undo history.

use super::Document;
use crate::model::{Canvas, Ink, Item, ItemKind, Transform};

/// Append a sticky note named `text`.
fn push(canvas: &mut Canvas, text: &str) {
    canvas.items.push(Item {
        transform: Transform::new([0.0, 0.0], [10.0, 10.0]),
        locked: false,
        kind: ItemKind::Sticky {
            text: text.to_owned(),
            ink: Ink {
                rgba: [0, 0, 0, 255],
            },
        },
    });
}

/// The text of the one note in `canvas`.
fn note(canvas: &Canvas) -> &str {
    match &canvas.items[0].kind {
        ItemKind::Sticky { text, .. } => text,
        other => panic!("not a note: {other:?}"),
    }
}

#[test]
fn a_fresh_document_has_no_undo_or_redo() {
    let mut doc = Document::new(Canvas::default());
    assert!(!doc.can_undo());
    assert!(!doc.can_redo());
    assert!(!doc.undo());
    assert!(!doc.redo());
}

#[test]
fn the_oldest_step_falls_off_after_one_hundred_edits() {
    let mut doc = Document::new(Canvas::default());
    for index in 0..=Document::UNDO_LIMIT {
        doc.edit(|canvas| push(canvas, &index.to_string()));
    }
    assert_eq!(doc.canvas().items.len(), Document::UNDO_LIMIT + 1);

    let mut undone = 0;
    while doc.undo() {
        undone += 1;
    }
    assert_eq!(undone, Document::UNDO_LIMIT);
    // The state before the first edit fell off; the oldest kept state is
    // after that edit, with one note.
    assert_eq!(doc.canvas().items.len(), 1);
    assert_eq!(note(doc.canvas()), "0");
}

#[test]
fn a_new_edit_after_undo_clears_redo() {
    let mut doc = Document::new(Canvas::default());
    doc.edit(|canvas| push(canvas, "a"));
    doc.edit(|canvas| push(canvas, "b"));
    assert!(doc.undo());
    assert!(doc.can_redo());

    doc.edit(|canvas| push(canvas, "c"));
    assert!(!doc.can_redo());
    assert!(!doc.redo());
}

#[test]
fn the_revision_moves_one_per_applied_change() {
    let mut doc = Document::new(Canvas::default());
    assert_eq!(doc.revision(), 0, "a fresh document");
    assert!(!doc.undo() && !doc.redo());
    assert_eq!(doc.revision(), 0, "a refused undo or redo moves nothing");
    doc.edit(|canvas| push(canvas, "a"));
    assert_eq!(doc.revision(), 1, "an edit");
    assert!(doc.undo());
    assert_eq!(doc.revision(), 2, "an undo");
    assert!(doc.redo());
    assert_eq!(doc.revision(), 3, "a redo");
}

#[test]
fn undo_then_redo_restores_the_same_canvas() {
    let mut doc = Document::new(Canvas::default());
    doc.edit(|canvas| push(canvas, "a"));
    doc.edit(|canvas| push(canvas, "b"));
    let after_two = doc.canvas().clone();

    assert!(doc.undo());
    assert!(doc.undo());
    assert_eq!(doc.canvas(), &Canvas::default());
    assert!(doc.redo());
    assert!(doc.redo());
    assert_eq!(doc.canvas(), &after_two);
}

#[test]
fn a_change_without_history_is_not_an_undo_step() {
    let mut doc = Document::new(Canvas::default());
    doc.edit(|canvas| push(canvas, "pasted"));
    doc.edit(|canvas| push(canvas, "typed"));
    assert!(doc.undo());
    assert!(doc.can_redo(), "the undo left a redo step");

    let revision = doc.revision();
    doc.change_without_history(|canvas| push(canvas, "fitted"));
    assert_eq!(doc.revision(), revision + 1, "the rows see the change");
    assert!(doc.can_redo(), "the redo step survives");
    assert_eq!(note(doc.canvas()), "pasted");

    // The next undo still takes the previous user edit, not the adjust.
    assert!(doc.undo());
    assert_eq!(doc.canvas().items, []);
}
