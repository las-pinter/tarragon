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

use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle,
    WaylandWindowHandle,
};
use rustix::event::{PollFd, PollFlags, poll};
use wayland_backend::client::{Backend, ObjectId, WaylandError};
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, EventQueue, Proxy as _};

use crate::{DragError, DragEvent, DragId, DragImage, OnEvent};
use state::State;

/// Work for the guest thread.
enum Command {
    /// Drag this `text/uri-list` text.
    Start(DragId, String, Option<DragImage>),
    /// Clean up and end the thread.
    Stop,
}

/// The second user of winit's connection. It runs on its own thread, because
/// a hidden or idle window does not draw while another application reads the
/// files.
pub(crate) struct Guest {
    commands: Sender<Command>,
    wake: PipeWriter,
    /// The thread sets this when the connection has failed.
    failed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Guest {
    /// Joins the connection of `window`.
    ///
    /// # Safety
    ///
    /// The guest must be dropped before the window, and before the connection
    /// of the window closes.
    #[expect(unsafe_code, reason = "the guest uses raw pointers of the window")]
    pub(crate) unsafe fn new(
        window: &(impl HasDisplayHandle + HasWindowHandle),
        on_event: OnEvent,
    ) -> Result<Self, DragError> {
        let RawDisplayHandle::Wayland(display) = window.display_handle()?.as_raw() else {
            return Err(DragError::Unsupported);
        };
        let RawWindowHandle::Wayland(surface) = window.window_handle()?.as_raw() else {
            return Err(DragError::Unsupported);
        };
        // SAFETY: both pointers come from valid handles of one window. The
        // guest thread owns the results, and dropping the guest joins it, so
        // they are gone before the window and its connection.
        let (connection, surface) = unsafe { adopt(display, surface) }?;
        let (globals, queue) = registry_queue_init::<State>(&connection).map_err(setup)?;
        let state = State::new(&globals, &queue.handle(), surface, on_event).map_err(setup)?;

        let (commands, inbox) = mpsc::channel();
        let (wake_reader, wake) = io::pipe().map_err(setup)?;
        let failed = Arc::new(AtomicBool::new(false));
        let thread_failed = Arc::clone(&failed);
        let thread = thread::Builder::new()
            .name("drag-source".into())
            .spawn(move || {
                run(
                    &connection,
                    queue,
                    state,
                    &inbox,
                    wake_reader,
                    &thread_failed,
                );
            })
            .map_err(setup)?;
        Ok(Self {
            commands,
            wake,
            failed,
            thread: Some(thread),
        })
    }

    /// Asks the thread to drag the files in `list`.
    pub(crate) fn start(
        &self,
        id: DragId,
        list: String,
        image: Option<DragImage>,
    ) -> Result<(), DragError> {
        if self.failed.load(Ordering::Relaxed) {
            return Err(DragError::Closed);
        }
        self.send(Command::Start(id, list, image))
    }

    fn send(&self, command: Command) -> Result<(), DragError> {
        self.commands.send(command).map_err(|_| DragError::Closed)?;
        (&self.wake).write_all(&[0]).map_err(|_| DragError::Closed)
    }
}

impl Drop for Guest {
    fn drop(&mut self) {
        // An error means that the thread has already ended.
        let _ = self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            // The panic hook has already reported a panic of the thread.
            let _ = thread.join();
        }
    }
}

fn setup(error: impl std::fmt::Display) -> DragError {
    DragError::Setup(error.to_string())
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

/// The guest thread: serves events and commands until it is told to stop or
/// the connection fails.
fn run(
    connection: &Connection,
    mut queue: EventQueue<State>,
    mut state: State,
    inbox: &Receiver<Command>,
    mut wake: PipeReader,
    failed: &AtomicBool,
) {
    let error = loop {
        if let Err(error) = queue.dispatch_pending(&mut state) {
            break error.to_string();
        }
        match inbox.try_recv() {
            Ok(Command::Start(id, list, image)) => {
                state.start(&queue.handle(), id, list, image.as_ref());
                continue;
            }
            Ok(Command::Stop) => {
                drop(state.release());
                if let Err(error) = connection.flush() {
                    tracing::warn!("cannot clean up after dragging: {error}");
                }
                return;
            }
            // The wake pipe reports the next command.
            Err(_) => {}
        }
        if let Err(error) = wait(connection, &queue, &mut wake) {
            break error.to_string();
        }
    };
    tracing::warn!("dragging files out has stopped working: {error}");
    // The window still waits for the end of its drags.
    state.cancel_all();
    let on_event = state.release();
    refuse(inbox, &on_event, failed);
}

/// Makes later calls of `Guest::start` fail, and cancels the drags that were
/// asked for before that. Ends with the guest, so that no request goes without
/// an event.
fn refuse(inbox: &Receiver<Command>, on_event: &OnEvent, failed: &AtomicBool) {
    failed.store(true, Ordering::Relaxed);
    for command in inbox {
        match command {
            Command::Start(id, ..) => on_event(id, DragEvent::Cancelled),
            Command::Stop => return,
        }
    }
}

/// Sends the queued requests, then sleeps until an event or a command arrives.
fn wait(
    connection: &Connection,
    queue: &EventQueue<State>,
    wake: &mut PipeReader,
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
            PollFd::from_borrowed_fd(wake.as_fd(), PollFlags::IN),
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
        // One byte was written for each command.
        wake.read_exact(&mut [0]).map_err(WaylandError::Io)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A guest with no thread. The reader keeps its wake pipe open.
    fn idle_guest() -> (Guest, Receiver<Command>, PipeReader) {
        let (commands, inbox) = mpsc::channel();
        let (reader, wake) = io::pipe().unwrap();
        let guest = Guest {
            commands,
            wake,
            failed: Arc::default(),
            thread: None,
        };
        (guest, inbox, reader)
    }

    #[test]
    fn a_drag_after_the_connection_failed_is_an_error() {
        let (guest, inbox, _reader) = idle_guest();
        let on_event: OnEvent = Box::new(|_, _| {});
        guest.send(Command::Stop).unwrap();
        refuse(&inbox, &on_event, &guest.failed);

        let result = guest.start(DragId(0), String::new(), None);

        assert!(matches!(result, Err(DragError::Closed)));
    }

    #[test]
    fn a_drag_that_waits_while_the_connection_fails_is_cancelled() {
        let (guest, inbox, _reader) = idle_guest();
        let (sender, events) = mpsc::channel();
        let on_event: OnEvent = Box::new(move |id, event| sender.send((id, event)).unwrap());
        for id in [DragId(4), DragId(5)] {
            guest.start(id, String::new(), None).unwrap();
        }
        guest.send(Command::Stop).unwrap();

        refuse(&inbox, &on_event, &guest.failed);

        let cancelled = |id| (DragId(id), DragEvent::Cancelled);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [cancelled(4), cancelled(5)]
        );
    }
}
