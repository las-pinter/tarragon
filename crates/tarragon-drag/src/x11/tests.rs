//! Drags between two windows of a real X server.
//!
//! The tests move the pointer, so they run only when asked for, on a server of
//! their own:
//!
//! ```sh
//! xvfb-run -a cargo nextest run -p tarragon-drag --run-ignored only x11::
//! ```

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;

use super::*;
use crate::uri::uri_list;

const LIMIT: Duration = Duration::from_secs(5);
const SHIFT_L: u32 = 0xffe1;
const CONTROL_L: u32 = 0xffe3;
const OVER_SOURCE: (i16, i16) = (50, 50);
const OVER_TARGET: (i16, i16) = (350, 50);
const OVER_UNAWARE: (i16, i16) = (550, 50);
const OVER_NOTHING: (i16, i16) = (250, 300);

/// What the target says to a position.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Accept,
    Refuse,
    Nothing,
}

/// A source window on the left, then a drop target, then a window that takes
/// no drops.
struct Stage {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    target: Window,
    answer: Answer,
    /// Keeps the drop unread until [`Stage::read`].
    slow: bool,
    /// The source window and the time of each drop.
    drops: Vec<(Window, Timestamp)>,
    /// The action of the last position.
    action: Atom,
    /// The actions that the source listed at the last position.
    listed: Vec<Atom>,
    /// The helper window of the last drag that entered the target.
    entered: Option<Window>,
    lists: Vec<String>,
    /// How often the source refused to hand over files.
    refusals: usize,
    /// What the desktop's proxy property held before a test changed it.
    desktop: Option<Vec<u32>>,
    worker: Worker,
    events: Receiver<(DragId, DragEvent)>,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let Some(old) = self.desktop.take() else {
            return;
        };
        let (name, kind) = (self.atoms.XdndProxy, AtomEnum::WINDOW);
        // The test may have failed already. A second panic would hide why.
        let _ = if old.is_empty() {
            self.conn.delete_property(self.root, name)
        } else {
            self.conn
                .change_property32(PropMode::REPLACE, self.root, name, kind, &old)
        };
        let _ = self.conn.sync();
    }
}

