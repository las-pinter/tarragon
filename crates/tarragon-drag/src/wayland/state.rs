//! The Wayland objects of the guest and their events.

use std::sync::Arc;

use wayland_client::globals::{BindError, GlobalList, GlobalListContents};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::WlDataOffer;
use wayland_client::protocol::wl_data_source::{self, WlDataSource};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use super::drags::{self, Drags, drop_action};
use super::icon::{Icon, IconMaker};
use super::send::send;
use crate::{DragEvent, DragId, DragImage, DropAction, OnEvent};

const URI_LIST: &str = "text/uri-list";
/// `BTN_LEFT` from the Linux input event codes.
const LEFT_BUTTON: u32 = 0x110;

type Drag = drags::Drag<WlDataSource, Icon>;

fn destroy(drag: Drag) {
    drag.source.destroy();
    if let Some(icon) = drag.picture {
        icon.destroy();
    }
}

/// The objects that the guest owns on winit's connection.
pub(super) struct State {
    surface: WlSurface,
    seat: WlSeat,
    pointer: Option<WlPointer>,
    manager: WlDataDeviceManager,
    device: WlDataDevice,
    icons: IconMaker,
    drags: Drags<WlDataSource, Icon>,
    /// Offers from other clients. The guest never uses them, but it has to
    /// destroy them.
    selection_offer: Option<WlDataOffer>,
    drag_offer: Option<WlDataOffer>,
    on_event: OnEvent,
}

impl State {
    pub(super) fn new(
        globals: &GlobalList,
        queue: &QueueHandle<Self>,
        surface: WlSurface,
        on_event: OnEvent,
    ) -> Result<Self, BindError> {
        let seat: WlSeat = globals.bind(queue, 5..=7, ())?;
        // Version 3 added the drop actions and the event for a finished drop.
        let manager: WlDataDeviceManager = globals.bind(queue, 3..=3, ())?;
        let icons = IconMaker::new(globals, queue)?;
        let device = manager.get_data_device(&seat, queue, ());
        Ok(Self {
            icons,
            surface,
            seat,
            pointer: None,
            manager,
            device,
            drags: Drags::new(),
            selection_offer: None,
            drag_offer: None,
            on_event,
        })
    }

    /// Starts a drag with the serial of the press that is down.
    pub(super) fn start(
        &mut self,
        queue: &QueueHandle<Self>,
        id: DragId,
        list: String,
        image: Option<&DragImage>,
    ) {
        let Some(serial) = self.drags.take_press() else {
            (self.on_event)(id, DragEvent::NotPressed);
            return;
        };
        let source = self.manager.create_data_source(queue, ());
        source.offer(URI_LIST.into());
        source.set_actions(DndAction::Copy | DndAction::Move | DndAction::Ask);
        // Without shared memory the drag still works, only with no picture.
        let icon = image.and_then(|image| {
            self.icons
                .make(queue, image)
                .inspect_err(|error| tracing::warn!("cannot show the drag picture: {error}"))
                .ok()
        });
        self.device.start_drag(
            Some(&source),
            &self.surface,
            icon.as_ref().map(Icon::surface),
            serial,
        );
        if let Some(icon) = &icon {
            icon.show();
        }
        let stale = self.drags.begin(Drag::new(id, source, list, icon));
        self.end(stale, DragEvent::Cancelled);
    }

    /// Reports every drag as failed, after the connection has failed.
    pub(super) fn fail_all(&mut self) {
        for drag in self.drags.take_all() {
            self.end(Some(drag), DragEvent::Failed);
        }
    }

    /// Gives every object back to the compositor.
    pub(super) fn release(mut self) -> OnEvent {
        for drag in self.drags.take_all() {
            destroy(drag);
        }
        self.icons.release();
        for offer in [self.selection_offer, self.drag_offer]
            .into_iter()
            .flatten()
        {
            offer.destroy();
        }
        self.device.release();
        if let Some(pointer) = self.pointer {
            pointer.release();
        }
        self.seat.release();
        self.on_event
    }

    /// Destroys a drag that was taken out of the list and reports its end.
    fn end(&self, drag: Option<Drag>, event: DragEvent) {
        if let Some(drag) = drag {
            let id = drag.id;
            destroy(drag);
            (self.on_event)(id, event);
        }
    }
}

/// Keeps `new` and destroys the offer that it replaces.
fn replace_offer(slot: &mut Option<WlDataOffer>, new: Option<WlDataOffer>) {
    if let Some(old) = std::mem::replace(slot, new) {
        old.destroy();
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(
        state: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
        else {
            return;
        };
        // Asking for a pointer that the seat does not have is a protocol error.
        if !capabilities.contains(Capability::Pointer) {
            state.drags.leave();
            if let Some(pointer) = state.pointer.take() {
                pointer.release();
            }
        } else if state.pointer.is_none() {
            state.pointer = Some(seat.get_pointer(queue, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Button {
                serial,
                button: LEFT_BUTTON,
                state: WEnum::Value(button),
                ..
            } => {
                if button == ButtonState::Pressed {
                    state.drags.press(serial);
                } else {
                    let refused = state.drags.release();
                    state.end(refused, DragEvent::NotPressed);
                }
            }
            wl_pointer::Event::Leave { .. } => state.drags.leave(),
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, ()> for State {
    fn event(
        state: &mut Self,
        source: &WlDataSource,
        event: wl_data_source::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } if mime_type == URI_LIST => {
                if let Some(drag) = state.drags.find(source) {
                    send(fd, Arc::clone(&drag.list));
                }
            }
            wl_data_source::Event::Action {
                dnd_action: WEnum::Value(action),
            } => {
                if let Some(drag) = state.drags.find(source) {
                    drag.action = drop_action(action);
                }
            }
            wl_data_source::Event::DndDropPerformed => {
                if let Some((id, icon)) = state.drags.dropped(source) {
                    if let Some(icon) = icon {
                        icon.destroy();
                    }
                    (state.on_event)(id, DragEvent::Dropped);
                }
            }
            wl_data_source::Event::DndFinished => {
                let drag = state.drags.take(source);
                let action = drag
                    .as_ref()
                    .map_or(DropAction::Unknown, |drag| drag.action);
                state.end(drag, DragEvent::Finished(action));
            }
            wl_data_source::Event::Cancelled => {
                let drag = state.drags.take(source);
                state.end(drag, DragEvent::Cancelled);
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Selection { id } => {
                replace_offer(&mut state.selection_offer, id);
            }
            wl_data_device::Event::Enter { id, .. } => replace_offer(&mut state.drag_offer, id),
            wl_data_device::Event::Leave | wl_data_device::Event::Drop => {
                replace_offer(&mut state.drag_offer, None);
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(State: ignore WlDataOffer);
delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: WlCompositor);
delegate_noop!(State: ignore WlSurface);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: WlShmPool);
// One buffer serves one drag and is never written again, so its release does
// not matter.
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: WpViewporter);
delegate_noop!(State: WpViewport);
