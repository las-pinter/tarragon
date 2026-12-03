//! The drawing tool tests of the Canvases view.

use egui::{Event, Key, Modifiers, Pos2, pos2};

use tarragon_canvas::ItemKind;

use crate::canvas::{CanvasDrawingRow, CanvasView, DrawingKind, Tool};

use super::{CanvasEvent, draw, press, primary, screen_of};

/// Draw a frame with `key` pressed, then release it.
fn key_frame(ctx: &egui::Context, view: &mut CanvasView, key: Key) -> Vec<CanvasEvent> {
    draw(ctx, view, vec![press(key, Modifiers::NONE)]);
    let events = view.take_events();
    draw(
        ctx,
        view,
        vec![Event::Key {
            key,
            physical_key: Some(key),
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    events
}

/// Press the primary button at a scene point and return the screen point.
fn press_at(ctx: &egui::Context, view: &mut CanvasView, scene: [f32; 2]) -> Pos2 {
    let at = screen_of(view, scene);
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    at
}

/// Move the pointer to a scene point while the button stays down.
fn drag_to(ctx: &egui::Context, view: &mut CanvasView, scene: [f32; 2]) {
    let at = screen_of(view, scene);
    draw(ctx, view, vec![Event::PointerMoved(at)]);
}

/// Release the primary button at a scene point.
fn release_at(ctx: &egui::Context, view: &mut CanvasView, scene: [f32; 2]) {
    let at = screen_of(view, scene);
    draw(
        ctx,
        view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );
}

/// Whether two scene points match within a hundredth of a point.
fn close(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
}

/// The single `AddDrawing` event a drag raised.
fn added(events: Vec<CanvasEvent>) -> (ItemKind, [f32; 2], [f32; 2]) {
    events
        .into_iter()
        .find_map(|event| match event {
            CanvasEvent::AddDrawing { kind, at, size } => Some((kind, at, size)),
            _ => None,
        })
        .expect("a drawing commit")
}

#[test]
fn the_drawing_tool_keys_switch_the_tool() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    for (key, tool) in [
        (Key::H, Tool::Pan),
        (Key::P, Tool::Pen),
        (Key::A, Tool::Arrow),
        (Key::L, Tool::Line),
        (Key::R, Tool::Rect),
        (Key::E, Tool::Eraser),
        (Key::V, Tool::Select),
    ] {
        key_frame(&ctx, &mut view, key);
        assert_eq!(view.tool(), tool);
    }
}

#[test]
fn a_pen_drag_stores_a_smoothed_stroke() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::P);
    press_at(&ctx, &mut view, [0.0, 0.0]);
    drag_to(&ctx, &mut view, [40.0, 0.0]);
    drag_to(&ctx, &mut view, [80.0, 40.0]);
    drag_to(&ctx, &mut view, [120.0, 40.0]);
    release_at(&ctx, &mut view, [160.0, 0.0]);
    let (kind, at, size) = added(view.take_events());
    let ItemKind::Stroke { ink, width, points } = kind else {
        panic!("a stroke");
    };
    assert_eq!(ink.rgba, [0xe0, 0x65, 0x40, 0xff]);
    assert_eq!(width, 2.0);
    assert_eq!(points.len(), 10, "one Chaikin pass over five points");
    assert!(close(points[0], [0.0, 0.0]), "the first end stays");
    assert!(close(points[9], [160.0, 0.0]), "the last end stays");
    assert!(close(at, [0.0, 0.0]));
    assert!(close(size, [160.0, 40.0]));
}

#[test]
fn an_arrow_drag_stores_its_ends() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::A);
    press_at(&ctx, &mut view, [10.0, 20.0]);
    drag_to(&ctx, &mut view, [110.0, 70.0]);
    release_at(&ctx, &mut view, [110.0, 70.0]);
    let (kind, at, size) = added(view.take_events());
    let ItemKind::Arrow {
        from,
        to,
        width,
        ink,
    } = kind
    else {
        panic!("an arrow");
    };
    assert!(close(from, [10.0, 20.0]));
    assert!(close(to, [110.0, 70.0]));
    assert_eq!(width, 2.0);
    assert_eq!(ink.rgba, [0xe0, 0x65, 0x40, 0xff]);
    assert!(close(at, [10.0, 20.0]));
    assert!(close(size, [100.0, 50.0]));
}