impl Stage {
    fn new() -> Self {
        let (conn, screen) = x11rb::connect(None).unwrap();
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn).unwrap().reply().unwrap();
        let window = |x, version: &[u32]| {
            let window = conn.generate_id().unwrap();
            let aux = CreateWindowAux::new().override_redirect(1);
            let class = WindowClass::INPUT_OUTPUT;
            conn.create_window(0, window, root, x, 0, 200, 200, 0, class, 0, &aux)
                .unwrap();
            conn.change_property32(
                PropMode::REPLACE,
                window,
                atoms.XdndAware,
                AtomEnum::ATOM,
                version,
            )
            .unwrap();
            conn.map_window(window).unwrap();
            window
        };
        let (source, target) = (window(0, &[VERSION]), window(300, &[VERSION]));
        window(500, &[]);
        conn.sync().unwrap();
        let (sender, events) = mpsc::channel();
        let on_event = move |id, event| sender.send((id, event)).unwrap();
        let worker = guest(source, Box::new(on_event)).unwrap();
        let stage = Self {
            conn,
            root,
            atoms,
            target,
            answer: Answer::Accept,
            slow: false,
            drops: Vec::new(),
            action: x11rb::NONE,
            listed: Vec::new(),
            entered: None,
            lists: Vec::new(),
            refusals: 0,
            desktop: None,
            worker,
            events,
        };
        stage.move_to(OVER_SOURCE);
        stage
    }

    fn input(&self, kind: u8, detail: u8, place: (i16, i16)) {
        self.conn
            .xtest_fake_input(kind, detail, 0, self.root, place.0, place.1, 0)
            .unwrap();
        self.conn.sync().unwrap();
    }

    fn move_to(&self, place: (i16, i16)) {
        self.input(MOTION_NOTIFY_EVENT, 0, place);
    }

    fn press(&self) {
        self.input(BUTTON_PRESS_EVENT, 1, (0, 0));
    }

    fn release(&self) {
        self.input(BUTTON_RELEASE_EVENT, 1, (0, 0));
    }

    fn key(&self, symbol: u32) -> u8 {
        let setup = self.conn.setup();
        let first = setup.min_keycode;
        let count = setup.max_keycode - first + 1;
        let map = self.conn.get_keyboard_mapping(first, count).unwrap();
        let map = map.reply().unwrap();
        let index = map
            .keysyms
            .chunks(usize::from(map.keysyms_per_keycode))
            .position(|symbols| symbols[0] == symbol)
            .unwrap();
        first + u8::try_from(index).unwrap()
    }

    fn start(&self, id: u64, list: &str, image: Option<DragImage>) {
        self.worker.start(DragId(id), list.into(), image).unwrap();
    }

    /// Plays the target until something has happened.
    fn until<T>(&mut self, what: &str, mut done: impl FnMut(&Self) -> Option<T>) -> T {
        let end = Instant::now() + LIMIT;
        loop {
            while let Some(event) = self.conn.poll_for_event().unwrap() {
                self.play_target(&event);
            }
            if let Some(result) = done(self) {
                return result;
            }
            let refusals = self.refusals;
            assert!(
                Instant::now() < end,
                "timed out: {what}, {refusals} refusals"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn event(&mut self) -> (DragId, DragEvent) {
        self.until("an event of the drag", |stage| stage.events.try_recv().ok())
    }

    fn reply(&self, window: Window, kind: Atom, data: [u32; 5]) {
        let message = ClientMessageEvent::new(32, window, kind, data);
        self.conn
            .send_event(false, window, EventMask::NO_EVENT, message)
            .unwrap();
        self.conn.flush().unwrap();
    }

    fn play_target(&mut self, event: &Event) {
        match event {
            Event::ClientMessage(event) => {
                let data = event.data.as_data32();
                if event.type_ == self.atoms.XdndEnter {
                    self.entered = Some(data[0]);
                } else if event.type_ == self.atoms.XdndPosition {
                    self.action = data[4];
                    self.listed = self.actions_of(data[0]);
                    // A proxy answers in the name of the window it stands for.
                    let answer = match self.answer {
                        Answer::Accept => [event.window, 1, 0, 0, data[4]],
                        Answer::Refuse => [event.window, 0, 0, 0, 0],
                        Answer::Nothing => return,
                    };
                    self.reply(data[0], self.atoms.XdndStatus, answer);
                } else if event.type_ == self.atoms.XdndDrop {
                    self.drops.push((data[0], data[2]));
                    if !self.slow {
                        self.ask(data[2]);
                    }
                }
            }
            Event::SelectionNotify(event) if event.property == x11rb::NONE => {
                self.refusals += 1;
            }
            Event::SelectionNotify(event) => {
                let kind = AtomEnum::ANY;
                let property = self
                    .conn
                    .get_property(true, self.target, event.property, kind, 0, 1 << 20)
                    .unwrap();
                let list = property.reply().unwrap().value;
                self.lists.push(String::from_utf8(list).unwrap());
                let any = event.time == x11rb::CURRENT_TIME;
                let mut drops = self.drops.iter();
                let drop = drops.find(|drop| any || drop.1 == event.time).unwrap();
                let answer = [self.target, 1, self.action, 0, 0];
                self.reply(drop.0, self.atoms.XdndFinished, answer);
            }
            _ => {}
        }
    }

    /// Reads the action list of a source. A source that is gone has none.
    fn actions_of(&self, source: Window) -> Vec<Atom> {
        let (name, kind) = (self.atoms.XdndActionList, AtomEnum::ATOM);
        let property = self.conn.get_property(false, source, name, kind, 0, 16);
        known(property.unwrap().reply())
            .unwrap()
            .and_then(|property| Some(property.value32()?.collect()))
            .unwrap_or_default()
    }

    /// Reads a drop that was left unread. The source may report the drop before
    /// the target hears of it.
    fn read(&mut self, drop: usize) {
        self.until("the drop", |stage| (stage.drops.len() > drop).then_some(()));
        self.ask(self.drops[drop].1);
    }

    /// Asks for the files of the drag with this time.
    fn ask(&self, time: Timestamp) {
        self.conn
            .convert_selection(
                self.target,
                self.atoms.XdndSelection,
                self.atoms.URI_LIST,
                self.atoms.URI_LIST,
                time,
            )
            .unwrap();
        self.conn.flush().unwrap();
    }

    /// Makes the target stand in for the desktop until the test ends.
    fn let_the_target_take_drops_on_the_desktop(&mut self) {
        let (name, kind) = (self.atoms.XdndProxy, AtomEnum::WINDOW);
        let old = self.conn.get_property(false, self.root, name, kind, 0, 1);
        let old = old.unwrap().reply().unwrap();
        self.desktop = Some(old.value32().into_iter().flatten().collect());
        for window in [self.root, self.target] {
            self.conn
                .change_property32(PropMode::REPLACE, window, name, kind, &[self.target])
                .unwrap();
        }
        self.conn.sync().unwrap();
    }

    fn selection_owner(&self) -> Window {
        let owner = self.conn.get_selection_owner(self.atoms.XdndSelection);
        owner.unwrap().reply().unwrap().owner
    }

    /// Starts a drag over the source and waits until it runs.
    fn begin(&mut self, id: u64, list: &str, image: Option<DragImage>) {
        self.move_to(OVER_SOURCE);
        self.press();
        let before = self.selection_owner();
        self.start(id, list, image);
        self.until("a new owner of the files", |stage| {
            let owner = stage.selection_owner();
            (owner != before && owner != x11rb::NONE).then_some(())
        });
    }

    /// Starts a drag and holds it over the target.
    fn drag_to_target(&mut self, id: u64, list: &str, image: Option<DragImage>) {
        self.begin(id, list, image);
        self.action = x11rb::NONE;
        self.move_to(OVER_TARGET);
        self.until("a position", |stage| {
            (stage.action != x11rb::NONE).then_some(())
        });
    }
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_target_receives_the_exact_paths() {
    let mut stage = Stage::new();
    let paths = ["/tmp/a b#1.png", "/tmp/képek.png", "/tmp/100%.psd"].map(PathBuf::from);
    stage.drag_to_target(1, &uri_list(&paths), None);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
    assert_eq!(
        stage.lists,
        ["file:///tmp/a%20b%231.png\r\n\
          file:///tmp/k%C3%A9pek.png\r\n\
          file:///tmp/100%25.psd\r\n"]
    );
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn shift_asks_the_target_to_move() {
    let mut stage = Stage::new();
    let shift = stage.key(SHIFT_L);
    stage.input(KEY_PRESS_EVENT, shift, (0, 0));
    stage.drag_to_target(1, "list", None);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    let finished = stage.event();
    stage.input(KEY_RELEASE_EVENT, shift, (0, 0));
    assert_eq!(finished, (DragId(1), DragEvent::Finished(DropAction::Move)));
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn the_wanted_action_leads_the_list_of_actions() {
    let mut stage = Stage::new();
    let shift = stage.key(SHIFT_L);
    let Atoms {
        XdndActionCopy: copy,
        XdndActionMove: moving,
        XdndActionLink: link,
        ..
    } = stage.atoms;
    stage.drag_to_target(1, "list", None);
    let before = stage.listed.clone();
    stage.input(KEY_PRESS_EVENT, shift, (0, 0));
    stage.until("a move", |stage| (stage.action == moving).then_some(()));
    let after = stage.listed.clone();
    stage.input(KEY_RELEASE_EVENT, shift, (0, 0));
    stage.release();

    assert_eq!(before, [copy, moving, link]);
    assert_eq!(after, [moving, copy, link]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn escape_ends_the_drag_without_a_drop() {
    let mut stage = Stage::new();
    let escape = stage.key(ESCAPE);
    stage.drag_to_target(1, "list", None);
    stage.input(KEY_PRESS_EVENT, escape, (0, 0));
    let event = stage.event();
    stage.input(KEY_RELEASE_EVENT, escape, (0, 0));
    stage.release();

    assert_eq!(event, (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.drops, []);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_release_over_nothing_ends_the_drag_without_a_drop() {
    let mut stage = Stage::new();
    stage.drag_to_target(1, "list", None);
    stage.move_to(OVER_NOTHING);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.drops, []);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn the_own_window_takes_no_drop() {
    let mut stage = Stage::new();
    stage.begin(1, "list", None);
    stage.move_to((60, 60));
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.entered, None);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_drag_without_a_pressed_button_does_not_start() {
    let mut stage = Stage::new();
    stage.start(1, "list", None);

    assert_eq!(stage.event(), (DragId(1), DragEvent::NotPressed));
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_picture_under_the_pointer_does_not_hide_the_target() {
    let mut stage = Stage::new();
    let image = DragImage::new(64, 64, 1.0, (-32, -32), vec![255; 64 * 64 * 4]).unwrap();
    stage.drag_to_target(1, "list", Some(image));
    // The screen shows the white picture over the black target.
    let (x, y) = OVER_TARGET;
    let shown = stage
        .conn
        .get_image(
            x11rb::protocol::xproto::ImageFormat::Z_PIXMAP,
            stage.root,
            x,
            y,
            1,
            1,
            u32::MAX,
        )
        .unwrap()
        .reply()
        .unwrap();
    stage.release();

    assert_eq!(shown.data[..3], [255; 3]);
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_late_reader_gets_the_files_of_its_own_drop() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.drag_to_target(2, "second", None);

    stage.read(0);
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
    stage.release();
    assert_eq!(stage.event(), (DragId(2), DragEvent::Dropped));
    stage.read(1);
    assert_eq!(stage.event(), (DragId(2), finished));

    assert_eq!(stage.lists, ["first", "second"]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_drop_stays_readable_after_a_newer_drag_has_ended() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.begin(2, "second", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(2), DragEvent::Cancelled));

    assert_ne!(stage.selection_owner(), x11rb::NONE);
    stage.read(0);
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
    assert_eq!(stage.lists, ["first"]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn no_window_is_left_once_every_drag_has_ended() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.begin(2, "second", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(2), DragEvent::Cancelled));
    stage.read(0);
    stage.event();

    stage.until("the selection has no owner", |stage| {
        (stage.selection_owner() == x11rb::NONE).then_some(())
    });
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_request_without_a_time_gets_the_files_of_the_only_drag() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.until("the drop", |stage| (!stage.drops.is_empty()).then_some(()));
    stage.ask(x11rb::CURRENT_TIME);

    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
    assert_eq!(stage.lists, ["first"]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_request_without_a_time_is_refused_after_a_newer_drag_has_ended() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.begin(2, "second", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(2), DragEvent::Cancelled));

    stage.ask(x11rb::CURRENT_TIME);
    stage.until("an answer", |stage| {
        (stage.refusals + stage.lists.len() > 0).then_some(())
    });
    assert_eq!(stage.lists, [""; 0]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_request_without_a_time_is_refused_while_two_drags_are_open() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.drag_to_target(2, "second", None);

    stage.ask(x11rb::CURRENT_TIME);
    stage.until("an answer", |stage| {
        (stage.refusals + stage.lists.len() > 0).then_some(())
    });
    stage.release();
    assert_eq!(stage.lists, [""; 0]);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn the_next_drag_removes_the_window_of_an_ended_drag() {
    let mut stage = Stage::new();
    stage.slow = true;
    stage.drag_to_target(1, "first", None);
    stage.release();
    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    stage.begin(2, "second", None);
    let second = stage.selection_owner();
    stage.release();
    assert_eq!(stage.event(), (DragId(2), DragEvent::Cancelled));
    stage.begin(3, "third", None);

    stage.until("the second window is gone", |stage| {
        let window = stage.conn.get_geometry(second).unwrap();
        known(window.reply()).unwrap().is_none().then_some(())
    });
    stage.release();
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_window_that_takes_no_drops_does_not_pass_them_to_the_desktop() {
    let mut stage = Stage::new();
    stage.let_the_target_take_drops_on_the_desktop();
    stage.begin(1, "list", None);
    stage.move_to(OVER_UNAWARE);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.entered, None);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn the_desktop_takes_a_drop_through_its_proxy() {
    let mut stage = Stage::new();
    stage.let_the_target_take_drops_on_the_desktop();
    stage.begin(1, "list", None);
    stage.move_to(OVER_NOTHING);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Dropped));
    let finished = DragEvent::Finished(DropAction::Copy);
    assert_eq!(stage.event(), (DragId(1), finished));
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_target_that_refuses_gets_no_drop() {
    let mut stage = Stage::new();
    stage.answer = Answer::Refuse;
    stage.drag_to_target(1, "list", None);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.drops, []);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_target_that_never_answers_gets_no_drop() {
    let mut stage = Stage::new();
    stage.answer = Answer::Nothing;
    stage.drag_to_target(1, "list", None);
    stage.release();

    assert_eq!(stage.event(), (DragId(1), DragEvent::Cancelled));
    assert_eq!(stage.drops, []);
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn control_and_shift_ask_the_target_to_link() {
    let mut stage = Stage::new();
    let keys = [stage.key(CONTROL_L), stage.key(SHIFT_L)];
    for key in keys {
        stage.input(KEY_PRESS_EVENT, key, (0, 0));
    }
    stage.drag_to_target(1, "list", None);
    let action = stage.action;
    stage.release();
    let events = [stage.event(), stage.event()];
    for key in keys {
        stage.input(KEY_RELEASE_EVENT, key, (0, 0));
    }

    assert_eq!(action, stage.atoms.XdndActionLink);
    let finished = DragEvent::Finished(DropAction::Link);
    assert_eq!(events[1], (DragId(1), finished));
}

#[test]
#[ignore = "moves the pointer; run it on Xvfb"]
fn a_lost_connection_fails_the_drag() {
    let mut stage = Stage::new();
    stage.drag_to_target(1, "list", None);
    let helper = stage.entered.unwrap();
    // The server closes the connection that made this window.
    stage.conn.kill_client(helper).unwrap();
    stage.conn.sync().unwrap();
    let event = stage.event();
    stage.release();

    assert_eq!(event, (DragId(1), DragEvent::Failed));
}
