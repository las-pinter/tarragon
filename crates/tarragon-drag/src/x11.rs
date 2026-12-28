//! The X11 drag source. It speaks version 5 of the XDND protocol.
//!
//! winit's connection keeps the pointer while the button is down, so no other
//! client gets pointer events then. This source has its own connection and asks
//! the server for the pointer and the Escape key during a drag.

mod files;
mod picture;
mod talk;
mod target;
#[cfg(test)]
mod tests;

use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use x11rb::connection::Connection as _;
use x11rb::errors::{ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, KeyButMask,
    PropMode, Timestamp, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::worker::{Command, Inbox, Worker};
use crate::{DragError, DragEvent, DragId, DragImage, DropAction, OnEvent, setup};
use picture::{Alpha, Picture};
use talk::Talk;
use target::Target;

/// The protocol version of this source.
const VERSION: u32 = 5;
/// The time between two looks at the pointer during a drag.
const TICK: Duration = Duration::from_millis(10);
/// The time a target gets to answer after the button went up.
const ANSWER_LIMIT: Duration = Duration::from_secs(2);
/// The time a target gets to read the files. It may show a menu first.
const READ_LIMIT: Duration = Duration::from_mins(10);
/// The time between two looks at `READ_LIMIT`.
const READ_TICK: Duration = Duration::from_secs(5);
const ESCAPE: u32 = 0xff1b;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        TARGETS,
        URI_LIST: b"text/uri-list",
        XdndActionCopy,
        XdndActionLink,
        XdndActionList,
        XdndActionMove,
        XdndAware,
        XdndDrop,
        XdndEnter,
        XdndFinished,
        XdndLeave,
        XdndPosition,
        XdndProxy,
        XdndSelection,
        XdndStatus,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DND,
    }
}

/// Connects to the server of `window`.
pub(crate) fn guest(window: Window, on_event: OnEvent) -> Result<Worker, DragError> {
    let source = Source::new(window, on_event)?;
    Worker::spawn(move |inbox| run(source, inbox)).map_err(setup)
}

/// Serves drags until the window stops the source or the connection fails.
fn run(mut source: Source, inbox: &Inbox) {
    let error = loop {
        match inbox.take() {
            Some(Command::Start(id, list, image)) => {
                if let Err(error) = source.start(id, list, image.as_ref()) {
                    (source.on_event)(id, DragEvent::Cancelled);
                    break error;
                }
                continue;
            }
            Some(Command::Stop) => {
                if let Err(error) = source.stop() {
                    tracing::warn!("cannot clean up after dragging: {error}");
                }
                return;
            }
            None => {}
        }
        if let Err(error) = source.step().and_then(|()| source.wait(inbox)) {
            break error;
        }
    };
    tracing::warn!("dragging files out has stopped working: {error}");
    // The window still waits for the end of its drags.
    source.cancel_all();
    inbox.refuse(&source.on_event);
}

/// Where the pointer is, and the action that the held keys ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Position {
    x: i16,
    y: i16,
    action: Atom,
}

struct Drag {
    id: DragId,
    /// Names this drag in every message. Each drag has its own window, so an
    /// answer to an older drag cannot be taken for one to this drag.
    window: Window,
    /// The server time of the start. A target repeats it when it asks for the
    /// files.
    time: Timestamp,
    list: String,
    picture: Option<Picture>,
    escape: Vec<u8>,
    position: Option<Position>,
    target: Option<Target>,
    talk: Talk<Position>,
    /// The end of the current wait. Set once the button is up.
    deadline: Option<Instant>,
}

/// What to do with the running drag.
enum Next {
    Keep,
    Drop,
    Cancel,
}

struct Source {
    conn: RustConnection,
    root: Window,
    /// The window that the files come from. It takes no drop of its own files.
    own: Window,
    atoms: Atoms,
    alpha: Option<Alpha>,
    /// The drag that holds the pointer.
    running: Option<Drag>,
    /// Drags whose target may still read the files.
    dropped: Vec<Drag>,
    /// The window of the newest drag. It holds the selection, so it stays after
    /// its drag for as long as the target of an older drop may read.
    owner: Option<Window>,
    on_event: OnEvent,
}

impl Source {
    fn new(own: Window, on_event: OnEvent) -> Result<Self, DragError> {
        let (conn, _) = x11rb::connect(None).map_err(setup)?;
        let geometry = conn.get_geometry(own).map_err(setup)?;
        let root = geometry.reply().map_err(setup)?.root;
        let atoms = Atoms::new(&conn).map_err(setup)?;
        let atoms = atoms.reply().map_err(setup)?;
        let screen = conn.setup().roots.iter().find(|screen| screen.root == root);
        let alpha = match screen {
            Some(screen) => Alpha::new(&conn, screen).map_err(setup)?,
            None => None,
        };
        Ok(Self {
            conn,
            root,
            own,
            atoms,
            alpha,
            running: None,
            dropped: Vec::new(),
            owner: None,
            on_event,
        })
    }

