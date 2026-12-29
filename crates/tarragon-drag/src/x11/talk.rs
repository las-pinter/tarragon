//! The talk with the window under the pointer.
//!
//! The target answers each position. Until the answer comes, the source may
//! not send the next position or the drop.

/// The state of the talk with one target. `P` is a position message.
#[derive(Debug)]
pub(super) struct Talk<P> {
    waiting: bool,
    /// The newest position that was held back.
    next: Option<P>,
    accepted: bool,
}

impl<P> Talk<P> {
    pub(super) fn new() -> Self {
        Self {
            waiting: false,
            next: None,
            accepted: false,
        }
    }

    /// The pointer has moved. Returns the position to send now.
    pub(super) fn moved(&mut self, position: P) -> Option<P> {
        if self.waiting {
            self.next = Some(position);
            return None;
        }
        self.waiting = true;
        Some(position)
    }

    /// The target has answered. Returns the position to send now.
    pub(super) fn answered(&mut self, accepted: bool) -> Option<P> {
        self.accepted = accepted;
        let next = self.next.take();
        self.waiting = next.is_some();
        next
    }

    /// Whether the target takes a drop at the last position. `None` until it
    /// has answered that position.
    pub(super) fn verdict(&self) -> Option<bool> {
        (!self.waiting).then_some(self.accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_position_follows_an_answer() {
        let mut talk = Talk::new();
        assert_eq!(talk.moved(1), Some(1));
        assert_eq!(talk.moved(2), None);
        assert_eq!(talk.moved(3), None);
        assert_eq!(talk.answered(true), Some(3));
        assert_eq!(talk.answered(true), None);
        assert_eq!(talk.moved(4), Some(4));
    }

    #[test]
    fn the_verdict_waits_for_the_answer_to_the_last_position() {
        let mut talk = Talk::new();
        talk.moved(1);
        talk.moved(2);
        assert_eq!(talk.verdict(), None);
        talk.answered(true);
        assert_eq!(talk.verdict(), None);
        talk.answered(false);
        assert_eq!(talk.verdict(), Some(false));
    }

    #[test]
    fn a_target_that_never_got_a_position_takes_nothing() {
        assert_eq!(Talk::<()>::new().verdict(), Some(false));
    }
}
