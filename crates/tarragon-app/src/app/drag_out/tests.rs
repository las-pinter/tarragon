//! Tests that a drag of tiles starts a file drag and gives the pointer back.
//! A recorder stands in for the window system. Every frame is headless.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crossbeam_channel::Sender;
use eframe::App as _;
use eframe::Frame;
use eframe::egui::{Modifiers, Pos2, Vec2, vec2};
use image::RgbaImage;
use tarragon_drag::DropAction;

use super::*;
use crate::app::tests::{TempDir, new_dir};
use crate::app::{ExitWait, LogControl, LogRing, Startup};
use crate::test_ui::{self, Painted};

/// Room for the pipeline threads to finish; each wait ends at this limit.
const LIMIT: Duration = Duration::from_secs(10);

/// A move that is too long for a click.
const FAR: Vec2 = vec2(40.0, 30.0);

/// What the recorder was asked to drag.
struct Drag {
    paths: Vec<PathBuf>,
    has_picture: bool,
}

/// Records the drags, or refuses them.
struct Recorder {
    drags: Rc<RefCell<Vec<Drag>>>,
    refuse: bool,
}

impl Start for Recorder {
    fn start(&self, paths: &[PathBuf], image: Option<DragImage>) -> Result<DragId, DragError> {
        if self.refuse {
            return Err(DragError::Closed);
        }
        let mut drags = self.drags.borrow_mut();
        drags.push(Drag {
            paths: paths.to_vec(),
            has_picture: image.is_some(),
        });
        Ok(DragId(drags.len() as u64))
    }
}

struct Rig {
    dir: TempDir,
    app: App,
    ctx: Context,
    frame: Frame,
    drags: Rc<RefCell<Vec<Drag>>>,
    events: Sender<(DragId, DragEvent)>,
}

impl Rig {
    /// An app on a folder with `a.png`, `b.png` and `c.png`, all loaded.
    fn new(refuse: bool) -> Self {
        let dir = new_dir();
        let folder = dir.0.join("pics");
        std::fs::create_dir_all(&folder).expect("create the folder");
        for name in ["a.png", "b.png", "c.png"] {
            RgbaImage::new(8, 8)
                .save(folder.join(name))
                .expect("write an image");
        }
        let (_filter, control) = LogControl::new_filter();
        let startup = Startup {
            folder: Some(folder),
            close_when_loaded: false,
            exit_wait: ExitWait::default(),
            crash_dir: None,
            perf_log: None,
            frame_run: false,
        };
        let mut app = App::open(&dir.0.join("t.db"), LogRing::new(), control, None, startup)
            .expect("open the app");
        let drags = Rc::default();
        let (events, received) = crossbeam_channel::unbounded();
        app.drag_out.link = Ok(Link {
            source: Box::new(Recorder {
                drags: Rc::clone(&drags),
                refuse,
            }),
            events: received,
        });
        let ctx = Context::default();
        tarragon_ui::install(&ctx);
        tarragon_ui::apply_theme(&ctx);
        let mut rig = Self {
            dir,
            app,
            ctx,
            frame: Frame::_new_kittest(),
            drags,
            events,
        };
        let end = Instant::now() + LIMIT;
        // The cache row of a file can be there before its tile.
        while rig.app.shell.gallery_mut().visible_len() < 3
            || !["a.png", "b.png", "c.png"]
                .iter()
                .all(|name| rig.app.thumbnail_file(&rig.path(name)).is_some())
        {
            assert!(Instant::now() < end, "timed out: the images load");
            rig.frame(Vec::new());
            std::thread::sleep(Duration::from_millis(10));
        }
        rig
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.0.join("pics").join(name)
    }

    /// Draw one frame, with the input hook before it, as eframe does.
    fn frame(&mut self, events: Vec<Event>) -> Painted {
        let mut input = RawInput {
            events,
            ..RawInput::default()
        };
        self.app.raw_input_hook(&self.ctx, &mut input);
        let (app, frame) = (&mut self.app, &mut self.frame);
        test_ui::frame(&self.ctx, input.events, &mut |ui| app.ui(ui, frame))
    }

    /// A point on the tile of `name`: its label.
    fn tile(&mut self, name: &str) -> Pos2 {
        let painted = self.frame(Vec::new());
        let texts = painted.texts.iter().filter(|text| text.0 == name);
        let label = texts.min_by(|a, b| a.1.y.total_cmp(&b.1.y));
        label.expect(name).1 + vec2(2.0, 2.0)
    }

    /// Press on the tile of `name` and move away, one frame each.
    fn drag(&mut self, name: &str) -> Pos2 {
        let at = self.tile(name);
        self.frame(vec![Event::PointerMoved(at), button(at, true)]);
        self.frame(vec![Event::PointerMoved(at + FAR)]);
        at
    }