#[test]
fn a_line_drag_stores_its_ends() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::L);
    press_at(&ctx, &mut view, [10.0, 20.0]);
    drag_to(&ctx, &mut view, [110.0, 70.0]);
    release_at(&ctx, &mut view, [110.0, 70.0]);
    let (kind, at, size) = added(view.take_events());
    let ItemKind::Line {
        from,
        to,
        width,
        ink,
    } = kind
    else {
        panic!("a line");
    };
    assert!(close(from, [10.0, 20.0]));
    assert!(close(to, [110.0, 70.0]));
    assert_eq!(width, 2.0);
    assert_eq!(ink.rgba, [0xe0, 0x65, 0x40, 0xff]);
    assert!(close(at, [10.0, 20.0]));
    assert!(close(size, [100.0, 50.0]));
}

/// The centre of the first circle painted in the `fill` colour, comparing the
/// colour channels only, because a new area fades into place.
fn circle_center(shapes: &[egui::epaint::ClippedShape], fill: egui::Color32) -> Option<Pos2> {
    fn collect(shape: &egui::epaint::Shape, fill: egui::Color32, out: &mut Option<Pos2>) {
        match shape {
            egui::epaint::Shape::Circle(circle)
                if (circle.fill.r(), circle.fill.g(), circle.fill.b())
                    == (fill.r(), fill.g(), fill.b()) =>
            {
                *out = Some(circle.center);
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    collect(shape, fill, out);
                }
            }
            _ => {}
        }
    }
    let mut out = None;
    for clipped in shapes {
        collect(&clipped.shape, fill, &mut out);
    }
    out
}

#[test]
fn the_ink_choice_reaches_a_stroke() {
    let ctx = crate::test_support::context();
    // No fade-in, so the swatch colours match exactly.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::P);
    draw(&ctx, &mut view, Vec::new());
    let shapes = draw(&ctx, &mut view, Vec::new());
    let amber = egui::Color32::from_rgb(0xfa, 0xc7, 0x75);
    let at = circle_center(&shapes, amber).expect("the amber swatch paints");
    draw(&ctx, &mut view, crate::test_support::click(at));

    press_at(&ctx, &mut view, [0.0, 0.0]);
    drag_to(&ctx, &mut view, [60.0, 0.0]);
    release_at(&ctx, &mut view, [60.0, 0.0]);
    let (kind, ..) = added(view.take_events());
    assert!(
        matches!(kind, ItemKind::Stroke { ink, .. } if ink.rgba == [0xfa, 0xc7, 0x75, 0xff]),
        "the amber ink reaches the stroke: {kind:?}"
    );
}

#[test]
fn a_line_drag_paints_a_preview() {
    fn preview(shapes: &[egui::epaint::ClippedShape], ink: egui::Color32) -> bool {
        fn walk(shape: &egui::epaint::Shape, ink: egui::Color32) -> bool {
            match shape {
                egui::epaint::Shape::LineSegment { stroke, .. } => stroke.color == ink,
                egui::epaint::Shape::Vec(shapes) => shapes.iter().any(|s| walk(s, ink)),
                _ => false,
            }
        }
        shapes.iter().any(|clipped| walk(&clipped.shape, ink))
    }
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::L);
    press_at(&ctx, &mut view, [10.0, 20.0]);
    drag_to(&ctx, &mut view, [110.0, 70.0]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    assert!(
        preview(&shapes, egui::Color32::from_rgb(0xe0, 0x65, 0x40)),
        "the line shows while it is dragged"
    );
}

