//! Hands the files to a target that asks for them.

use x11rb::errors::ConnectionError;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, EventMask, PropMode, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, Timestamp,
};
use x11rb::wrapper::ConnectionExt as _;

use super::{Drag, Source};

impl Source {
    /// Answers a target that asks for the files. It cannot ask to delete them.
    pub(super) fn send_files(
        &self,
        request: &SelectionRequestEvent,
    ) -> Result<(), ConnectionError> {
        // Very old clients leave the property out and mean the target name.
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let list = self.requested(request.time).map(|drag| &drag.list);
        let sent = match list {
            Some(list) if request.target == self.atoms.URI_LIST => {
                let written = self.conn.change_property8(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    self.atoms.URI_LIST,
                    list.as_bytes(),
                );
                match written {
                    Ok(_) => true,
                    Err(ConnectionError::MaximumRequestLengthExceeded) => {
                        tracing::warn!("too many files for one drag on this X server");
                        false
                    }
                    Err(error) => return Err(error),
                }
            }
            Some(_) if request.target == self.atoms.TARGETS => {
                self.conn.change_property32(
                    PropMode::REPLACE,
                    request.requestor,
                    property,
                    AtomEnum::ATOM,
                    &[self.atoms.TARGETS, self.atoms.URI_LIST],
                )?;
                true
            }
            _ => false,
        };
        let answer = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: request.requestor,
            selection: request.selection,
            target: request.target,
            property: if sent { property } else { x11rb::NONE },
        };
        self.conn
            .send_event(false, request.requestor, EventMask::NO_EVENT, answer)?;
        Ok(())
    }

    /// Finds the drag that a request means. A request without a known time is
    /// clear only when there is one drag and no newer one has ended: the files
    /// of another drag would be wrong, and a move would even take them away.
    fn requested(&self, time: Timestamp) -> Option<&Drag> {
        let drags = || self.running.iter().chain(&self.dropped);
        drags().find(|drag| drag.time == time).or_else(|| {
            let mut all = drags();
            all.next()
                .filter(|drag| all.next().is_none() && self.owner == Some(drag.window))
        })
    }
}
