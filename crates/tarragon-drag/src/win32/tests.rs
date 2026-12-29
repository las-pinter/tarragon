//! Whole drags between two windows, with real pointer and key input.
//!
//! The test thread owns the windows and runs the message loop. A second thread
//! moves the pointer, because a drag blocks the first one.
#![expect(unsafe_code, reason = "system calls")]
#![expect(
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "`implement` generates such code"
)]

mod winit_loop;

use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};
use windows::Win32::Foundation::{HGLOBAL, POINTL};
use windows::Win32::System::Com::{FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, IDropTarget, IDropTarget_Impl, RegisterDragDrop, ReleaseStgMedium,
    RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT, SendInput, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{CFSTR_LOGICALPERFORMEDDROPEFFECT, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SetCursorPos, WM_LBUTTONDOWN, WS_EX_TOPMOST,
    WS_POPUP, WS_VISIBLE,
};
use windows::core::{Ref, implement};

use super::*;
use crate::DragSource;

const LIMIT: Duration = Duration::from_secs(20);

/// The middle of the two windows.
const SOURCE: (i32, i32) = (150, 150);
const TARGET: (i32, i32) = (450, 150);

/// The tests of one process share the pointer.
static POINTER: Mutex<()> = Mutex::new(());

struct TestWindow(isize);

impl TestWindow {
    fn new(middle: (i32, i32)) -> Self {
        const CLASS: PCWSTR = w!("tarragon-drag-test");
        extern "system" fn procedure(
            window: HWND,
            message: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            // SAFETY: passes on the values that the system gave.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        // SAFETY: the class lives as long as the program.
        let window = unsafe {
            let module = GetModuleHandleW(None).unwrap().into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: module,
                lpszClassName: CLASS,
                ..Default::default()
            };
            RegisterClassW(&raw const class);
            CreateWindowExW(
                WS_EX_TOPMOST,
                CLASS,
                PCWSTR::null(),
                WS_POPUP | WS_VISIBLE,
                middle.0 - 100,
                middle.1 - 100,
                200,
                200,
                None,
                None,
                Some(module),
                None,
            )
        };
        Self(window.unwrap().0 as isize)
    }

    fn handle(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

impl HasWindowHandle for TestWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let handle = Win32WindowHandle::new(self.0.try_into().unwrap());
        // SAFETY: the window lives until the end of the test.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

impl HasDisplayHandle for TestWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

type OnDrop = Box<dyn Fn(&IDataObject) -> DROPEFFECT>;

/// Takes files, and records what it sees.
#[implement(IDropTarget, Agile = false)]
struct Target {
    /// The actions that the source allows.
    offered: Arc<AtomicU32>,
    /// Counts the calls while the pointer is over the window.
    hovers: Arc<AtomicU32>,
    files: Arc<Mutex<Vec<PathBuf>>>,
    on_drop: OnDrop,
    /// Runs once, inside the drag.
    on_hover: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: the system passes a valid pointer.
        let offered = unsafe { effect.replace(DROPEFFECT_COPY) };
        self.offered.store(offered.0, Ordering::Relaxed);
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // SAFETY: the system passes a valid pointer.
        unsafe { *effect = DROPEFFECT_COPY };
        self.hovers.fetch_add(1, Ordering::Relaxed);
        if let Some(hook) = self.on_hover.take() {
            hook();
        }
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let data = data.unwrap();
        self.files.lock().unwrap().extend(files_in(data));
        // SAFETY: the system passes a valid pointer.
        unsafe { *effect = (self.on_drop)(data) };
        Ok(())
    }
}

fn format(id: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: id,
        ptd: std::ptr::null_mut(),
        dwAspect: 1,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0.cast_unsigned(),
    }
}

fn files_in(data: &IDataObject) -> Vec<PathBuf> {
    let wanted = format(CF_HDROP.0);
    // SAFETY: the medium holds a file list, and it is released after the last
    // use.
    unsafe {
        let mut medium = data.GetData(&raw const wanted).unwrap();
        let list = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let files = (0..count)
            .map(|index| {
                let mut name = vec![0; DragQueryFileW(list, index, None) as usize + 1];
                let length = DragQueryFileW(list, index, Some(&mut name)) as usize;
                PathBuf::from(String::from_utf16(&name[..length]).unwrap())
            })
            .collect();
        ReleaseStgMedium(&raw mut medium);
        files
    }
}

/// Answers a drop the way Explorer does after it has moved the files.
fn name_a_move(data: &IDataObject) -> DROPEFFECT {
    // SAFETY: the memory has room for the number, and the object owns it after
    // the call.
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, 4).unwrap();
        GlobalLock(memory).cast::<u32>().write(DROPEFFECT_MOVE.0);
        let _ = GlobalUnlock(memory);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0.cast_unsigned(),
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        };
        let name = RegisterClipboardFormatW(CFSTR_LOGICALPERFORMEDDROPEFFECT);
        let format = format(name.try_into().unwrap());
        data.SetData(&raw const format, &raw const medium, true)
            .unwrap();
    }
    DROPEFFECT_NONE
}

