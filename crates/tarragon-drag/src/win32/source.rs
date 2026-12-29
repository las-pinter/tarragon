//! Decides during a drag whether it goes on, drops, or ends.
#![expect(
    unsafe_code,
    clippy::inline_always,
    clippy::ref_as_ptr,
    reason = "`implement` generates such code"
)]

use std::cell::Cell;
use std::rc::Rc;

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, HWND, POINT, S_OK,
};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_NONE, IDropSource, IDropSource_Impl};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, WindowFromPoint,
};
use windows::core::{BOOL, HRESULT, implement};

use super::Shared;
use crate::{DragEvent, DragId};

// Not agile, because the fields belong to one thread.
#[implement(IDropSource, Agile = false)]
pub(super) struct Source {
    shared: Rc<Shared>,
    id: DragId,
    /// What the target under the pointer would do with the files.
    effect: Cell<DROPEFFECT>,
    dropped: Cell<bool>,
}

impl Source {
    pub(super) fn new(shared: Rc<Shared>, id: DragId) -> Self {
        Self {
            shared,
            id,
            effect: Cell::new(DROPEFFECT_NONE),
            dropped: Cell::new(false),
        }
    }

    pub(super) fn dropped(&self) -> bool {
        self.dropped.get()
    }

    /// Reports the drop once.
    pub(super) fn report_drop(&self) {
        if !self.dropped.replace(true) {
            self.shared.tell(self.id, DragEvent::Dropped);
        }
    }
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() || self.shared.closed.get() {
            return DRAGDROP_S_CANCEL;
        }
        if keys.contains(MK_LBUTTON) {
            return S_OK;
        }
        // winit makes its window a drop target, so the app would get its own
        // files back.
        if pointer_is_over(self.shared.window) {
            return DRAGDROP_S_CANCEL;
        }
        // The target may take long to answer the drop, so report it now.
        if self.effect.get() != DROPEFFECT_NONE {
            self.report_drop();
        }
        DRAGDROP_S_DROP
    }

    fn GiveFeedback(&self, effect: DROPEFFECT) -> HRESULT {
        self.effect.set(effect);
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[expect(unsafe_code, reason = "system calls")]
fn pointer_is_over(window: HWND) -> bool {
    let mut point = POINT::default();
    // SAFETY: `point` is valid for the write. The other calls take plain
    // values and accept a null window.
    unsafe {
        GetCursorPos(&raw mut point).is_ok()
            && GetAncestor(WindowFromPoint(point), GA_ROOT) == window
    }
}
