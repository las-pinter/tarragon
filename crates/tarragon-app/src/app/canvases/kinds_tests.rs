//! Moving and copying every item kind: the points of a stroke, an arrow, and
//! a line travel with the item.

use tarragon_canvas::{Ink, Item, ItemKind, TextSize, Transform};
use tarragon_ui::canvas::{ItemTransform, SelectionAction};

use crate::app::preview_tests::Rig;

const INK: Ink = Ink {
    rgba: [0, 0, 0, 255],
};

/// A rig whose open canvas holds an arrow from (10, 20) to (110, 60) and a
/// text label at (200, 0).
fn rig_with_arrow_and_text() -> Rig {
    let mut rig = Rig::new(&[], &[], 1);
    rig.app.create_canvas(&rig.ctx);
    let open = rig.app.canvas.as_mut().expect("the canvas opens");
    open.document.edit(|canvas| {
        canvas.items = vec![
            Item {
                transform: Transform::new([10.0, 20.0], [100.0, 40.0]),
                locked: false,
                kind: ItemKind::Arrow {
                    ink: INK,
                    width: 2.0,
                    from: [10.0, 20.0],
                    to: [110.0, 60.0],
                },
            },
            Item {
                transform: Transform::new([200.0, 0.0], [80.0, 30.0]),
                locked: false,
                kind: ItemKind::Text {
                    text: "Note".to_owned(),
                    size: TextSize::M,
                    ink: INK,
                },
            },
        ];
    });
    rig
}

/// The items of the open canvas.
fn items(rig: &Rig) -> Vec<Item> {
    rig.app
        .canvas
        .as_ref()
        .expect("the canvas opens")
        .document
        .canvas()
        .items
        .clone()
}

/// The ends of the arrow at `index`.
fn arrow_ends(rig: &Rig, index: usize) -> ([f32; 2], [f32; 2]) {
    match items(rig)[index].kind {
        ItemKind::Arrow { from, to, .. } => (from, to),
        ref other => panic!("item {index} is {other:?}"),
    }
}

#[test]
fn a_moved_arrow_takes_its_points_along() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.apply_transform_items(vec![ItemTransform {
        item: 0,
        pos: [40.0, 70.0],
        size: [100.0, 40.0],
        rotation: 0.0,
    }]);

    assert_eq!(arrow_ends(&rig, 0), ([40.0, 70.0], [140.0, 110.0]));
    assert_eq!(items(&rig)[0].transform.pos, [40.0, 70.0]);
}

#[test]
fn a_moved_text_takes_the_new_position() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.apply_transform_items(vec![ItemTransform {
        item: 1,
        pos: [250.0, 40.0],
        size: [80.0, 30.0],
        rotation: 0.0,
    }]);

    assert_eq!(items(&rig)[1].transform.pos, [250.0, 40.0]);
}

#[test]
fn a_duplicated_arrow_lands_beside_the_original() {
    let mut rig = rig_with_arrow_and_text();
    rig.app.canvas_selection = vec![0];

    rig.app.apply_selection_action(SelectionAction::Duplicate);

    assert_eq!(arrow_ends(&rig, 2), ([30.0, 40.0], [130.0, 80.0]));
    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [110.0, 60.0]));
}

#[test]
fn a_size_preset_sets_the_label_and_its_frame_in_one_step() {
    let mut rig = rig_with_arrow_and_text();
    let frames = vec![
        ItemTransform {
            item: 1,
            pos: [200.0, 0.0],
            size: [160.0, 70.0],
            rotation: 0.0,
        },
        // The arrow is not a label; its frame is ignored.
        ItemTransform {
            item: 0,
            pos: [0.0, 0.0],
            size: [5.0, 5.0],
            rotation: 0.0,
        },
    ];

    rig.app.apply_text_size(TextSize::Xl, &frames);

    let label = &items(&rig)[1];
    assert!(matches!(
        label.kind,
        ItemKind::Text {
            size: TextSize::Xl,
            ..
        }
    ));
    assert_eq!(label.transform.size, [160.0, 70.0]);
    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [110.0, 60.0]));
    rig.app.undo_canvas();
    assert!(matches!(
        items(&rig)[1].kind,
        ItemKind::Text {
            size: TextSize::M,
            ..
        }
    ));
    assert_eq!(items(&rig)[1].transform.size, [80.0, 30.0]);
}

#[test]
fn a_size_preset_with_no_label_records_no_step() {
    let mut rig = rig_with_arrow_and_text();
    let frames = vec![ItemTransform {
        item: 0,
        pos: [0.0, 0.0],
        size: [5.0, 5.0],
        rotation: 0.0,
    }];

    rig.app.apply_text_size(TextSize::Xl, &frames);

    assert_eq!(
        rig.app.shell.canvas().save_state(),
        tarragon_ui::canvas::SaveState::Saved
    );
}

#[test]
fn a_size_preset_leaves_a_locked_label_alone() {
    let mut rig = rig_with_arrow_and_text();
    let open = rig.app.canvas.as_mut().expect("the canvas opens");
    open.document.edit(|canvas| canvas.items[1].locked = true);
    let frames = vec![ItemTransform {
        item: 1,
        pos: [200.0, 0.0],
        size: [160.0, 70.0],
        rotation: 0.0,
    }];

    rig.app.apply_text_size(TextSize::Xl, &frames);

    let label = &items(&rig)[1];
    assert!(matches!(
        label.kind,
        ItemKind::Text {
            size: TextSize::M,
            ..
        }
    ));
    assert_eq!(label.transform.size, [80.0, 30.0]);
}

#[test]
fn moving_an_arrow_end_is_one_step() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.set_ends(0, [10.0, 20.0], [200.0, 20.0]);

    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [200.0, 20.0]));
    assert_eq!(items(&rig)[0].transform.pos, [10.0, 20.0]);
    assert_eq!(items(&rig)[0].transform.size, [190.0, 0.0]);
    rig.app.undo_canvas();
    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [110.0, 60.0]));
}

#[test]
fn a_locked_arrow_keeps_its_ends() {
    let mut rig = rig_with_arrow_and_text();
    let open = rig.app.canvas.as_mut().expect("the canvas opens");
    open.document.edit(|canvas| canvas.items[0].locked = true);

    rig.app.set_ends(0, [0.0, 0.0], [5.0, 5.0]);

    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [110.0, 60.0]));
}

#[test]
fn set_ends_ignores_a_text() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.set_ends(1, [0.0, 0.0], [5.0, 5.0]);

    assert_eq!(items(&rig)[1].transform.pos, [200.0, 0.0]);
    assert_eq!(
        rig.app.shell.canvas().save_state(),
        tarragon_ui::canvas::SaveState::Saved
    );
}

#[test]
fn a_resized_arrow_scales_its_points() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.apply_transform_items(vec![ItemTransform {
        item: 0,
        pos: [10.0, 20.0],
        size: [200.0, 80.0],
        rotation: 0.0,
    }]);

    assert_eq!(arrow_ends(&rig, 0), ([10.0, 20.0], [210.0, 100.0]));
}

#[test]
fn ends_that_did_not_move_change_nothing() {
    let mut rig = rig_with_arrow_and_text();

    rig.app.set_ends(0, [10.0, 20.0], [110.0, 60.0]);

    assert_eq!(
        rig.app.shell.canvas().save_state(),
        tarragon_ui::canvas::SaveState::Saved
    );
}
