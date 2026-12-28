//! The thread that serves the drags of one window.
//!
//! A hidden or idle window does not draw while another application reads the
//! files, so the work cannot run in the drawing code.

use std::io::{self, PipeReader, PipeWriter, Read as _, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use crate::{DragError, DragEvent, DragId, DragImage, OnEvent};

/// Work for the thread.
pub(crate) enum Command {
    /// Drag this `text/uri-list` text.
    Start(DragId, String, Option<DragImage>),
    /// Clean up and end the thread.
    Stop,
}

/// The window's end. Dropping it stops the thread and waits for its end.
pub(crate) struct Worker {
    commands: Sender<Command>,
    wake: PipeWriter,
    failed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// The thread's end.
pub(crate) struct Inbox {
    commands: Receiver<Command>,
    wake: PipeReader,
    /// Set when the connection has failed.
    failed: Arc<AtomicBool>,
}

fn channel() -> io::Result<(Worker, Inbox)> {
    let (sender, commands) = mpsc::channel();
    let (reader, writer) = io::pipe()?;
    let failed = Arc::new(AtomicBool::new(false));
    let worker = Worker {
        commands: sender,
        wake: writer,
        failed: Arc::clone(&failed),
        thread: None,
    };
    let inbox = Inbox {
        commands,
        wake: reader,
        failed,
    };
    Ok((worker, inbox))
}

impl Worker {
    /// Runs `serve` on a new thread. It has to return after [`Command::Stop`].
    pub(crate) fn spawn(serve: impl FnOnce(&Inbox) + Send + 'static) -> io::Result<Self> {
        let (mut worker, inbox) = channel()?;
        let thread = thread::Builder::new()
            .name("drag-source".into())
            .spawn(move || serve(&inbox))?;
        worker.thread = Some(thread);
        Ok(worker)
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

impl Drop for Worker {
    fn drop(&mut self) {
        // An error means that the thread has already ended.
        let _ = self.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            // The panic hook has already reported a panic of the thread.
            let _ = thread.join();
        }
    }
}

impl Inbox {
    /// The next command, if one waits.
    pub(crate) fn take(&self) -> Option<Command> {
        self.commands.try_recv().ok()
    }

    /// Becomes readable when a command arrives. Call [`Inbox::clear_wake`]
    /// then.
    pub(crate) fn wake(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }

    /// Takes one wake-up. Each command sends one.
    pub(crate) fn clear_wake(&self) -> io::Result<()> {
        (&self.wake).read_exact(&mut [0])
    }

    /// Makes later calls of [`Worker::start`] fail, and cancels the drags that
    /// were asked for before that, so that no request goes without an event.
    /// Returns when the window drops its end.
    pub(crate) fn refuse(&self, on_event: &OnEvent) {
        self.failed.store(true, Ordering::Relaxed);
        for command in &self.commands {
            match command {
                Command::Start(id, ..) => on_event(id, DragEvent::Cancelled),
                Command::Stop => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_after_the_connection_failed_is_an_error() {
        let (worker, inbox) = channel().unwrap();
        let on_event: OnEvent = Box::new(|_, _| {});
        worker.send(Command::Stop).unwrap();
        inbox.refuse(&on_event);

        let result = worker.start(DragId(0), String::new(), None);

        assert!(matches!(result, Err(DragError::Closed)));
    }

    #[test]
    fn a_drag_that_waits_while_the_connection_fails_is_cancelled() {
        let (worker, inbox) = channel().unwrap();
        let (sender, events) = mpsc::channel();
        let on_event: OnEvent = Box::new(move |id, event| sender.send((id, event)).unwrap());
        for id in [DragId(4), DragId(5)] {
            worker.start(id, String::new(), None).unwrap();
        }
        worker.send(Command::Stop).unwrap();

        inbox.refuse(&on_event);

        let cancelled = |id| (DragId(id), DragEvent::Cancelled);
        assert_eq!(
            events.try_iter().collect::<Vec<_>>(),
            [cancelled(4), cancelled(5)]
        );
    }
}