    fn start(
        &mut self,
        id: DragId,
        list: String,
        image: Option<&DragImage>,
    ) -> Result<(), ReplyOrIdError> {
        // A new press means that an older drag without a drop is over.
        if let Some(stale) = self.running.take() {
            self.cancel(stale)?;
        }
        let pointer = self.conn.query_pointer(self.root)?.reply()?;
        if !pointer.mask.contains(KeyButMask::BUTTON1) {
            (self.on_event)(id, DragEvent::NotPressed);
            return Ok(());
        }
        let escape = self.escape_keys()?;
        let window = self.conn.generate_id()?;
        let aux = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        self.conn.create_window(
            0,
            window,
            self.root,
            -1,
            -1,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            x11rb::COPY_FROM_PARENT,
            &aux,
        )?;
        self.offer_actions(window, self.wanted_action(pointer.mask))?;
        let time = self.time_of_change(window)?;
        self.conn
            .set_selection_owner(window, self.atoms.XdndSelection, time)?;
        if let Some(last) = self.owner.replace(window)
            && !self.dropped.iter().any(|drag| drag.window == last)
        {
            self.conn.destroy_window(last)?;
        }
        let picture = image.and_then(|image| self.show(image, (pointer.root_x, pointer.root_y)));
        self.running = Some(Drag {
            id,
            window,
            time,
            list,
            picture,
            escape,
            position: None,
            target: None,
            talk: Talk::new(),
            deadline: None,
        });
        Ok(())
    }

    /// Lists the actions on `window`, the wanted one first. Qt takes the first
    /// one and not the action of the position message.
    fn offer_actions(&self, window: Window, wanted: Atom) -> Result<(), ConnectionError> {
        let mut actions = [
            self.atoms.XdndActionCopy,
            self.atoms.XdndActionMove,
            self.atoms.XdndActionLink,
        ];
        actions.sort_by_key(|&action| action != wanted);
        self.conn.change_property32(
            PropMode::REPLACE,
            window,
            self.atoms.XdndActionList,
            AtomEnum::ATOM,
            &actions,
        )?;
        Ok(())
    }

    /// Waits for the first change of a property of `window` and returns its
    /// server time.
    fn time_of_change(&mut self, window: Window) -> Result<Timestamp, ReplyOrIdError> {
        self.conn.flush()?;
        loop {
            match self.conn.wait_for_event()? {
                Event::PropertyNotify(event) if event.window == window => return Ok(event.time),
                event => self.handle(&event)?,
            }
        }
    }

    /// Without a picture the drag still works.
    fn show(&self, image: &DragImage, pointer: (i16, i16)) -> Option<Picture> {
        let Some(alpha) = &self.alpha else {
            tracing::debug!("this screen cannot show a drag picture");
            return None;
        };
        let picture = Picture::show(&self.conn, &self.atoms, self.root, alpha, image, pointer)
            .inspect_err(|error| tracing::warn!("cannot show the drag picture: {error}"));
        picture.ok()
    }

    /// The key codes of Escape in the current keyboard layout.
    fn escape_keys(&self) -> Result<Vec<u8>, ReplyOrIdError> {
        let setup = self.conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self
            .conn
            .get_keyboard_mapping(first, last - first + 1)?
            .reply()?;
        let width = usize::from(map.keysyms_per_keycode).max(1);
        Ok((first..=last)
            .zip(map.keysyms.chunks(width))
            .filter(|(_, symbols)| symbols.first() == Some(&ESCAPE))
            .map(|(code, _)| code)
            .collect())
    }

    /// Moves every drag on and answers the events that have arrived.
    fn step(&mut self) -> Result<(), ReplyOrIdError> {
        if let Some(mut drag) = self.running.take() {
            match self.follow(&mut drag) {
                Ok(Next::Keep) => self.running = Some(drag),
                Ok(Next::Drop) => self.drop_files(drag)?,
                Ok(Next::Cancel) => self.cancel(drag)?,
                Err(error) => {
                    self.running = Some(drag);
                    return Err(error);
                }
            }
        }
        while let Some(event) = self.conn.poll_for_event()? {
            self.handle(&event)?;
        }
        let now = Instant::now();
        let late = |drag: &Drag| drag.deadline.is_some_and(|deadline| deadline <= now);
        while let Some(index) = self.dropped.iter().position(late) {
            tracing::warn!("the other application never finished the drop");
            let drag = self.dropped.remove(index);
            self.end(drag, DragEvent::Cancelled)?;
        }
        self.conn.flush()?;
        Ok(())
    }

