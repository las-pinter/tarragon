//! Drags between two windows of a real compositor.
//!
//! Each test starts a Sway of its own that shows nothing on any screen, so
//! `sway` has to be installed:
//!
//! ```sh
//! cargo nextest run -p tarragon-drag --run-ignored only wayland::
//! ```

mod client;

use std::fs::{self, DirBuilder};
use std::io::Read as _;
use std::os::fd::AsFd as _;
use std::os::unix::fs::DirBuilderExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command as Program};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use rustix::event::Timespec;
use wayland_client::protocol::wl_data_device_manager::DndAction;
use wayland_client::protocol::wl_pointer::ButtonState;

use super::*;
use crate::uri::uri_list;
use crate::{DragEvent, DragId, DragImage, DropAction};
use client::{Client, URI_LIST};

const LIMIT: Duration = Duration::from_secs(10);
const SCREEN: (u32, u32) = (1280, 720);
/// Sway puts the two windows side by side.
const HALF: (i32, i32) = (640, 720);
const OVER_SOURCE: (u32, u32) = (300, 300);
const STILL_OVER_SOURCE: (u32, u32) = (320, 320);
const OVER_TARGET: (u32, u32) = (900, 300);

const CONFIG: &str = "\
output HEADLESS-1 resolution 1280x720 position 0 0
default_border none
xwayland disable
";

/// A compositor without a screen. Its files are in a folder of their own.
struct Sway {
    program: Child,
    folder: PathBuf,
}

