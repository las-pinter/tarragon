//! Parse limits: the full-tier cap, the deadline, and the parse options.
//!
//! The default full-tier render cap is [`FULL_TIER_MAX_EDGE`] pixels; a
//! [`ParseOptions::edge_cap`] carries the cap a caller asks for.
//! The whole render has a [`PARSE_DEADLINE_SECS`] second deadline. A deadline
//! that is already expired returns [`PsdError::Timeout`] before any pixel
//! work. A cancel flag stops the work early with [`PsdError::Cancelled`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::error::PsdError;

/// The default full-tier long-edge cap in pixels.
///
/// A [`ParseOptions::edge_cap`] carries the cap a caller asks for.
pub const FULL_TIER_MAX_EDGE: u32 = 8192;

/// The whole-parse budget in seconds.
pub const PARSE_DEADLINE_SECS: u64 = 120;

/// The Adobe PSD and PSB dimension limit in pixels.
pub const MAX_DIMENSION: u32 = 300_000;

/// The deepest group nesting the compositor accepts.
///
/// The tree build and the compositor walk recurse once per level, so the cap
/// keeps the stack use fixed whatever the file declares.
pub const MAX_GROUP_DEPTH: usize = 32;

/// The memory budget of one composite call, in bytes.
///
/// The estimate is [`COMPOSITE_BASE_BYTES_PER_PIXEL`] plus
/// [`GROUP_BYTES_PER_PIXEL_LEVEL`] for each group level, plus the effects
/// terms when any layer or group has effects, times the working pixels. Nested
/// nodes with effects pad the working size again. A call above the budget
/// returns [`PsdError::OverBudget`] before it allocates. The budget keeps one
/// render from exhausting the machine.
pub const MAX_COMPOSITE_BYTES: u64 = 1 << 30;

/// The bytes per pixel that one group nesting level holds.
///
/// A level holds up to ten `f32` planes: the backdrop color (three) and alpha,
/// the running color (three) and alpha, the coverage, and the group alpha. A
/// group with effects builds those as one fresh state, which is the largest
/// case.
pub const GROUP_BYTES_PER_PIXEL_LEVEL: u64 = 40;

/// The bytes per pixel that every render holds, with or without groups.
///
/// One painted layer holds six `f32` planes (24 bytes) and the output region
/// holds four (16 bytes). The remaining 16 bytes allow for temporary copies.
pub const COMPOSITE_BASE_BYTES_PER_PIXEL: u64 = 56;

/// The bytes per padded pixel that the effects path holds beyond the base.
///
/// One layer with effects holds, at the padded size: the layer read (12), the
/// layer paint (24), the effect shape (4), up to sixteen transient `f32`
/// planes while one effect map is built (64), and a copy of the running state
/// with the stack planes (48). That is 152 bytes, rounded up to 160.
///
/// To check this term and [`EFFECT_PAINT_BYTES_PER_PIXEL`] against a measured
/// peak, run one `composite_region` call per fresh process under
/// `cargo nextest run --release` and read `VmHWM` from `/proc/self/status`
/// before and after (the `peak_resident_bytes` test helper does this). Use a
/// 3000 px canvas, one opaque layer covering it, and a 1500 px viewport, in
/// two documents: a group around the layer, and the same group and layer
/// each with a drop shadow. The effects bytes per pixel are at most the
/// effects run's peak over its padded pixels, minus the plain run's increase
/// over its pixels. That value covers this term and one paint together, so
/// the two are checked as one sum: lower them only when the value plus 25
/// percent, rounded up to a multiple of 8, is below that sum. The
/// `psd_rss_bench` example measures a whole scan and cannot give this value.
pub const EFFECTS_BYTES_PER_PIXEL: u64 = 160;

/// The bytes per padded pixel that each held paint takes.
///
/// Every exterior paint stays alive until the layer composites: three `f32`
/// color planes and one coverage plane. A node holds the paints of its drop
/// shadows, outer glows, outside strokes, and bevels (two each); interior
/// effects hold none.
pub const EFFECT_PAINT_BYTES_PER_PIXEL: u64 = 16;

