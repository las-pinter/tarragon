//! The Wayland drag source.
//!
//! A compositor accepts a drag only from the client that owns the pressed
//! surface, and only with the serial number of that button press. winit keeps
//! the serial to itself. The guest therefore joins winit's connection, binds a
//! pointer of its own, and sees the same press with the same serial.

mod drags;
mod icon;
mod send;
mod state;
#[cfg(test)]
mod tests;

use std::io;

use raw_window_handle::{WaylandDisplayHandle, WaylandWindowHandle};
use rustix::event::{PollFd, PollFlags, poll};
use wayland_backend::client::{Backend, ObjectId, WaylandError};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, EventQueue, Proxy as _};

use crate::worker::{Command, Inbox, Worker};
use crate::{DragError, OnEvent, setup};
use state::State;

/// Joins the connection of a window as its second user.
///
/// # Safety
///
/// Both handles must be valid and belong to one window. They must stay valid
/// until the worker is dropped.
#[expect(unsafe_code, reason = "the guest uses raw pointers of the window")]
pub(crate) unsafe fn guest(
    display: WaylandDisplayHandle,
    surface: WaylandWindowHandle,
    on_event: OnEvent,
) -> Result<Worker, DragError> {
    // SAFETY: the caller keeps both pointers valid until the worker is dropped.
    // The thread owns the results, and dropping the worker joins it.
    let (connection, surface) = unsafe { adopt(display, surface) }?;
    let (globals, queue) = registry_queue_init::<State>(&connection).map_err(setup)?;
    let state = State::new(&globals, &queue.handle(), surface, on_event).map_err(setup)?;
    Worker::spawn(move |inbox| run(&connection, queue, state, inbox)).map_err(setup)
}

/// Wraps the raw pointers of the window as a guest connection and a surface.
///
/// # Safety
///
/// Both pointers must be valid and belong to the same connection. They must
/// stay valid until the returned objects and all their clones are dropped.
#[expect(
    unsafe_code,
    reason = "winit shares its connection only as raw pointers"
)]
unsafe fn adopt(
    display: WaylandDisplayHandle,
    surface: WaylandWindowHandle,
) -> Result<(Connection, WlSurface), DragError> {
    // SAFETY: the caller keeps the display valid for as long as any clone of
    // this backend exists. A guest backend never closes the display.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    // SAFETY: the caller passes a valid surface of the same connection.
    // `from_ptr` checks that the object is a `wl_surface`.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }
        .map_err(setup)?;
    let surface = WlSurface::from_id(&connection, id).map_err(setup)?;
    Ok((connection, surface))
}

/// Serves events and commands until the window stops the guest or the
/// connection fails.
fn run(connection: &Connection, mut queue: EventQueue<State>, mut state: State, inbox: &Inbox) {
    let error = loop {
        if let Err(error) = queue.dispatch_pending(&mut state) {
            break error.to_string();
        }
        match inbox.take() {
            Some(Command::Start(id, list, image)) => {
                state.start(&queue.handle(), id, list, image.as_ref());
                continue;
            }
            Some(Command::Stop) => {
                drop(state.release());
                if let Err(error) = connection.flush() {
                    tracing::warn!("cannot clean up after dragging: {error}");
                }
                return;
            }
            None => {}
        }
        if let Err(error) = wait(connection, &queue, inbox) {
            break error.to_string();
        }
    };
    tracing::warn!("dragging files out has stopped working: {error}");
    // The window still waits for the end of its drags.
    state.fail_all();
    let on_event = state.release();
    inbox.refuse(&on_event);
}

/// Sends the queued requests, then sleeps until an event or a command arrives.
fn wait(
    connection: &Connection,
    queue: &EventQueue<State>,
    inbox: &Inbox,
) -> Result<(), WaylandError> {
    let mut interest = PollFlags::IN;
    match connection.flush() {
        Ok(()) => {}
        // The socket is full. Wake up again when there is room.
        Err(error) if would_block(&error) => interest |= PollFlags::OUT,
        Err(error) => return Err(error),
    }
    let Some(guard) = queue.prepare_read() else {
        // Events already wait in the queue.
        return Ok(());
    };
    let (readable, woken) = {
        let socket = guard.connection_fd();
        let mut fds = [
            PollFd::new(&socket, interest),
            PollFd::from_borrowed_fd(inbox.wake(), PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => return Ok(()),
            Err(error) => return Err(WaylandError::Io(error.into())),
        }
        let closing = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
        (
            fds[0].revents().intersects(closing),
            fds[1].revents().intersects(closing),
        )
    };
    if woken {
        inbox.clear_wake().map_err(WaylandError::Io)?;
    }
    if readable {
        // Another thread may have read the events first.
        match guard.read() {
            Err(error) if !would_block(&error) => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

fn would_block(error: &WaylandError) -> bool {
    matches!(error, WaylandError::Io(error) if error.kind() == io::ErrorKind::WouldBlock)
}