impl Sway {
    fn start() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("tarragon-sway-{}-{count}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let config = folder.join("config");
        fs::write(&config, CONFIG).unwrap();
        let program = Program::new("sway")
            .arg("--config")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &folder)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("SWAYSOCK")
            .spawn()
            .unwrap_or_else(|error| {
                let _ = fs::remove_dir_all(&folder);
                panic!("cannot start sway: {error}");
            });
        Self { program, folder }
    }

    fn connect(&mut self) -> Connection {
        let end = Instant::now() + LIMIT;
        loop {
            // The folder is new, so Sway takes the first name.
            if let Ok(socket) = UnixStream::connect(self.folder.join("wayland-1")) {
                return Connection::from_socket(socket).unwrap();
            }
            let ended = self.program.try_wait().unwrap();
            assert!(ended.is_none(), "sway has ended: {ended:?}");
            assert!(Instant::now() < end, "sway does not answer");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Sway {
    fn drop(&mut self) {
        // The test may have failed already. A second panic would hide why.
        let _ = self.program.kill();
        let _ = self.program.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The source window on the left and the target on the right.
struct Stage {
    // Dropped first: it uses the connection of the source.
    worker: Worker,
    events: Receiver<(DragId, DragEvent)>,
    source: Client,
    target: Client,
    _sway: Sway,
}

impl Stage {
    fn new() -> Self {
        let mut sway = Sway::start();
        let mut source = Client::new(sway.connect());
        // The first window goes to the left.
        let end = Instant::now() + LIMIT;
        while source.seen.shown == (0, 0) {
            assert!(Instant::now() < end, "the source window does not show");
            source.pump();
        }
        let target = Client::new(sway.connect());
        target.take_drops();
        let (sender, events) = mpsc::channel();
        let on_event = move |id, event| sender.send((id, event)).unwrap();
        // SAFETY: `Stage` drops its fields in order, the worker before the
        // source.
        #[expect(unsafe_code, reason = "the types cannot tie it to the window")]
        let worker = unsafe { join(&source, Box::new(on_event)) };
        let mut stage = Self {
            worker,
            events,
            source,
            target,
            _sway: sway,
        };
        stage.until("two windows side by side", |stage| {
            (stage.source.seen.shown == HALF && stage.target.seen.shown == HALF).then_some(())
        });
        stage
    }

    /// Runs both windows until something has happened.
    fn until<T>(&mut self, what: &str, mut done: impl FnMut(&Self) -> Option<T>) -> T {
        let end = Instant::now() + LIMIT;
        loop {
            self.source.pump();
            self.target.pump();
            if let Some(result) = done(self) {
                return result;
            }
            assert!(Instant::now() < end, "timed out: {what}");
        }
    }

    fn event(&mut self) -> (DragId, DragEvent) {
        self.until("an event of the drag", |stage| stage.events.try_recv().ok())
    }

    fn start(&self, id: u64, list: &str) {
        let image = DragImage::new(2, 2, 1.0, (1, 1), vec![255; 16]).unwrap();
        self.worker
            .start(DragId(id), list.into(), Some(image))
            .unwrap();
    }

    /// Moves inside the source window and waits until the window knows.
    fn move_over_source(&mut self) {
        for (x, y) in [OVER_SOURCE, STILL_OVER_SOURCE] {
            self.target.move_mouse((x, y));
            // The source window starts at the corner of the screen.
            let place = Some((f64::from(x), f64::from(y)));
            self.until("the pointer over the source", |stage| {
                (stage.source.seen.place == place).then_some(())
            });
        }
    }

    /// Presses the button over the source and starts a drag, as an app does:
    /// after the press, once the pointer has moved.
    fn begin(&mut self, id: u64, list: &str) {
        self.move_over_source();
        let before = self.source.seen.presses;
        self.target.button(ButtonState::Pressed);
        self.until("the press", |stage| {
            (stage.source.seen.presses > before).then_some(())
        });
        self.move_over_source();
        self.start(id, list);
        // A drag that runs takes the pointer away from the window.
        self.until("the start of the drag", |stage| {
            stage.source.seen.place.is_none().then_some(())
        });
    }

    /// The mouse belongs to the target's connection, so Sway hears that the
    /// target accepts the files before the button goes up.
    fn release(&self) {
        self.target.button(ButtonState::Released);
    }

    fn hold_over_target(&mut self, id: u64, list: &str) {
        self.begin(id, list);
        self.target.move_mouse(OVER_TARGET);
        self.until("the files over the target", |stage| {
            stage.target.seen.files_are_over.then_some(())
        });
    }

    fn drop_on_target(&mut self, id: u64, list: &str) {
        self.hold_over_target(id, list);
        self.release();
        assert_eq!(self.event(), (DragId(id), DragEvent::Dropped));
    }

    /// Lets the target read the files of a drop and finish it.
    fn read(&mut self, index: usize) -> String {
        let offer = self.until("the drop", |stage| {
            stage.target.seen.drops.get(index).cloned()
        });
        let (mut reader, writer) = io::pipe().unwrap();
        offer.receive(URI_LIST.into(), writer.as_fd());
        self.target.connection.flush().unwrap();
        // Only the source holds the other end now.
        drop(writer);
        let limit = Timespec::try_from(LIMIT).unwrap();
        let mut fds = [PollFd::new(&reader, PollFlags::IN)];
        assert_eq!(poll(&mut fds, Some(&limit)).unwrap(), 1, "no files arrive");
        let mut list = String::new();
        reader.read_to_string(&mut list).unwrap();
        offer.finish();
        offer.destroy();
        self.target.connection.flush().unwrap();
        list
    }
}

/// Adds the drag source to the connection of a window.
///
/// # Safety
///
/// The worker must be dropped before `window`.
#[expect(unsafe_code, reason = "the guest uses raw pointers of the window")]
unsafe fn join(window: &Client, on_event: OnEvent) -> Worker {
    let display = NonNull::new(window.connection.backend().display_ptr()).unwrap();
    let surface = NonNull::new(window.seen.surface.id().as_ptr()).unwrap();
    let display = WaylandDisplayHandle::new(display.cast());
    let surface = WaylandWindowHandle::new(surface.cast());
    // SAFETY: both belong to `window`, and the caller drops the worker first.
    unsafe { guest(display, surface, on_event) }.unwrap()
}

#[test]
#[ignore = "needs sway"]
fn a_target_receives_the_exact_paths() {
    let mut stage = Stage::new();
    let paths = ["/tmp/a b#1.png", "/tmp/képek.png", "/tmp/100%.psd"].map(PathBuf::from);
    stage.drop_on_target(1, &uri_list(&paths));

    let list = stage.read(0);

    assert_eq!(
        list,
        "file:///tmp/a%20b%231.png\r\n\
         file:///tmp/k%C3%A9pek.png\r\n\
         file:///tmp/100%25.psd\r\n"
    );
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
}

#[test]
#[ignore = "needs sway"]
fn a_target_may_copy_move_or_ask() {
    let mut stage = Stage::new();

    stage.hold_over_target(1, "list");

    let every = DndAction::Copy | DndAction::Move | DndAction::Ask;
    assert_eq!(stage.target.seen.offered, every);
}

#[test]
#[ignore = "needs sway"]
fn a_target_can_move_the_files() {
    let mut stage = Stage::new();
    stage.target.seen.wants = DndAction::Move;
    stage.drop_on_target(1, "list");

    stage.read(0);

    let finished = DragEvent::Finished(DropAction::Move);
    assert_eq!(stage.event(), (DragId(1), finished));
}

#[test]
#[ignore = "needs sway"]
fn a_drop_on_the_own_window_is_cancelled_and_the_next_drag_works() {
    let mut stage = Stage::new();
    stage.begin(1, "first");
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));

    stage.drop_on_target(2, "second");

    assert_eq!(stage.read(0), "second");
}

#[test]
#[ignore = "needs sway"]
fn the_end_of_an_unread_drop_leaves_the_next_drag_alone() {
    let mut stage = Stage::new();
    stage.drop_on_target(1, "first");

    // Sway ends a drop that nobody has read when the next drag starts.
    stage.hold_over_target(2, "second");
    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    stage.release();

    assert_eq!(stage.event(), (DragId(2), DragEvent::Dropped));
    assert_eq!(stage.read(1), "second");
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(2), finished));
}

#[test]
#[ignore = "needs sway"]
fn a_drag_without_a_press_is_refused() {
    let mut stage = Stage::new();
    stage.move_over_source();

    stage.start(1, "list");

    assert_eq!(stage.event(), (DragId(1), DragEvent::NotPressed));
}

#[test]
#[ignore = "needs sway"]
fn the_window_goes_on_after_the_drag_source_has_stopped() {
    let mut stage = Stage::new();
    stage.drop_on_target(1, "list");
    stage.read(0);
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
    let Stage {
        worker, mut source, ..
    } = stage;

    drop(worker);

    source.sync();
}