/// Real input. It lets go of the button when a test fails.
struct Hand {
    hovers: Arc<AtomicU32>,
}

impl Hand {
    fn send(input: INPUT) {
        // SAFETY: the input is complete.
        let sent = unsafe { SendInput(&[input], size_of::<INPUT>().try_into().unwrap()) };
        assert_eq!(sent, 1, "the system refused the input");
    }

    fn button(flags: MOUSE_EVENT_FLAGS) {
        Self::send(INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..Default::default()
                },
            },
        });
    }

    fn escape() {
        for flags in [KEYBD_EVENT_FLAGS::default(), KEYEVENTF_KEYUP] {
            Self::send(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VK_ESCAPE,
                        dwFlags: flags,
                        ..Default::default()
                    },
                },
            });
        }
    }

    fn move_to((x, y): (i32, i32)) {
        // SAFETY: takes plain values.
        unsafe { SetCursorPos(x, y) }.unwrap();
    }

    /// Moves about in the target window until it sees the drag.
    fn hover(&self) {
        let start = Instant::now();
        let before = self.hovers.load(Ordering::Relaxed);
        let mut step = 0;
        while self.hovers.load(Ordering::Relaxed) == before {
            assert!(start.elapsed() < LIMIT / 2, "the target never saw the drag");
            step = (step + 1) % 20;
            Self::move_to((TARGET.0 + step, TARGET.1));
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn release() {
        Self::button(MOUSEEVENTF_LEFTUP);
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        if thread::panicking() {
            Self::button(MOUSEEVENTF_LEFTUP);
        }
    }
}

struct Stage {
    source: Option<DragSource>,
    events: Receiver<(DragId, DragEvent)>,
    window: Arc<TestWindow>,
    target: TestWindow,
    offered: Arc<AtomicU32>,
    hovers: Arc<AtomicU32>,
    files: Arc<Mutex<Vec<PathBuf>>>,
    folder: PathBuf,
    _ole: Ole,
    _pointer: MutexGuard<'static, ()>,
}

impl Stage {
    fn new(name: &str) -> Self {
        Self::with_target(name, Box::new(|_| DROPEFFECT_COPY), None)
    }

    fn with_target(name: &str, on_drop: OnDrop, on_hover: Option<Box<dyn FnOnce()>>) -> Self {
        let pointer = POINTER.lock().unwrap_or_else(PoisonError::into_inner);
        let ole = Ole::new().unwrap();
        let folder = std::env::temp_dir().join(format!("drag-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let window = Arc::new(TestWindow::new(SOURCE));
        let target = TestWindow::new(TARGET);
        let (hovers, files) = <(Arc<AtomicU32>, Arc<Mutex<Vec<_>>>)>::default();
        let offered = Arc::<AtomicU32>::default();
        let taker: IDropTarget = Target {
            offered: Arc::clone(&offered),
            hovers: Arc::clone(&hovers),
            files: Arc::clone(&files),
            on_drop,
            on_hover: RefCell::new(on_hover),
        }
        .into();
        // SAFETY: the windows and OLE belong to this thread. The source window
        // takes drops too, as a winit window does.
        unsafe {
            RegisterDragDrop(target.handle(), &taker).unwrap();
            RegisterDragDrop(window.handle(), &taker).unwrap();
        }
        let (sender, events) = mpsc::channel();
        let on_event = move |id, event| sender.send((id, event)).unwrap();
        // SAFETY: the stage drops the source before the thread ends.
        let source = unsafe { DragSource::new(Arc::clone(&window), on_event) }.unwrap();
        Self {
            source: Some(source),
            events,
            window,
            target,
            offered,
            hovers,
            files,
            // As the system writes it, with no short names.
            folder: fs::canonicalize(folder).unwrap(),
            _ole: ole,
            _pointer: pointer,
        }
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::write(&path, name).unwrap();
        path
    }

    fn start(&self, paths: &[PathBuf]) -> DragId {
        self.source.as_ref().unwrap().start(paths, None).unwrap()
    }

    /// Handles messages until `done` says so. `done` gets each message.
    fn pump(what: &str, mut done: impl FnMut(Option<&MSG>) -> bool) {
        let start = Instant::now();
        let mut message = MSG::default();
        loop {
            assert!(start.elapsed() < LIMIT, "no {what} came");
            // SAFETY: `message` is valid for the write, and only a message
            // that arrived is passed on.
            let arrived = unsafe {
                let arrived = PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool();
                if arrived {
                    DispatchMessageW(&raw const message);
                }
                arrived
            };
            if done(arrived.then_some(&message)) {
                return;
            }
            if !arrived {
                thread::sleep(Duration::from_millis(1));
            }
        }
    }

    /// Presses the button over the source window, which must see the press.
    fn press(&self) {
        Hand::move_to(SOURCE);
        Hand::button(MOUSEEVENTF_LEFTDOWN);
        Self::pump("press", |message| {
            message.is_some_and(|message| {
                message.hwnd == self.window.handle() && message.message == WM_LBUTTONDOWN
            })
        });
    }

    /// Handles messages while `script` moves the pointer. Returns the first
    /// `count` events.
    fn play(&self, count: usize, script: impl FnOnce(&Hand) + Send) -> Vec<(DragId, DragEvent)> {
        let hand = Hand {
            hovers: Arc::clone(&self.hovers),
        };
        thread::scope(|scope| {
            let script = scope.spawn(move || script(&hand));
            let mut events = Vec::new();
            Self::pump("end of the drag", |_| {
                events.extend(self.events.try_iter());
                events.len() >= count && script.is_finished()
            });
            script.join().unwrap();
            events
        })
    }

    fn received(&self) -> Vec<PathBuf> {
        self.files.lock().unwrap().clone()
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.source = None;
        // SAFETY: the windows belong to this thread.
        unsafe {
            for window in [self.window.handle(), self.target.handle()] {
                let _ = RevokeDragDrop(window);
                let _ = DestroyWindow(window);
            }
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// The folder without the prefix that `canonicalize` adds.
fn plain(path: &std::path::Path) -> PathBuf {
    let path = path.to_str().unwrap();
    path.strip_prefix(r"\\?\").unwrap_or(path).into()
}

#[test]
fn the_target_gets_the_exact_files() {
    let stage = Stage::new("files");
    fs::create_dir(stage.folder.join("other")).unwrap();
    let files = ["cat 1.png", "100% #ö.psd", "other/猫.png"].map(|name| stage.file(name));

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    let folder = plain(&stage.folder);
    let expected = [r"cat 1.png", r"100% #ö.psd", r"other\猫.png"];
    assert_eq!(stage.received(), expected.map(|name| folder.join(name)));
    let copied = DragEvent::Finished(DropAction::Copy);
    assert_eq!(events, [(id, DragEvent::Dropped), (id, copied)]);
}

#[test]
fn the_shell_names_files_from_two_folders() {
    let stage = Stage::new("folders");
    fs::create_dir(stage.folder.join("other")).unwrap();
    let files = ["cat 1.png", "other/猫.png"].map(|name| stage.file(name));

    let data = data::files(&files).unwrap();

    let folder = plain(&stage.folder);
    let expected = ["cat 1.png", r"other\猫.png"].map(|name| folder.join(name));
    assert_eq!(files_in(&data), expected);
}

#[test]
fn the_shell_names_a_file_with_a_long_path() {
    let stage = Stage::new("long");
    let deep = stage.folder.join("a".repeat(150)).join("b".repeat(150));
    fs::create_dir_all(&deep).unwrap();
    let file = deep.join("cat.png");
    fs::write(&file, "cat").unwrap();

    let data = data::files(std::slice::from_ref(&file)).unwrap();

    // The shell may write a long path with short names, such as `AAAAAA~1`.
    let named: Vec<_> = files_in(&data)
        .iter()
        .map(|path| fs::canonicalize(path).unwrap())
        .collect();
    assert_eq!(named, [file]);
}

#[test]
fn the_target_may_copy_move_or_link() {
    let stage = Stage::with_target("link", Box::new(|_| DROPEFFECT_LINK), None);
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    let all = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
    assert_eq!(stage.offered.load(Ordering::Relaxed), all.0);
    assert_eq!(events[1], (id, DragEvent::Finished(DropAction::Link)));
}

#[test]
fn the_window_takes_a_click_after_a_drag() {
    let stage = Stage::new("click");
    let files = [stage.file("cat.png")];
    stage.press();
    stage.start(&files);
    stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    stage.press();

    Hand::button(MOUSEEVENTF_LEFTUP);
}

#[test]
fn a_move_leaves_the_files_to_the_target() {
    let stage = Stage::with_target("move", Box::new(|_| DROPEFFECT_MOVE), None);
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    assert_eq!(events[1], (id, DragEvent::Finished(DropAction::Move)));
    assert_eq!(fs::read_to_string(&files[0]).unwrap(), "cat.png");
}

#[test]
fn a_move_that_the_target_has_done_itself_is_reported() {
    let stage = Stage::with_target("logical", Box::new(name_a_move), None);
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    assert_eq!(events[1], (id, DragEvent::Finished(DropAction::Move)));
}

#[test]
fn a_drop_that_the_target_gives_up_is_cancelled() {
    let stage = Stage::with_target("gives-up", Box::new(|_| DROPEFFECT_NONE), None);
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(2, |hand| {
        hand.hover();
        Hand::release();
    });

    assert_eq!(
        events,
        [(id, DragEvent::Dropped), (id, DragEvent::Cancelled)]
    );
}

#[test]
fn the_own_window_does_not_get_the_files() {
    let stage = Stage::new("own");
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(1, |hand| {
        hand.hover();
        Hand::move_to(SOURCE);
        thread::sleep(Duration::from_millis(100));
        Hand::release();
    });

    assert_eq!(events, [(id, DragEvent::Cancelled)]);
    assert_eq!(stage.received(), <[PathBuf; 0]>::default());
}

#[test]
fn escape_cancels_the_drag() {
    let stage = Stage::new("escape");
    let files = [stage.file("cat.png")];

    stage.press();
    let id = stage.start(&files);
    let events = stage.play(1, |hand| {
        hand.hover();
        Hand::escape();
        thread::sleep(Duration::from_millis(100));
        Hand::release();
    });

    assert_eq!(events, [(id, DragEvent::Cancelled)]);
    assert_eq!(stage.received(), <[PathBuf; 0]>::default());
}

#[test]
fn a_drag_without_a_pressed_button_does_not_start() {
    let stage = Stage::new("not-pressed");
    let files = [stage.file("cat.png")];

    let id = stage.start(&files);
    let events = stage.play(1, |_| {});

    assert_eq!(events, [(id, DragEvent::NotPressed)]);
}

#[test]
fn a_request_during_a_drag_is_cancelled() {
    let stage = Stage::new("second");
    let files = ["first.png", "second.png"].map(|name| stage.file(name));

    stage.press();
    let first = stage.start(&files[..1]);
    let second = stage.start(&files[1..]);
    let events = stage.play(3, |hand| {
        hand.hover();
        Hand::release();
    });

    let copied = DragEvent::Finished(DropAction::Copy);
    let expected = [
        (second, DragEvent::Cancelled),
        (first, DragEvent::Dropped),
        (first, copied),
    ];
    assert_eq!(events, expected);
    assert_eq!(stage.received(), [plain(&files[0])]);
}

#[test]
fn a_drag_ends_without_an_event_when_its_source_is_dropped() {
    let source: Rc<RefCell<Option<DragSource>>> = Rc::default();
    let hook = {
        let source = Rc::clone(&source);
        Box::new(move || drop(source.take()))
    };
    let mut stage = Stage::with_target("dropped-source", Box::new(|_| DROPEFFECT_COPY), Some(hook));
    let files = [stage.file("cat.png")];

    stage.press();
    stage.start(&files);
    source.replace(stage.source.take());
    let events = stage.play(0, |hand| {
        hand.hover();
        thread::sleep(Duration::from_millis(100));
        Hand::release();
    });

    assert_eq!(events, []);
    assert_eq!(stage.received(), <[PathBuf; 0]>::default());
}

#[test]
fn the_shell_takes_the_picture() {
    let stage = Stage::new("picture");
    let data = data::files(&[stage.file("cat.png")]).unwrap();
    let image = DragImage::new(2, 1, 1.0, (4, 4), vec![255; 8]).unwrap();

    let result = picture::attach(&image, &data);

    assert_eq!(result, Ok(()));
}

#[test]
fn a_missing_file_is_an_error() {
    let stage = Stage::new("missing");
    let files = [stage.file("cat.png"), stage.folder.join("gone.png")];

    let result = stage.source.as_ref().unwrap().start(&files, None);

    let Err(DragError::Setup(text)) = result else {
        panic!("the missing file was accepted");
    };
    assert!(text.contains("gone.png"), "{text}");
}

#[test]
fn a_window_of_another_thread_is_refused() {
    let window = TestWindow::new(SOURCE);
    let handle = window.0;

    let refused = thread::spawn(move || guest(handle, Box::new(|_, _| {})).is_err());

    assert!(refused.join().unwrap());
}