    /// Sleeps until an event, a command, or the next look is due.
    fn wait(&self, inbox: &Inbox) -> Result<(), ReplyOrIdError> {
        let pause = if self.running.is_some() {
            Some(TICK)
        } else if self.dropped.is_empty() {
            None
        } else {
            Some(READ_TICK)
        };
        let pause = pause.and_then(|pause| Timespec::try_from(pause).ok());
        let mut fds = [
            PollFd::new(self.conn.stream(), PollFlags::IN),
            PollFd::from_borrowed_fd(inbox.wake(), PollFlags::IN),
        ];
        match poll(&mut fds, pause.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(ConnectionError::IoError(error.into()).into()),
        }
        if !fds[1].revents().is_empty() {
            inbox.clear_wake().map_err(ConnectionError::IoError)?;
        }
        Ok(())
    }

    /// Looks at the pointer and the keys, and tells the target.
    fn follow(&self, drag: &mut Drag) -> Result<Next, ReplyOrIdError> {
        if drag.deadline.is_none() {
            let pointer = self.conn.query_pointer(self.root)?;
            let keys = self.conn.query_keymap()?;
            let (pointer, keys) = (pointer.reply()?, keys.reply()?.keys);
            if drag.escape.iter().any(|&code| is_down(&keys, code)) {
                return Ok(Next::Cancel);
            }
            let position = Position {
                x: pointer.root_x,
                y: pointer.root_y,
                action: self.wanted_action(pointer.mask),
            };
            if drag.position != Some(position) {
                if drag.position.map(|last| last.action) != Some(position.action) {
                    self.offer_actions(drag.window, position.action)?;
                }
                drag.position = Some(position);
                self.move_to(drag, position)?;
            }
            if pointer.mask.contains(KeyButMask::BUTTON1) {
                return Ok(Next::Keep);
            }
            drag.deadline = Some(Instant::now() + ANSWER_LIMIT);
            if let Some(picture) = drag.picture.take() {
                picture.remove(&self.conn)?;
            }
        }
        Ok(match drag.talk.verdict() {
            Some(true) => Next::Drop,
            Some(false) => Next::Cancel,
            None if drag.deadline.is_some_and(|end| end <= Instant::now()) => Next::Cancel,
            None => Next::Keep,
        })
    }

    /// The usual keys of file managers.
    fn wanted_action(&self, held: KeyButMask) -> Atom {
        let shift = held.contains(KeyButMask::SHIFT);
        let control = held.contains(KeyButMask::CONTROL);
        match (shift, control) {
            (true, true) => self.atoms.XdndActionLink,
            (true, false) => self.atoms.XdndActionMove,
            _ => self.atoms.XdndActionCopy,
        }
    }

    fn move_to(&self, drag: &mut Drag, position: Position) -> Result<(), ReplyOrIdError> {
        if let Some(picture) = &drag.picture {
            picture.follow(&self.conn, (position.x, position.y))?;
        }
        let target = self.target_at(position.x, position.y)?;
        if target != drag.target {
            self.leave(drag)?;
            drag.target = target;
            if let Some(target) = target {
                let version = target.version << 24;
                let data = [drag.window, version, self.atoms.URI_LIST, 0, 0];
                self.tell(target, self.atoms.XdndEnter, data)?;
            }
        }
        if let Some(target) = drag.target
            && let Some(position) = drag.talk.moved(position)
        {
            self.tell_position(drag.window, drag.time, target, position)?;
        }
        Ok(())
    }

    fn tell(&self, target: Target, kind: Atom, data: [u32; 5]) -> Result<(), ConnectionError> {
        let message = ClientMessageEvent::new(32, target.window, kind, data);
        self.conn
            .send_event(false, target.receiver, EventMask::NO_EVENT, message)?;
        Ok(())
    }

    fn tell_position(
        &self,
        window: Window,
        time: Timestamp,
        target: Target,
        position: Position,
    ) -> Result<(), ConnectionError> {
        let place =
            u32::from(position.x.cast_unsigned()) << 16 | u32::from(position.y.cast_unsigned());
        let data = [window, 0, place, time, position.action];
        self.tell(target, self.atoms.XdndPosition, data)
    }

    /// Tells the target that the drag is gone, and forgets the target.
    fn leave(&self, drag: &mut Drag) -> Result<(), ConnectionError> {
        drag.talk = Talk::new();
        match drag.target.take() {
            Some(target) => self.tell(target, self.atoms.XdndLeave, [drag.window, 0, 0, 0, 0]),
            None => Ok(()),
        }
    }