    fn click(&mut self, name: &str) {
        let at = self.tile(name);
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(at, true)]);
        self.frame(vec![button(at, false)]);
    }

    fn select(&mut self, names: &[&str]) {
        let paths: Vec<PathBuf> = names.iter().map(|name| self.path(name)).collect();
        self.app.shell.gallery_mut().select_paths(&paths);
        assert_eq!(self.selected(), paths);
    }

    fn selected(&self) -> Vec<PathBuf> {
        self.app.shell.selected_paths()
    }

    fn dragged(&self) -> Vec<Vec<PathBuf>> {
        let drags = self.drags.borrow();
        drags.iter().map(|drag| drag.paths.clone()).collect()
    }

    fn button_down(&self) -> bool {
        self.ctx.input(|input| input.pointer.primary_down())
    }

    fn send(&self, id: u64, event: DragEvent) {
        self.events.send((DragId(id), event)).expect("send");
    }

    /// Whether a frame shows `text`.
    fn shows(&mut self, text: &str) -> bool {
        let painted = self.frame(Vec::new());
        painted.texts.iter().any(|shown| shown.0 == text)
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn a_drag_takes_the_selected_files_with_a_picture_once() {
    let mut rig = Rig::new(false);
    rig.select(&["a.png", "b.png", "c.png"]);

    rig.drag("b.png");
    rig.frame(Vec::new());

    let selected = rig.selected();
    assert_eq!(selected.len(), 3);
    assert_eq!(rig.dragged(), [selected]);
    assert!(rig.drags.borrow()[0].has_picture);
}

#[test]
fn a_missing_file_is_left_out_of_the_drag() {
    let mut rig = Rig::new(false);
    rig.select(&["a.png", "b.png"]);
    std::fs::remove_file(rig.path("a.png")).expect("remove a.png");

    rig.drag("b.png");

    assert_eq!(rig.dragged(), [[rig.path("b.png")]]);
}

#[test]
fn a_drag_with_no_file_left_shows_a_notice() {
    let mut rig = Rig::new(false);
    std::fs::remove_file(rig.path("a.png")).expect("remove a.png");

    rig.drag("a.png");

    assert_eq!(rig.dragged().len(), 0);
    assert!(rig.shows("Cannot drag the file: it is missing"));
}

#[test]
fn a_refused_drag_shows_its_reason() {
    let mut rig = Rig::new(true);

    rig.drag("a.png");

    assert!(rig.shows("Cannot drag the files: the connection for dragging has closed"));
}

#[test]
fn a_drag_that_fails_after_its_start_shows_a_notice() {
    let mut rig = Rig::new(false);
    rig.drag("a.png");

    rig.send(1, DragEvent::Failed);

    assert!(rig.shows("Cannot drag the files: the window system ended the drag"));
    assert!(!rig.button_down());
}

#[test]
fn a_cancelled_drag_shows_no_notice() {
    let mut rig = Rig::new(false);
    rig.drag("a.png");

    rig.send(1, DragEvent::Cancelled);

    let painted = rig.frame(Vec::new());
    let notice = |text: &str| text.starts_with("Cannot drag");
    assert!(!painted.texts.iter().any(|shown| notice(&shown.0)));
}

#[test]
fn a_window_that_cannot_drag_says_why() {
    let mut rig = Rig::new(false);
    rig.app.stop_drags();

    rig.drag("a.png");

    assert!(rig.shows("Cannot drag the files: there is no window"));
}

#[test]
fn the_first_event_of_a_drag_releases_the_button() {
    let mut rig = Rig::new(false);
    rig.select(&["a.png", "b.png"]);
    rig.drag("b.png");
    rig.frame(vec![Event::PointerGone]);
    assert!(rig.button_down(), "released before the first event");

    rig.send(1, DragEvent::Dropped);
    rig.frame(Vec::new());

    assert!(!rig.button_down(), "still down after the drop");
    let hovering = rig.ctx.input(|input| input.pointer.latest_pos());
    assert_eq!(hovering, None, "the pointer is not over the window");
    assert_eq!(rig.selected().len(), 2, "the release was a click");
    rig.click("c.png");
    assert_eq!(rig.selected(), [rig.path("c.png")]);
}

#[test]
fn a_later_event_of_a_drag_does_not_release_a_new_press() {
    let mut rig = Rig::new(false);
    let at = rig.drag("a.png");
    rig.send(1, DragEvent::Dropped);
    rig.frame(Vec::new());
    rig.frame(vec![Event::PointerMoved(at), button(at, true)]);

    rig.send(1, DragEvent::Finished(DropAction::Copy));
    rig.frame(Vec::new());

    assert!(rig.button_down());
}

#[test]
fn an_event_of_an_older_drag_does_not_release_the_next_one() {
    let mut rig = Rig::new(false);
    rig.drag("a.png");
    rig.send(1, DragEvent::Dropped);
    rig.frame(Vec::new());
    rig.drag("b.png");
    assert_eq!(rig.dragged().len(), 2);

    rig.send(1, DragEvent::Finished(DropAction::Move));
    rig.frame(Vec::new());
    assert!(rig.button_down(), "the older drag released the button");

    rig.send(2, DragEvent::Cancelled);
    rig.frame(Vec::new());
    assert!(!rig.button_down());
}

#[test]
fn the_exit_drops_the_drag_source() {
    let mut rig = Rig::new(false);
    assert_eq!(Rc::strong_count(&rig.drags), 2);

    rig.app.on_exit(None);

    assert_eq!(Rc::strong_count(&rig.drags), 1);
}
