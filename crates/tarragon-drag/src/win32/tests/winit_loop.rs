//! A drag out of a winit window. The drag runs its own message loop inside
//! winit's loop, and the window has to stay alive meanwhile.

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::platform::windows::EventLoopBuilderExtWindows as _;
use winit::window::{Window, WindowId, WindowLevel};

use super::*;

/// The middle of the winit window, below the other two.
const MIDDLE: (i32, i32) = (150, 450);

#[derive(Default)]
struct Seen {
    redraws: AtomicU32,
    presses: AtomicU32,
}

struct App {
    seen: Arc<Seen>,
    files: Vec<PathBuf>,
    events: mpsc::Sender<DragEvent>,
    source: Option<DragSource>,
    window: Option<Arc<Window>>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let attributes = Window::default_attributes()
            .with_position(PhysicalPosition::new(MIDDLE.0 - 100, MIDDLE.1 - 100))
            .with_inner_size(PhysicalSize::new(200, 200))
            .with_decorations(false)
            .with_window_level(WindowLevel::AlwaysOnTop);
        let window = Arc::new(event_loop.create_window(attributes).unwrap());
        let events = self.events.clone();
        // Nobody listens any more after the script has failed.
        let on_event = move |_, event| {
            let _ = events.send(event);
        };
        // SAFETY: `exiting` drops the source while the event loop still runs.
        let source = unsafe { DragSource::new(Arc::clone(&window), on_event) };
        self.source = Some(source.unwrap());
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::RedrawRequested => {
                self.seen.redraws.fetch_add(1, Ordering::Relaxed);
                self.window.as_ref().unwrap().request_redraw();
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } if self.seen.presses.fetch_add(1, Ordering::Relaxed) == 0 => {
                let source = self.source.as_ref().unwrap();
                source.start(&self.files, None).unwrap();
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        event_loop.exit();
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.source = None;
        self.window = None;
    }
}

/// Ends the event loop, also when the script fails.
struct Exit(EventLoopProxy<()>);

impl Drop for Exit {
    fn drop(&mut self) {
        let _ = self.0.send_event(());
    }
}

/// Waits until `count` is more than `before`.
fn wait_for_more(what: &str, count: &AtomicU32, before: u32) {
    let start = Instant::now();
    while count.load(Ordering::Relaxed) <= before {
        assert!(start.elapsed() < LIMIT / 2, "no {what} came");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_winit_window_draws_during_a_drag_and_takes_a_click_after_it() {
    // First, because it changes how the system scales windows made after it.
    let event_loop = EventLoop::builder().with_any_thread(true).build().unwrap();
    let stage = Stage::new("winit");
    let (sender, events) = mpsc::channel();
    let mut app = App {
        seen: Arc::default(),
        files: vec![stage.file("cat.png")],
        events: sender,
        source: None,
        window: None,
    };
    let (seen, exit) = (Arc::clone(&app.seen), Exit(event_loop.create_proxy()));
    let hand = Hand {
        hovers: Arc::clone(&stage.hovers),
    };

    let script = thread::spawn(move || {
        let _exit = exit;
        wait_for_more("window", &seen.redraws, 0);
        Hand::move_to(MIDDLE);
        Hand::button(MOUSEEVENTF_LEFTDOWN);
        hand.hover();
        let before = seen.redraws.load(Ordering::Relaxed);
        wait_for_more("redraw during the drag", &seen.redraws, before + 1);
        Hand::release();
        let events = [(); 2].map(|()| events.recv_timeout(LIMIT / 2).unwrap());
        Hand::move_to(MIDDLE);
        Hand::button(MOUSEEVENTF_LEFTDOWN);
        Hand::release();
        wait_for_more("click after the drag", &seen.presses, 1);
        events
    });
    event_loop.run_app(&mut app).unwrap();

    let copied = DragEvent::Finished(DropAction::Copy);
    assert_eq!(script.join().unwrap(), [DragEvent::Dropped, copied]);
}
