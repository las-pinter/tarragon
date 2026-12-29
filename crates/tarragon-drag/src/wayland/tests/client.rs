//! A small Wayland client with one window. It plays the application that is
//! dragged from, and the one that is dropped on.

use std::fs::File;
use std::os::fd::AsFd as _;

use rustix::event::Timespec;
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_pointer::{self, ButtonState, WlPointer};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::{self, Capability, WlSeat};
use wayland_client::protocol::wl_shm::{Format, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::{Dispatch, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::*;

pub(super) const URI_LIST: &str = "text/uri-list";
const LEFT_BUTTON: u32 = 0x110;
/// How long one look for events waits.
const TICK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 2_000_000,
};

/// What the compositor has told the client so far.
pub(super) struct Seen {
    pub(super) surface: WlSurface,
    shm: WlShm,
    /// The size of the window that the compositor asked for last.
    asked: (i32, i32),
    /// The size of the picture that the window shows.
    pub(super) shown: (i32, i32),
    pointer: Option<WlPointer>,
    /// Where the pointer is, while it is over the window.
    pub(super) place: Option<(f64, f64)>,
    pub(super) presses: usize,
    /// What the client does with files that are dragged over it.
    pub(super) wants: DndAction,
    offer: Option<WlDataOffer>,
    /// The actions that the source of the last offer allows.
    pub(super) offered: DndAction,
    pub(super) files_are_over: bool,
    /// Every drop, in order.
    pub(super) drops: Vec<WlDataOffer>,
}

pub(super) struct Client {
    pub(super) connection: Connection,
    queue: EventQueue<Seen>,
    pub(super) seen: Seen,
    mouse: ZwlrVirtualPointerV1,
    seat: WlSeat,
    data: WlDataDeviceManager,
}

impl Client {
    /// Opens a window that takes no drops.
    pub(super) fn new(connection: Connection) -> Self {
        let (globals, queue) = registry_queue_init::<Seen>(&connection).unwrap();
        let handle = queue.handle();
        let compositor: WlCompositor = globals.bind(&handle, 4..=4, ()).unwrap();
        let shell: XdgWmBase = globals.bind(&handle, 1..=1, ()).unwrap();
        let seat: WlSeat = globals.bind(&handle, 5..=5, ()).unwrap();
        let data = globals.bind(&handle, 3..=3, ()).unwrap();
        let mice: ZwlrVirtualPointerManagerV1 = globals.bind(&handle, 1..=1, ()).unwrap();
        let surface = compositor.create_surface(&handle, ());
        shell
            .get_xdg_surface(&surface, &handle, ())
            .get_toplevel(&handle, ());
        // The compositor answers with the size of the window.
        surface.commit();
        let seen = Seen {
            surface,
            shm: globals.bind(&handle, 1..=1, ()).unwrap(),
            asked: (0, 0),
            shown: (0, 0),
            pointer: None,
            place: None,
            presses: 0,
            wants: DndAction::Copy,
            offer: None,
            offered: DndAction::None,
            files_are_over: false,
            drops: Vec::new(),
        };
        Self {
            mouse: mice.create_virtual_pointer(None, &handle, ()),
            connection,
            queue,
            seen,
            seat,
            data,
        }
    }

    pub(super) fn take_drops(&self) {
        let queue = self.queue.handle();
        self.data.get_data_device(&self.seat, &queue, ());
    }

    /// Handles the events that are there, or that arrive within a tick.
    pub(super) fn pump(&mut self) {
        self.queue.dispatch_pending(&mut self.seen).unwrap();
        self.connection.flush().unwrap();
        if let Some(guard) = self.queue.prepare_read() {
            let readable = {
                let socket = guard.connection_fd();
                let mut fds = [PollFd::new(&socket, PollFlags::IN)];
                poll(&mut fds, Some(&TICK)).unwrap() > 0
            };
            if readable {
                match guard.read() {
                    // The guest may have read the events first.
                    Err(error) if !would_block(&error) => panic!("{error}"),
                    _ => {}
                }
            }
        }
        self.queue.dispatch_pending(&mut self.seen).unwrap();
    }

    /// Waits until the compositor has handled every request so far. It fails
    /// when one of them was wrong.
    pub(super) fn sync(&mut self) {
        self.queue.roundtrip(&mut self.seen).unwrap();
    }

    pub(super) fn move_mouse(&self, (x, y): (u32, u32)) {
        let (width, height) = SCREEN;
        self.mouse.motion_absolute(0, x, y, width, height);
        self.mouse.frame();
        self.connection.flush().unwrap();
    }

    pub(super) fn button(&self, state: ButtonState) {
        self.mouse.button(0, LEFT_BUTTON, state);
        self.mouse.frame();
        self.connection.flush().unwrap();
    }
}

impl Seen {
    /// Shows a black picture of the size that the compositor asked for.
    fn show(&mut self, queue: &QueueHandle<Self>) {
        // Zero leaves the size to the client.
        let (width, height) = (self.asked.0.max(1), self.asked.1.max(1));
        let bytes = width * height * 4;
        let file = File::from(memfd_create("tarragon-drag-test", MemfdFlags::CLOEXEC).unwrap());
        file.set_len(u64::try_from(bytes).unwrap()).unwrap();
        let pool = self.shm.create_pool(file.as_fd(), bytes, queue, ());
        let buffer = pool.create_buffer(0, width, height, width * 4, Format::Xrgb8888, queue, ());
        pool.destroy();
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        self.surface.commit();
        self.shown = self.asked;
    }
}

impl Dispatch<XdgWmBase, ()> for Seen {
    fn event(
        _: &mut Self,
        shell: &XdgWmBase,
        event: xdg_wm_base::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            shell.pong(serial);
        }
    }
}

