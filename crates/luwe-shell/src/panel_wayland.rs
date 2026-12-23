//! Dedicated panel Wayland attach (C-220 / C-222).
//!
//! The domain host publishes `luwe_shell_panel_v1` only on the panel
//! connection. The Shell binds the realized GTK surface for the target output
//! window to the one-time host binding id; `attached` is not `mapped`, which
//! still arrives only through the authoritative output view.

use gtk4::glib::translate::ToGlibPtr;
use gtk4::prelude::*;
use luwe_shell_core::architecture::login_input::{Endpoint, Id};
use std::cell::RefCell;
use std::collections::BTreeMap;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::wl_registry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};

pub mod protocol {
    #![allow(dead_code, non_upper_case_globals, unused_imports)]

    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/luwe-shell-panel-v1.xml");
    }

    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/luwe-shell-panel-v1.xml");
}

use protocol::luwe_shell_panel_v1::{self, LuweShellPanelV1};

#[link(name = "gtk-4")]
extern "C" {
    fn gdk_wayland_surface_get_wl_surface(
        surface: *mut gtk4::gdk::ffi::GdkSurface,
    ) -> *mut std::ffi::c_void;
    fn gdk_wayland_display_get_wl_display(
        display: *mut gtk4::gdk::ffi::GdkDisplay,
    ) -> *mut std::ffi::c_void;
}

#[derive(Default)]
struct PanelState {
    attached: Vec<wayland_client::backend::ObjectId>,
    denied: Vec<(wayland_client::backend::ObjectId, String)>,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for PanelState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_registry::WlRegistry,
        _event: wl_registry::Event,
        _data: &GlobalListContents,
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<LuweShellPanelV1, ()> for PanelState {
    fn event(
        state: &mut Self,
        _proxy: &LuweShellPanelV1,
        event: luwe_shell_panel_v1::Event,
        _data: &(),
        _connection: &Connection,
        _queue: &QueueHandle<Self>,
    ) {
        match event {
            luwe_shell_panel_v1::Event::Attached { surface } => {
                state.attached.push(surface.id());
            }
            luwe_shell_panel_v1::Event::Denied { surface, reason } => {
                state.denied.push((surface.id(), reason));
            }
        }
    }
}

fn binding_bytes(id: &Id) -> Option<Vec<u8>> {
    let text = id.as_str();
    if text.len() != 32 {
        return None;
    }
    let mut bytes = Vec::with_capacity(16);
    for pair in text.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).ok()?;
        bytes.push(u8::from_str_radix(pair, 16).ok()?);
    }
    Some(bytes)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelAttachOutcome {
    Attached,
    Denied(String),
    Unavailable,
}

type DisplayKey = (String, String);

thread_local! {
    static PANEL_DISPLAYS: RefCell<BTreeMap<DisplayKey, gtk4::gdk::Display>> =
        const { RefCell::new(BTreeMap::new()) };
}

fn display_key(endpoint: &Endpoint) -> DisplayKey {
    (
        endpoint.socket_path.clone(),
        endpoint.generation.as_str().to_string(),
    )
}

fn close_stale_displays(active: &[DisplayKey]) {
    PANEL_DISPLAYS.with(|displays| {
        let mut displays = displays.borrow_mut();
        let stale: Vec<DisplayKey> = displays
            .keys()
            .filter(|key| !active.contains(key))
            .cloned()
            .collect();
        for key in stale {
            if let Some(display) = displays.remove(&key) {
                display.close();
            }
        }
    });
}

/// Opens the dedicated panel Wayland connection registered by the domain
/// host. The result is cached by `(socket_path, generation)`; a failed or
/// non-Wayland connection closes immediately and never falls back to the
/// application display.
pub fn display_for_endpoint(endpoint: &Endpoint) -> Option<gtk4::gdk::Display> {
    if endpoint.validate().is_err() {
        return None;
    }
    let key = display_key(endpoint);
    if let Some(display) = PANEL_DISPLAYS.with(|displays| displays.borrow().get(&key).cloned()) {
        if !display.is_closed() && display.type_().name() == "GdkWaylandDisplay" {
            return Some(display);
        }
        PANEL_DISPLAYS.with(|displays| {
            if let Some(stale) = displays.borrow_mut().remove(&key) {
                stale.close();
            }
        });
    }
    let display = gtk4::gdk::Display::open(Some(&endpoint.socket_path))?;
    if display.type_().name() != "GdkWaylandDisplay" {
        display.close();
        return None;
    }
    PANEL_DISPLAYS.with(|displays| {
        displays.borrow_mut().insert(key, display.clone());
    });
    Some(display)
}

pub fn sync_panel_displays(endpoints: &[Endpoint]) {
    let active: Vec<DisplayKey> = endpoints.iter().map(display_key).collect();
    close_stale_displays(&active);
}

fn registered_display(endpoint: &Endpoint) -> Option<gtk4::gdk::Display> {
    let key = display_key(endpoint);
    PANEL_DISPLAYS.with(|displays| displays.borrow().get(&key).cloned())
}

/// Sends `luwe_shell_panel_v1.attach` on the registered panel Wayland
/// connection. `Attached` is returned only for this exact surface.
pub fn attach_panel_surface(
    surface: &gtk4::gdk::Surface,
    binding_id: &Id,
    endpoint: &Endpoint,
) -> PanelAttachOutcome {
    let display = surface.display();
    if display.type_().name() != "GdkWaylandDisplay" {
        return PanelAttachOutcome::Unavailable;
    }
    if registered_display(endpoint).as_ref() != Some(&display) {
        return PanelAttachOutcome::Unavailable;
    }
    let wl_surface_ptr = unsafe { gdk_wayland_surface_get_wl_surface(surface.to_glib_none().0) };
    let wl_display_ptr = unsafe { gdk_wayland_display_get_wl_display(display.to_glib_none().0) };
    if wl_surface_ptr.is_null() || wl_display_ptr.is_null() {
        return PanelAttachOutcome::Unavailable;
    }
    let backend =
        unsafe { wayland_client::backend::Backend::from_foreign_display(wl_display_ptr.cast()) };
    let connection = Connection::from_backend(backend);
    let surface_id = unsafe {
        wayland_client::backend::ObjectId::from_ptr(WlSurface::interface(), wl_surface_ptr.cast())
    };
    let Ok(surface_id) = surface_id else {
        return PanelAttachOutcome::Unavailable;
    };
    let Ok(wl_surface) = WlSurface::from_id(&connection, surface_id.clone()) else {
        return PanelAttachOutcome::Unavailable;
    };
    let Ok((globals, mut queue)) = registry_queue_init::<PanelState>(&connection) else {
        return PanelAttachOutcome::Unavailable;
    };
    let Ok(panel) = globals.bind::<LuweShellPanelV1, PanelState, _>(&queue.handle(), 1..=1, ())
    else {
        return PanelAttachOutcome::Unavailable;
    };
    let Some(binding) = binding_bytes(binding_id) else {
        return PanelAttachOutcome::Unavailable;
    };
    panel.attach(&wl_surface, binding);
    if connection.flush().is_err() {
        return PanelAttachOutcome::Unavailable;
    }
    let mut state = PanelState::default();
    if queue.roundtrip(&mut state).is_err() {
        return PanelAttachOutcome::Unavailable;
    }
    if let Some((_, reason)) = state.denied.iter().find(|(id, _)| *id == surface_id) {
        return PanelAttachOutcome::Denied(reason.clone());
    }
    if state.attached.contains(&surface_id) {
        return PanelAttachOutcome::Attached;
    }
    PanelAttachOutcome::Unavailable
}