#[test]
fn a_rect_drag_stores_the_rectangle() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::R);
    press_at(&ctx, &mut view, [20.0, 30.0]);
    drag_to(&ctx, &mut view, [140.0, 90.0]);
    release_at(&ctx, &mut view, [140.0, 90.0]);
    let (kind, at, size) = added(view.take_events());
    let ItemKind::Rect { width, ink } = kind else {
        panic!("a rectangle");
    };
    assert_eq!(width, 2.0);
    assert_eq!(ink.rgba, [0xe0, 0x65, 0x40, 0xff]);
    assert!(close(at, [20.0, 30.0]));
    assert!(close(size, [120.0, 60.0]));
}

#[test]
fn a_tiny_shape_drag_stores_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::R);
    press_at(&ctx, &mut view, [20.0, 30.0]);
    release_at(&ctx, &mut view, [20.5, 30.5]);
    assert_eq!(view.take_events(), Vec::new(), "a click draws nothing");
}

fn stroke_row(item: usize, points: Vec<[f32; 2]>) -> CanvasDrawingRow {
    CanvasDrawingRow {
        item,
        kind: DrawingKind::Stroke {
            ink: egui::Color32::WHITE,
            width: 2.0,
            points,
        },
        locked: false,
    }
}

#[test]
fn the_eraser_removes_the_topmost_drawing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    view.set_drawings(vec![
        stroke_row(3, vec![[0.0, 0.0], [100.0, 0.0]]),
        CanvasDrawingRow {
            item: 5,
            kind: DrawingKind::Arrow {
                ink: egui::Color32::WHITE,
                width: 2.0,
                from: [50.0, -50.0],
                to: [50.0, 50.0],
            },
            locked: false,
        },
    ]);
    key_frame(&ctx, &mut view, Key::E);
    let at = screen_of(&view, [50.0, 0.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    assert_eq!(
        view.take_events(),
        vec![CanvasEvent::Erase { item: 5 }],
        "the topmost drawing under the pointer"
    );

    let far = screen_of(&view, [500.0, 500.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(far),
            primary(far, true, Modifiers::NONE),
        ],
    );
    assert_eq!(view.take_events(), Vec::new(), "empty board erases nothing");
}

#[test]
fn a_release_outside_the_board_finishes_the_drag() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::P);
    press_at(&ctx, &mut view, [0.0, 0.0]);
    drag_to(&ctx, &mut view, [60.0, 0.0]);
    // The pointer leaves the board for the side panel, and the button comes
    // up there.
    let out = Pos2::new(100.0, 450.0);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(out),
            primary(out, false, Modifiers::NONE),
        ],
    );
    let (kind, ..) = added(view.take_events());
    assert!(
        matches!(kind, ItemKind::Stroke { .. }),
        "the stroke still lands"
    );
    assert!(view.drawing.is_none(), "no drag is left behind");

    key_frame(&ctx, &mut view, Key::R);
    press_at(&ctx, &mut view, [0.0, 0.0]);
    drag_to(&ctx, &mut view, [80.0, 50.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(out),
            primary(out, false, Modifiers::NONE),
        ],
    );
    let (kind, ..) = added(view.take_events());
    assert!(
        matches!(kind, ItemKind::Rect { .. }),
        "the rectangle still lands"
    );
}

#[test]
fn the_eraser_tolerance_is_a_screen_distance() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    view.set_drawings(vec![stroke_row(0, vec![[0.0, 0.0], [100.0, 0.0]])]);
    let area = view.board_area;
    view.zoom_to(4.0, area);
    draw(&ctx, &mut view, Vec::new());
    assert_eq!(view.zoom, 4.0);
    key_frame(&ctx, &mut view, Key::E);

    // Five scene points above the stroke is twenty screen points at 400 %.
    let far = screen_of(&view, [50.0, 5.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(far),
            primary(far, true, Modifiers::NONE),
        ],
    );
    assert_eq!(
        view.take_events(),
        Vec::new(),
        "twenty screen points are out of the eraser's reach"
    );

    // One scene point above is four screen points.
    let near = screen_of(&view, [50.0, 1.0]);
    draw(
        &ctx,
        &mut view,
        vec![
            Event::PointerMoved(near),
            primary(near, true, Modifiers::NONE),
        ],
    );
    assert_eq!(
        view.take_events(),
        vec![CanvasEvent::Erase { item: 0 }],
        "the eraser reaches within its screen tolerance"
    );
}