impl Dispatch<XdgToplevel, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &XdgToplevel,
        event: xdg_toplevel::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { width, height, .. } = event {
            seen.asked = (width, height);
        }
    }
}

impl Dispatch<XdgSurface, ()> for Seen {
    fn event(
        seen: &mut Self,
        surface: &XdgSurface,
        event: xdg_surface::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
            seen.show(queue);
        }
    }
}

impl Dispatch<WlSeat, ()> for Seen {
    fn event(
        seen: &mut Self,
        seat: &WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(capabilities),
        } = event
            && capabilities.contains(Capability::Pointer)
            && seen.pointer.is_none()
        {
            seen.pointer = Some(seat.get_pointer(queue, ()));
        }
    }
}

impl Dispatch<WlPointer, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter {
                surface_x: x,
                surface_y: y,
                ..
            }
            | wl_pointer::Event::Motion {
                surface_x: x,
                surface_y: y,
                ..
            } => seen.place = Some((x, y)),
            wl_pointer::Event::Leave { .. } => seen.place = None,
            wl_pointer::Event::Button {
                state: WEnum::Value(ButtonState::Pressed),
                ..
            } => seen.presses += 1,
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                offer.accept(serial, Some(URI_LIST.into()));
                offer.set_actions(seen.wants, seen.wants);
                seen.offer = Some(offer);
                seen.files_are_over = true;
            }
            wl_data_device::Event::Drop => seen.drops.extend(seen.offer.take()),
            wl_data_device::Event::Leave => {
                seen.files_are_over = false;
                if let Some(offer) = seen.offer.take() {
                    offer.destroy();
                }
            }
            _ => {}
        }
    }

    event_created_child!(Seen, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, ()),
    ]);
}

impl Dispatch<WlRegistry, GlobalListContents> for Seen {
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

impl Dispatch<WlDataOffer, ()> for Seen {
    fn event(
        seen: &mut Self,
        _: &WlDataOffer,
        event: wl_data_offer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::SourceActions {
            source_actions: WEnum::Value(actions),
        } = event
        {
            seen.offered = actions;
        }
    }
}

delegate_noop!(Seen: WlDataDeviceManager);
delegate_noop!(Seen: WlCompositor);
delegate_noop!(Seen: ignore WlSurface);
delegate_noop!(Seen: ignore WlShm);
delegate_noop!(Seen: WlShmPool);
delegate_noop!(Seen: ignore WlBuffer);
delegate_noop!(Seen: ZwlrVirtualPointerManagerV1);
delegate_noop!(Seen: ZwlrVirtualPointerV1);