/// The most channels a layer record may declare.
pub const MAX_LAYER_CHANNELS: usize = 64;

/// The most channels the format allows in the file header.
pub const MAX_HEADER_CHANNELS: usize = 56;

/// The most color stops, and the most opacity stops, read from a gradient.
///
/// A gradient is sampled once per pixel by a walk over its stops, so a file
/// with a huge stop list must not make every pixel slow. Later stops are
/// dropped.
pub const MAX_GRADIENT_STOPS: usize = 256;

/// The most points read from an effect contour. A contour is sampled per
/// pixel, like a gradient; later points are dropped.
pub const MAX_CONTOUR_POINTS: usize = 256;

/// The most instances of one effect kind read from a layer, such as the drop
/// shadows of one layer. Every instance paints the whole layer; later ones are
/// dropped.
pub const MAX_EFFECT_INSTANCES: usize = 32;

/// A cooperative parse deadline.
///
/// The reader checks the deadline per row, per channel, and per effect pass. A
/// live wall clock is intentional, because the work runs on a worker thread.
#[derive(Debug, Clone, Copy)]
pub struct Deadline {
    /// The instant the parse must stop, or `None` when the limit is too large
    /// to represent and so never expires.
    end: Option<Instant>,
}

impl Deadline {
    /// Build a deadline that expires after `limit`.
    #[must_use]
    pub fn after(limit: Duration) -> Self {
        Self {
            end: Instant::now().checked_add(limit),
        }
    }

    /// Build a deadline that expires at `end`.
    #[must_use]
    pub const fn at(end: Instant) -> Self {
        Self { end: Some(end) }
    }

    /// Return true when the deadline has passed.
    #[must_use]
    pub fn expired(&self) -> bool {
        self.end.is_some_and(|end| Instant::now() >= end)
    }
}

/// The options for a parse or a region read.
#[derive(Debug, Clone)]
pub struct ParseOptions {
    /// The cooperative deadline. `None` means no deadline.
    pub deadline: Option<Deadline>,
    /// The cooperative cancel flag. `None` means the work cannot be cancelled.
    pub cancel: Option<Arc<AtomicBool>>,
    /// The most pixels on the longest edge of one output region.
    pub edge_cap: u32,
}

impl ParseOptions {
    /// Options with no deadline.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            deadline: None,
            cancel: None,
            edge_cap: FULL_TIER_MAX_EDGE,
        }
    }

    /// Options with a deadline `seconds` from now.
    #[must_use]
    pub fn in_seconds(seconds: u64) -> Self {
        Self {
            deadline: Some(Deadline::after(Duration::from_secs(seconds))),
            cancel: None,
            edge_cap: FULL_TIER_MAX_EDGE,
        }
    }

    /// Options with an explicit deadline.
    #[must_use]
    pub const fn with_deadline(deadline: Deadline) -> Self {
        Self {
            deadline: Some(deadline),
            cancel: None,
            edge_cap: FULL_TIER_MAX_EDGE,
        }
    }

    /// Return these options with a cancel flag. Setting the flag stops the work
    /// at the next check.
    #[must_use]
    pub fn with_cancel(mut self, cancel: Arc<AtomicBool>) -> Self {
        self.cancel = Some(cancel);
        self
    }

    /// Return these options with `edge_cap` as the longest-edge cap. A cap of
    /// zero is treated as one, because no output can hold no pixels.
    #[must_use]
    pub const fn with_edge_cap(mut self, edge_cap: u32) -> Self {
        self.edge_cap = if edge_cap == 0 { 1 } else { edge_cap };
        self
    }

    /// Return an error when the work was cancelled or the deadline has passed.
    ///
    /// # Errors
    ///
    /// Returns [`PsdError::Cancelled`] when the cancel flag is set. Returns
    /// [`PsdError::Timeout`] when the deadline has passed.
    pub fn check(&self) -> Result<(), PsdError> {
        if self
            .cancel
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
        {
            return Err(PsdError::Cancelled);
        }
        match self.deadline {
            Some(deadline) if deadline.expired() => Err(PsdError::Timeout),
            _ => Ok(()),
        }
    }
}