    fn drop_files(&mut self, mut drag: Drag) -> Result<(), ConnectionError> {
        let told = match drag.target {
            Some(target) => {
                let data = [drag.window, 0, drag.time, 0, 0];
                self.tell(target, self.atoms.XdndDrop, data)
            }
            None => Ok(()),
        };
        drag.deadline = Some(Instant::now() + READ_LIMIT);
        (self.on_event)(drag.id, DragEvent::Dropped);
        self.dropped.push(drag);
        told
    }

    fn cancel(&mut self, mut drag: Drag) -> Result<(), ConnectionError> {
        let left = self.leave(&mut drag);
        self.end(drag, DragEvent::Cancelled)?;
        left
    }

    /// Reports the end of a drag and removes the windows that nobody needs now.
    /// The drag is no longer in `running` or `dropped`.
    fn end(&mut self, drag: Drag, event: DragEvent) -> Result<(), ConnectionError> {
        (self.on_event)(drag.id, event);
        if let Some(picture) = drag.picture {
            picture.remove(&self.conn)?;
        }
        if self.owner != Some(drag.window) {
            self.conn.destroy_window(drag.window)?;
        }
        if self.running.is_none()
            && self.dropped.is_empty()
            && let Some(owner) = self.owner.take()
        {
            self.conn.destroy_window(owner)?;
        }
        Ok(())
    }

    /// Reports the end of every drag after the connection has failed.
    fn cancel_all(&mut self) {
        for drag in self
            .running
            .take()
            .into_iter()
            .chain(self.dropped.drain(..))
        {
            (self.on_event)(drag.id, DragEvent::Cancelled);
        }
    }

    /// The server removes the windows when the connection closes.
    fn stop(&mut self) -> Result<(), ReplyOrIdError> {
        if let Some(mut drag) = self.running.take() {
            self.leave(&mut drag)?;
        }
        // The answer shows that the server has read everything before it.
        self.conn.sync()?;
        Ok(())
    }

    fn handle(&mut self, event: &Event) -> Result<(), ConnectionError> {
        match event {
            Event::ClientMessage(event) if event.type_ == self.atoms.XdndStatus => {
                self.answered(event.window, event.data.as_data32())
            }
            Event::ClientMessage(event) if event.type_ == self.atoms.XdndFinished => {
                self.finished(event.window, event.data.as_data32())
            }
            Event::SelectionRequest(event) => self.send_files(event),
            // Mostly a message to a window that has just closed.
            Event::Error(error) => {
                tracing::debug!("the X server refused a request: {error:?}");
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn answered(&mut self, window: Window, data: [u32; 5]) -> Result<(), ConnectionError> {
        let Some(drag) = self.running.as_mut().filter(|drag| drag.window == window) else {
            return Ok(());
        };
        // A late answer from the last target says nothing about this one.
        let Some(target) = drag.target.filter(|target| target.window == data[0]) else {
            return Ok(());
        };
        let next = drag.talk.answered(data[1] & 1 != 0);
        let time = drag.time;
        match next {
            Some(position) => self.tell_position(window, time, target, position),
            None => Ok(()),
        }
    }

    fn finished(&mut self, window: Window, data: [u32; 5]) -> Result<(), ConnectionError> {
        let Some(index) = self.dropped.iter().position(|drag| drag.window == window) else {
            return Ok(());
        };
        let drag = self.dropped.remove(index);
        let version = drag.target.map_or(VERSION, |target| target.version);
        let event = self.outcome(version, data);
        self.end(drag, event)
    }

    /// Older targets report only that they are done.
    fn outcome(&self, version: u32, data: [u32; 5]) -> DragEvent {
        if version < 5 {
            return DragEvent::Finished(DropAction::Unknown);
        }
        if data[1] & 1 == 0 {
            return DragEvent::Cancelled;
        }
        let action = data[2];
        DragEvent::Finished(if action == self.atoms.XdndActionCopy {
            DropAction::Copy
        } else if action == self.atoms.XdndActionMove {
            DropAction::Move
        } else if action == self.atoms.XdndActionLink {
            DropAction::Link
        } else {
            DropAction::Unknown
        })
    }
}

/// Whether a key is down in the server's map of all keys.
fn is_down(keys: &[u8; 32], code: u8) -> bool {
    keys[usize::from(code / 8)] & (1 << (code % 8)) != 0
}

/// Turns an error about a window that no longer exists into `None`.
fn known<T>(reply: Result<T, ReplyError>) -> Result<Option<T>, ConnectionError> {
    match reply {
        Ok(reply) => Ok(Some(reply)),
        Err(ReplyError::X11Error(_)) => Ok(None),
        Err(ReplyError::ConnectionError(error)) => Err(error),
    }
}
