//! Drags files on Windows through the shell.
//!
//! `SHDoDragDrop` runs a message loop of its own and returns when the drag has
//! ended. The window keeps drawing, because that loop serves its messages too.
//! The call must not run inside the drawing code, or the loop would enter it a
//! second time. So [`Worker::start`] only posts a message to a hidden helper
//! window, and the drag runs when the event loop delivers it.

mod data;
mod picture;
mod source;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE, IDropSource, OleInitialize,
    OleUninitialize,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::SHDoDragDrop;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowThreadProcessId, HWND_MESSAGE, PostMessageW, RegisterClassW, SetWindowLongPtrW,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WNDCLASSW,
};
use windows::core::{ComObject, PCWSTR, w};

use crate::{DragError, DragEvent, DragId, DragImage, DropAction, OnEvent, setup};
use source::Source;

/// Tells the helper window that a request waits.
const START: u32 = WM_APP;

const HELPER_CLASS: PCWSTR = w!("tarragon-drag-helper");

/// One reference to OLE on this thread. The pointer type keeps it there.
struct Ole(PhantomData<*const ()>);

impl Ole {
    #[expect(unsafe_code, reason = "a system call")]
    fn new() -> Result<Self, DragError> {
        // SAFETY: the type is not `Send`, so `drop` balances the call on the
        // same thread.
        unsafe { OleInitialize(None) }.map_err(setup)?;
        Ok(Self(PhantomData))
    }
}

impl Drop for Ole {
    #[expect(unsafe_code, reason = "a system call")]
    fn drop(&mut self) {
        // SAFETY: balances the call in `new`.
        unsafe { OleUninitialize() };
    }
}

struct Request {
    id: DragId,
    data: IDataObject,
}

/// What the helper window and a running drag need. A drag keeps it alive when
/// the window's end goes away in the middle.
struct Shared {
    /// The window that the files are dragged out of.
    window: HWND,
    on_event: OnEvent,
    requests: RefCell<VecDeque<Request>>,
    running: Cell<bool>,
    /// The window's end is gone. A running drag has to end.
    closed: Cell<bool>,
    // The data objects above need OLE, so it is dropped last.
    _ole: Ole,
}

/// The window's end. Its handles tie it to the thread of the window.
pub(crate) struct Worker {
    helper: HWND,
    shared: Rc<Shared>,
}

/// Prepares drags out of `window`, which must belong to the calling thread.
#[expect(unsafe_code, reason = "system calls")]
pub(crate) fn guest(window: isize, on_event: OnEvent) -> Result<Worker, DragError> {
    let window = HWND(window as *mut _);
    // SAFETY: both calls take plain values. A stale handle gives zero.
    let same_thread = unsafe { GetWindowThreadProcessId(window, None) == GetCurrentThreadId() };
    if !same_thread {
        return Err(setup("the window belongs to another thread"));
    }
    let shared = Rc::new(Shared {
        window,
        on_event,
        requests: RefCell::default(),
        running: Cell::new(false),
        closed: Cell::new(false),
        _ole: Ole::new()?,
    });
    let helper = helper_window()?;
    // SAFETY: the helper window is new and belongs to this thread. `Worker`
    // destroys it before it lets go of `shared`.
    unsafe { SetWindowLongPtrW(helper, GWLP_USERDATA, Rc::as_ptr(&shared) as isize) };
    Ok(Worker { helper, shared })
}

/// A window that is never shown and only receives messages.
#[expect(unsafe_code, reason = "system calls")]
fn helper_window() -> Result<HWND, DragError> {
    // SAFETY: the class name and the window procedure live as long as the
    // program. `RegisterClassW` fails when the class exists already, which
    // leaves the first one in place. The window has no creation data.
    unsafe {
        let module = GetModuleHandleW(None).map_err(setup)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module,
            lpszClassName: HELPER_CLASS,
            ..Default::default()
        };
        RegisterClassW(&raw const class);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            HELPER_CLASS,
            PCWSTR::null(),
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module),
            None,
        )
    }
    .map_err(setup)
}

#[expect(unsafe_code, reason = "the system calls it with raw values")]
extern "system" fn on_message(
    helper: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message != START {
        // SAFETY: passes on the values that the system gave.
        return unsafe { DefWindowProcW(helper, message, wparam, lparam) };
    }
    // SAFETY: only reads a number that belongs to the window.
    let shared = unsafe { GetWindowLongPtrW(helper, GWLP_USERDATA) } as *const Shared;
    if !shared.is_null() {
        // SAFETY: `guest` made the pointer from an `Rc` that `Worker` holds
        // until it has destroyed this window. The new reference keeps the
        // value when `Worker` is dropped during the drag.
        let shared = unsafe {
            Rc::increment_strong_count(shared);
            Rc::from_raw(shared)
        };
        drag_next(&shared);
    }
    LRESULT(0)
}

