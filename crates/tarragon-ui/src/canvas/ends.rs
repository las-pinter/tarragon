//! The end-point drag of an arrow or a line: a press on either end of the
//! single selected, unlocked one moves that end, the board paints the live
//! line, and the release reports the new ends as one change.

use super::{CanvasDrawingRow, CanvasEvent, CanvasView};

/// The radius of an end handle, in points.
pub(super) const END_RADIUS: f32 = 5.0;
/// How near an end a press must be to grab it, in points.
const END_HIT: f32 = 8.0;

/// Which end of the line a drag moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The tail.
    From,
    /// The head.
    To,
}

/// An end-point drag in progress.
#[derive(Clone)]
pub(super) struct EndDrag {
    end: End,
    /// The scene point the drag began at.
    anchor: [f32; 2],
    /// The ends the drag started from.
    start: ([f32; 2], [f32; 2]),
    /// The line as the drag has it now.
    pub(super) row: CanvasDrawingRow,
}

impl EndDrag {
    /// The line with the dragged end moved to follow the pointer at `point`.
    fn follow(&mut self, point: [f32; 2]) {
        let delta = [point[0] - self.anchor[0], point[1] - self.anchor[1]];
        let shift = |end: [f32; 2]| [end[0] + delta[0], end[1] + delta[1]];
        let (from, to) = self.start;
        let (from, to) = match self.end {
            End::From => (shift(from), to),
            End::To => (from, shift(to)),
        };
        self.row = self.row.with_ends(from, to);
    }
}

impl CanvasView {
    /// The single selected arrow or line when it is unlocked, so its ends
    /// can move.
    pub(super) fn single_line(&self) -> Option<&CanvasDrawingRow> {
        if self.selection.len() != 1 {
            return None;
        }
        let row = self
            .drawings
            .iter()
            .find(|row| self.selection.contains(&row.item))?;
        (!row.locked && row.ends().is_some()).then_some(row)
    }

    /// The line the board paints for `row`: the live drag when one moves it.
    pub(super) fn live_line<'a>(&'a self, row: &'a CanvasDrawingRow) -> &'a CanvasDrawingRow {
        match &self.end_drag {
            Some(drag) if drag.row.item == row.item => &drag.row,
            _ => row,
        }
    }

    /// Start an end drag when a press at `point` lands on an end of the
    /// single selected line. Returns whether it started.
    pub(super) fn start_end_drag(&mut self, point: [f32; 2]) -> bool {
        let reach = END_HIT / self.zoom.max(f32::EPSILON);
        let Some(row) = self.single_line() else {
            return false;
        };
        let Some((from, to)) = row.ends() else {
            return false;
        };
        let near = |end: [f32; 2]| (end[0] - point[0]).hypot(end[1] - point[1]) <= reach;
        // The head wins when both ends sit under the press.
        let end = if near(to) {
            End::To
        } else if near(from) {
            End::From
        } else {
            return false;
        };
        self.end_drag = Some(EndDrag {
            end,
            anchor: point,
            start: (from, to),
            row: row.clone(),
        });
        true
    }

    /// Move the dragged end to follow the pointer at `point`.
    pub(super) fn follow_end_drag(&mut self, point: [f32; 2]) {
        if let Some(drag) = &mut self.end_drag {
            drag.follow(point);
        }
    }

    /// Finish the end drag at `point`, if one runs: report the new ends when
    /// they moved, and keep the row there until the app republishes it.
    pub(super) fn finish_end_drag(&mut self, point: Option<[f32; 2]>) {
        let Some(mut drag) = self.end_drag.take() else {
            return;
        };
        let Some(point) = point else {
            return;
        };
        drag.follow(point);
        let Some((from, to)) = drag.row.ends() else {
            return;
        };
        if (from, to) == drag.start {
            return;
        }
        if let Some(row) = self
            .drawings
            .iter_mut()
            .find(|row| row.item == drag.row.item)
        {
            *row = drag.row.clone();
        }
        self.events.push(CanvasEvent::SetEnds {
            item: drag.row.item,
            from,
            to,
        });
    }
}