impl Default for ParseOptions {
    /// The default options use the 120 s deadline.
    fn default() -> Self {
        Self::in_seconds(PARSE_DEADLINE_SECS)
    }
}

/// Clamp a canvas to `edge_cap`. The long edge never exceeds the cap, and a
/// cap of zero is treated as one.
#[must_use]
pub fn full_tier_size(width: u32, height: u32, edge_cap: u32) -> (u32, u32) {
    let edge_cap = edge_cap.max(1);
    let long = width.max(height);
    if long <= edge_cap {
        return (width, height);
    }
    let cap = u64::from(edge_cap);
    let scale = |value: u32| {
        let scaled = u64::from(value) * cap / u64::from(long);
        u32::try_from(scaled).unwrap_or(edge_cap).max(1)
    };
    (scale(width), scale(height))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::{Deadline, FULL_TIER_MAX_EDGE, ParseOptions, full_tier_size};
    use crate::error::PsdError;

    #[test]
    fn a_small_canvas_keeps_its_size() {
        assert_eq!(full_tier_size(640, 480, FULL_TIER_MAX_EDGE), (640, 480));
        assert_eq!(full_tier_size(8192, 100, FULL_TIER_MAX_EDGE), (8192, 100));
    }

    #[test]
    fn a_large_canvas_is_capped_on_the_long_edge() {
        assert_eq!(full_tier_size(9000, 9000, FULL_TIER_MAX_EDGE), (8192, 8192));
        assert_eq!(
            full_tier_size(16000, 8000, FULL_TIER_MAX_EDGE),
            (8192, 4096)
        );
        assert_eq!(
            full_tier_size(8000, 16000, FULL_TIER_MAX_EDGE),
            (4096, 8192)
        );
    }

    #[test]
    fn a_lowered_cap_caps_the_canvas() {
        assert_eq!(full_tier_size(4000, 2000, 2048), (2048, 1024));
        assert_eq!(full_tier_size(1000, 800, 2048), (1000, 800));
    }

    #[test]
    fn a_zero_cap_is_treated_as_one() {
        assert_eq!(ParseOptions::none().with_edge_cap(0).edge_cap, 1);
        assert_eq!(full_tier_size(10, 5, 0), (1, 1));
    }

    #[test]
    fn the_default_options_use_the_cap_constant() {
        assert_eq!(FULL_TIER_MAX_EDGE, 8192);
        let options = ParseOptions::default();
        assert!(options.deadline.is_some());
        assert_eq!(options.edge_cap, FULL_TIER_MAX_EDGE);
        assert_eq!(options.with_edge_cap(2048).edge_cap, 2048);
    }

    #[test]
    fn an_expired_deadline_is_a_typed_timeout() {
        let expired =
            ParseOptions::with_deadline(super::Deadline::after(std::time::Duration::from_secs(0)));
        assert!(matches!(expired.check(), Err(PsdError::Timeout)));
        assert!(ParseOptions::none().check().is_ok());
    }

    #[test]
    fn a_set_cancel_flag_is_a_typed_cancel() {
        let flag = Arc::new(AtomicBool::new(false));
        let options = ParseOptions::none().with_cancel(Arc::clone(&flag));
        assert!(options.check().is_ok());
        flag.store(true, Ordering::Relaxed);
        assert!(matches!(options.check(), Err(PsdError::Cancelled)));
    }

    #[test]
    fn a_deadline_too_far_away_never_expires() {
        let deadline = Deadline::after(Duration::from_secs(u64::MAX));
        assert!(!deadline.expired());
        assert!(ParseOptions::in_seconds(u64::MAX).check().is_ok());
    }
}