/// Runs the drag that has waited longest. Returns when it has ended.
fn drag_next(shared: &Rc<Shared>) {
    let request = shared.requests.borrow_mut().pop_front();
    let Some(Request { id, data }) = request else {
        return;
    };
    if shared.running.get() {
        // The loop of the running drag has delivered the message.
        shared.tell(id, DragEvent::Cancelled);
        return;
    }
    if !left_button_is_down() {
        shared.tell(id, DragEvent::NotPressed);
        return;
    }
    shared.running.set(true);
    let result = drag(shared, id, &data);
    shared.running.set(false);
    let end = match result {
        Ok(Some(action)) => DragEvent::Finished(action),
        Ok(None) => DragEvent::Cancelled,
        Err(error) => {
            tracing::warn!(%error, "the drag failed");
            DragEvent::Failed
        }
    };
    shared.tell(id, end);
}

/// Returns what the target did, or `None` when nothing took the files.
///
/// The files stay in place whatever the target answers. A target that answers
/// "move" may expect the source to delete them, and that could lose a file.
#[expect(unsafe_code, reason = "a system call")]
fn drag(
    shared: &Rc<Shared>,
    id: DragId,
    data: &IDataObject,
) -> windows::core::Result<Option<DropAction>> {
    let source = ComObject::new(Source::new(Rc::clone(shared), id));
    let effects = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
    // SAFETY: the window and OLE belong to this thread, and both objects live
    // until the call returns.
    let effect = unsafe {
        SHDoDragDrop(
            Some(shared.window),
            data,
            &source.to_interface::<IDropSource>(),
            effects,
        )
    }?;
    if effect != DROPEFFECT_NONE {
        source.report_drop();
    }
    if !source.dropped() {
        return Ok(None);
    }
    // Explorer answers "none" after it has moved the files itself, and names
    // the move in the data object.
    Ok([effect, data::logical_effect(data)]
        .into_iter()
        .find_map(action))
}

fn action(effect: windows::Win32::System::Ole::DROPEFFECT) -> Option<DropAction> {
    [
        (DROPEFFECT_COPY, DropAction::Copy),
        (DROPEFFECT_MOVE, DropAction::Move),
        (DROPEFFECT_LINK, DropAction::Link),
    ]
    .into_iter()
    .find_map(|(bit, action)| effect.contains(bit).then_some(action))
}

/// The state at the message that runs now, with swapped buttons respected.
#[expect(unsafe_code, reason = "a system call")]
fn left_button_is_down() -> bool {
    // SAFETY: takes a plain value. The sign bit means "down".
    unsafe { GetKeyState(i32::from(VK_LBUTTON.0)) < 0 }
}

impl Shared {
    fn tell(&self, id: DragId, event: DragEvent) {
        if !self.closed.get() {
            (self.on_event)(id, event);
        }
    }
}

impl Worker {
    /// Asks the helper window to drag `paths`.
    #[expect(unsafe_code, reason = "a system call")]
    pub(crate) fn start(
        &self,
        id: DragId,
        paths: &[PathBuf],
        image: Option<DragImage>,
    ) -> Result<(), DragError> {
        let data = data::files(paths)?;
        if let Some(image) = image
            && let Err(error) = picture::attach(&image, &data)
        {
            tracing::warn!(%error, "the drag has no picture");
        }
        self.shared
            .requests
            .borrow_mut()
            .push_back(Request { id, data });
        // SAFETY: the helper window exists as long as `self`.
        let posted = unsafe { PostMessageW(Some(self.helper), START, WPARAM(0), LPARAM(0)) };
        if posted.is_err() {
            self.shared.requests.borrow_mut().pop_back();
        }
        posted.map_err(setup)
    }
}

impl Drop for Worker {
    /// A running drag ends with the next movement or key.
    #[expect(unsafe_code, reason = "a system call")]
    fn drop(&mut self) {
        self.shared.closed.set(true);
        // SAFETY: the window belongs to this thread. The system throws away
        // the messages that still wait for it.
        if let Err(error) = unsafe { DestroyWindow(self.helper) } {
            tracing::warn!(%error, "cannot remove the helper window for drags");
            // SAFETY: as above. A window that stays must not use `shared`.
            unsafe { SetWindowLongPtrW(self.helper, GWLP_USERDATA, 0) };
        }
    }
}