#[test]
fn a_space_press_draws_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::P);
    draw(&ctx, &mut view, vec![press(Key::Space, Modifiers::NONE)]);
    let at = screen_of(&view, [0.0, 0.0]);
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, true, Modifiers::NONE)],
    );
    draw(
        &ctx,
        &mut view,
        vec![Event::PointerMoved(at), primary(at, false, Modifiers::NONE)],
    );
    assert_eq!(view.take_events(), Vec::new(), "Space pans; it never draws");
}

#[test]
fn the_width_choice_reaches_a_stroke() {
    let ctx = crate::test_support::context();
    // No fade-in, so the choices paint from the second frame.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut view = super::open_view();
    draw(&ctx, &mut view, Vec::new());
    key_frame(&ctx, &mut view, Key::P);
    draw(&ctx, &mut view, Vec::new());
    let thick = super::text_rect(&ctx, &mut view, "Thick").center();
    draw(&ctx, &mut view, crate::test_support::click(thick));
    press_at(&ctx, &mut view, [0.0, 0.0]);
    drag_to(&ctx, &mut view, [60.0, 0.0]);
    release_at(&ctx, &mut view, [60.0, 0.0]);
    let (kind, ..) = added(view.take_events());
    assert!(
        matches!(kind, ItemKind::Stroke { width: 4.0, .. }),
        "the thick width reaches the stroke: {kind:?}"
    );
}

#[test]
fn a_short_arrow_frame_reaches_its_barbs() {
    let width = 4.0;
    let from = [0.0, 0.0];
    let to = [5.0, 0.0];
    let row = CanvasDrawingRow {
        item: 0,
        kind: DrawingKind::Arrow {
            ink: egui::Color32::WHITE,
            width,
            from,
            to,
        },
        locked: false,
    };
    let frame = row.frame();
    // The head the painter draws: 16 points back from the tip, turned by
    // 0.45 radians to each side.
    let head_length = (width * 4.0_f32).max(10.0);
    let tip = |turn: f32| {
        let (sin, cos) = turn.sin_cos();
        pos2(to[0] - head_length * cos, to[1] - head_length * sin)
    };
    assert!(
        frame.contains(tip(0.45)),
        "the left barb ({:?}) lies inside the frame {frame:?}",
        tip(0.45)
    );
    assert!(
        frame.contains(tip(-0.45)),
        "the right barb ({:?}) lies inside the frame {frame:?}",
        tip(-0.45)
    );
}

#[test]
fn an_off_screen_stroke_paints_nothing() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    // One frame settles the visible scene around the test board.
    draw(&ctx, &mut view, Vec::new());
    view.set_drawings(vec![stroke_row(
        0,
        vec![[100_000.0, 100_000.0], [100_100.0, 100_050.0]],
    )]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let painted_path = shapes.iter().any(|clipped| {
        matches!(
            &clipped.shape,
            egui::epaint::Shape::Path(path)
                if path.stroke.color
                    == egui::epaint::ColorMode::Solid(egui::Color32::WHITE)
        )
    });
    assert!(
        !painted_path,
        "a stroke outside the visible scene paints nothing"
    );
}

#[test]
fn a_stroke_row_paints_its_path() {
    let ctx = crate::test_support::context();
    let mut view = super::open_view();
    view.set_drawings(vec![stroke_row(0, vec![[0.0, 0.0], [50.0, 20.0]])]);
    let shapes = draw(&ctx, &mut view, Vec::new());
    let painted_path = shapes.iter().any(|clipped| {
        matches!(
            &clipped.shape,
            egui::epaint::Shape::Path(path)
                if path.stroke.color
                    == egui::epaint::ColorMode::Solid(egui::Color32::WHITE)
        )
    });
    assert!(painted_path, "the stroke paints a path");
}
