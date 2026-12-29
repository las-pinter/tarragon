//! Finds the window that takes a drop.

use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, Window};

use super::{Source, VERSION, known};

/// Older targets do not know the messages in the form used here.
const OLDEST_VERSION: u32 = 3;

/// A window that takes drops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Target {
    pub(super) window: Window,
    /// Gets the messages. A window can name another one for this.
    pub(super) receiver: Window,
    pub(super) version: u32,
}

impl Source {
    /// Finds the topmost window at a place that takes drops.
    pub(super) fn target_at(&self, x: i16, y: i16) -> Result<Option<Target>, ReplyOrIdError> {
        let mut parent = self.root;
        loop {
            let reply = self.conn.translate_coordinates(self.root, parent, x, y)?;
            // The window may have closed in the meantime.
            let child = known(reply.reply())?.map_or(x11rb::NONE, |reply| reply.child);
            if child == self.own {
                return Ok(None);
            }
            if child == x11rb::NONE {
                // The desktop can take drops too, but not for a window that
                // covers it: the files would go where nobody dropped them.
                return if parent == self.root {
                    self.takes_drops(self.root)
                } else {
                    Ok(None)
                };
            }
            if let Some(target) = self.takes_drops(child)? {
                return Ok(Some(target));
            }
            parent = child;
        }
    }

    fn takes_drops(&self, window: Window) -> Result<Option<Target>, ReplyOrIdError> {
        let proxy = |window| self.property(window, self.atoms.XdndProxy, AtomEnum::WINDOW);
        let receiver = match proxy(window)? {
            // A proxy names itself. Otherwise the property is a leftover.
            Some(receiver) if proxy(receiver)? == Some(receiver) => receiver,
            _ => window,
        };
        let version = self.property(receiver, self.atoms.XdndAware, AtomEnum::ATOM)?;
        Ok(version
            .filter(|&version| version >= OLDEST_VERSION)
            .map(|version| Target {
                window,
                receiver,
                version: version.min(VERSION),
            }))
    }

    /// The first number of a property.
    fn property(
        &self,
        window: Window,
        name: Atom,
        kind: AtomEnum,
    ) -> Result<Option<u32>, ReplyOrIdError> {
        let reply = self
            .conn
            .get_property(false, window, name, kind, 0, 1)?
            .reply();
        Ok(known(reply)?.and_then(|reply| reply.value32()?.next()))
    }
}
