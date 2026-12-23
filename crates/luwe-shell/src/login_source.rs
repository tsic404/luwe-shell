//! Startup source boundary for the formal login (C-218–C-222).
//!
//! The production source reads the supervised startup channel and connects
//! the registered domain-host and capture endpoints. Tests replace this
//! boundary before the window is built; nothing mutates `AppState` after
//! startup to simulate an endpoint.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use gtk4::gdk;
use luwe_shell_core::architecture::assembly::DefaultAssembly;
use luwe_shell_core::architecture::login_input::{
    ConnectionScope, Context, Counter, Edge, Endpoint, Id, LoginAction, LoginInputState, ObjectId,
    OutputViewRecord, PanelReceipt, Reason, Rect, Ref, Startup, Target,
};
use luwe_shell_core::intent::InteractionContext;

use crate::capture::{CaptureCapabilities, CaptureEvent, CaptureProvider};
use crate::formal::VerifiedOutput;
use crate::panel_wayland::PanelAttachOutcome;
use luwe_shell_core::model::CaptureCapability;

#[allow(clippy::large_enum_variant)]
pub enum StartupInput {
    /// The formal supervised login path. The source is constructed before the
    /// window exists and is passed through the same startup assembly path.
    Login(LoginRuntime),
    /// Explicit demo/screenshot fixture input. Never selected by
    /// `Scenario::Ready`; only by the capture path or tests.
    Demo {
        outputs: Option<Vec<VerifiedOutput>>,
        width_override: bool,
        capture_provider: Option<Box<dyn CaptureProvider>>,
    },
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum LoginEvent {
    Startup(Option<Startup>),
    OutputView(OutputViewRecord),
    Resync {
        context: luwe_shell_core::architecture::login_input::Context,
        host_generation: Id,
    },
    HostBound {
        scope: ConnectionScope,
        seq: u64,
        host: Ref,
        binding_id: Id,
        expires_at_ns: Counter,
    },
    HostRejected {
        scope: ConnectionScope,
        seq: u64,
        reason: Reason,
    },
    ReserveGranted {
        scope: ConnectionScope,
        seq: u64,
        request_id: Id,
        expires_at_ns: Counter,
    },
    ReserveRejected {
        scope: ConnectionScope,
        seq: u64,
        reason: Reason,
    },
    PanelReceipt {
        scope: ConnectionScope,
        receipt: PanelReceipt,
    },
    SetReservationFailed {
        scope: ConnectionScope,
        output_id: String,
        owner: ObjectId,
        request_id: Id,
        expected_layout_revision: Counter,
        reason: Reason,
    },
    CapabilitiesChanged,
}

pub trait LoginSource {
    fn initial_startup(&self) -> Option<Startup> {
        None
    }

    fn initial_views(&self) -> Vec<OutputViewRecord> {
        Vec::new()
    }

    fn take_events(&mut self) -> Vec<LoginEvent>;

    #[allow(clippy::too_many_arguments)]
    fn prepare_host(
        &mut self,
        scope: &ConnectionScope,
        seq: u64,
        target: &Target,
        window: &ObjectId,
        owner: &ObjectId,
        rect: Rect,
        expected_layout_revision: Counter,
    );

    #[allow(clippy::too_many_arguments)]
    fn attach_host(
        &mut self,
        scope: &ConnectionScope,
        output_id: &str,
        window: &ObjectId,
        host: &Ref,
        binding_id: &Id,
        panel_wayland: &Endpoint,
        surface: Option<&gdk::Surface>,
    ) -> PanelAttachOutcome;

    fn panel_display(&mut self, endpoint: &Endpoint) -> Option<gdk::Display> {
        crate::panel_wayland::display_for_endpoint(endpoint)
    }

    fn reserve_panel(
        &mut self,
        scope: &ConnectionScope,
        seq: u64,
        target: &Target,
        owner: &ObjectId,
        expected_layout_revision: Counter,
    );

    #[allow(clippy::too_many_arguments)]
    fn set_panel_reservation(
        &mut self,
        scope: &ConnectionScope,
        output_id: &str,
        target: &Target,
        owner: &ObjectId,
        expected_layout_revision: Counter,
        request_id: &Id,
        edge: Edge,
        pixels: u32,
    );

    fn capture_capabilities(&self) -> Option<CaptureCapabilities> {
        None
    }

    /// True when capabilities come from the startup registration rather than
    /// from model-driven events. StartupChannelSource and the formal
    /// registration tests use the startup registration.
    fn derives_capture_from_startup(&self) -> bool {
        false
    }

    fn request_screenshot(&mut self, _context: &InteractionContext, _request_id: u64) {}

    fn start_recording(&mut self, _context: &InteractionContext, _request_id: u64) {}

    fn stop_recording(
        &mut self,
        _context: &InteractionContext,
        _session_id: Option<&str>,
        _request_id: u64,
    ) {
    }

    fn open_screenshot(&mut self, _context: &InteractionContext, _location: &str) {}

    fn take_capture_events(&mut self) -> Vec<CaptureEvent> {
        Vec::new()
    }
}

pub struct SharedLoginCapture {
    source: Rc<RefCell<Box<dyn LoginSource>>>,
    availability: Rc<RefCell<BTreeMap<Context, (bool, bool)>>>,
}

impl CaptureProvider for SharedLoginCapture {
    fn capabilities(&self, context: Option<&Context>) -> Option<CaptureCapabilities> {
        if let Some(capabilities) = self.source.borrow().capture_capabilities() {
            return Some(capabilities);
        }
        if !self.source.borrow().derives_capture_from_startup() {
            return None;
        }
        let context = context?;
        let availability = self.availability.borrow();
        let (screenshot, recording) = availability.get(context).copied()?;
        Some(CaptureCapabilities {
            screenshot: if screenshot {
                CaptureCapability::Available
            } else {
                CaptureCapability::Disabled(crate::capture::UNVERIFIED_SCREENSHOT_REASON.into())
            },
            recording: if recording {
                CaptureCapability::Available
            } else {
                CaptureCapability::Disabled(crate::capture::UNVERIFIED_RECORDING_REASON.into())
            },
        })
    }

    fn request_screenshot(&mut self, context: &InteractionContext, request_id: u64) {
        self.source
            .borrow_mut()
            .request_screenshot(context, request_id);
    }

    fn start_recording(&mut self, context: &InteractionContext, request_id: u64) {
        self.source
            .borrow_mut()
            .start_recording(context, request_id);
    }

    fn stop_recording(
        &mut self,
        context: &InteractionContext,
        session_id: Option<&str>,
        request_id: u64,
    ) {
        self.source
            .borrow_mut()
            .stop_recording(context, session_id, request_id);
    }

    fn open_screenshot(&mut self, context: &InteractionContext, location: &str) {
        self.source.borrow_mut().open_screenshot(context, location);
    }

    fn take_events(&mut self) -> Vec<CaptureEvent> {
        self.source.borrow_mut().take_capture_events()
    }
}

#[derive(Default)]
pub struct UnverifiedSource;

impl LoginSource for UnverifiedSource {
    fn take_events(&mut self) -> Vec<LoginEvent> {
        Vec::new()
    }

    fn prepare_host(
        &mut self,
        _scope: &ConnectionScope,
        _seq: u64,
        _target: &Target,
        _window: &ObjectId,
        _owner: &ObjectId,
        _rect: Rect,
        _expected_layout_revision: Counter,
    ) {
    }

    fn attach_host(
        &mut self,
        _scope: &ConnectionScope,
        _output_id: &str,
        _window: &ObjectId,
        _host: &Ref,
        _binding_id: &Id,
        _panel_wayland: &Endpoint,
        _surface: Option<&gdk::Surface>,
    ) -> PanelAttachOutcome {
        PanelAttachOutcome::Unavailable
    }

    fn reserve_panel(
        &mut self,
        _scope: &ConnectionScope,
        _seq: u64,
        _target: &Target,
        _owner: &ObjectId,
        _expected_layout_revision: Counter,
    ) {
    }

    fn set_panel_reservation(
        &mut self,
        _scope: &ConnectionScope,
        _output_id: &str,
        _target: &Target,
        _owner: &ObjectId,
        _expected_layout_revision: Counter,
        _request_id: &Id,
        _edge: Edge,
        _pixels: u32,
    ) {
    }
}

pub struct LoginRuntime {
    pub source: Rc<RefCell<Box<dyn LoginSource>>>,
    pub state: LoginInputState,
    pending_attaches: Vec<LoginAction>,
    capture_availability: Rc<RefCell<BTreeMap<Context, (bool, bool)>>>,
}

impl LoginRuntime {
    pub fn new(source: Box<dyn LoginSource>) -> Self {
        let mut state = LoginInputState::new();
        if let Some(startup) = source.initial_startup() {
            state.apply_startup(Some(startup));
        }
        for view in source.initial_views() {
            state.apply_output_view(view);
        }
        let availability = Rc::new(RefCell::new(capture_availability_map(&state)));
        Self {
            source: Rc::new(RefCell::new(source)),
            state,
            pending_attaches: Vec::new(),
            capture_availability: availability,
        }
    }

    pub fn capture_provider(&self) -> Box<dyn CaptureProvider> {
        Box::new(SharedLoginCapture {
            source: Rc::clone(&self.source),
            availability: Rc::clone(&self.capture_availability),
        })
    }

    pub fn poll(&mut self) -> bool {
        let events = self.source.borrow_mut().take_events();
        let mut changed = false;
        for event in events {
            changed |= self.apply_event(event);
        }
        let availability = capture_availability_map(&self.state);
        if *self.capture_availability.borrow() != availability {
            *self.capture_availability.borrow_mut() = availability;
            changed = true;
        }
        changed
    }

    pub fn plan_and_dispatch(&mut self, assembly: &DefaultAssembly) -> bool {
        let actions = self.state.plan_actions(assembly);
        if actions.is_empty() {
            return false;
        }
        for action in actions {
            self.dispatch(action);
        }
        true
    }

    pub fn take_attaches(&mut self) -> Vec<LoginAction> {
        std::mem::take(&mut self.pending_attaches)
    }

    pub fn queue_attach(&mut self, action: LoginAction) {
        self.pending_attaches.push(action);
    }

    fn dispatch(&mut self, action: LoginAction) {
        match &action {
            LoginAction::PrepareHost {
                seq,
                scope,
                target,
                window,
                owner,
                rect,
                expected_layout_revision,
                ..
            } => {
                self.source.borrow_mut().prepare_host(
                    scope,
                    *seq,
                    target,
                    window,
                    owner,
                    *rect,
                    *expected_layout_revision,
                );
            }
            LoginAction::ReservePanel {
                seq,
                scope,
                target,
                owner,
                expected_layout_revision,
                ..
            } => {
                self.source.borrow_mut().reserve_panel(
                    scope,
                    *seq,
                    target,
                    owner,
                    *expected_layout_revision,
                );
            }
            LoginAction::SetReservation {
                scope,
                output_id,
                target,
                owner,
                expected_layout_revision,
                request_id,
                edge,
                pixels,
                ..
            } => {
                self.source.borrow_mut().set_panel_reservation(
                    scope,
                    output_id,
                    target,
                    owner,
                    *expected_layout_revision,
                    request_id,
                    *edge,
                    *pixels,
                );
            }
            LoginAction::AttachHost { .. } => {
                self.pending_attaches.push(action);
            }
        }
    }

    fn apply_event(&mut self, event: LoginEvent) -> bool {
        match event {
            LoginEvent::Startup(startup) => self.state.apply_startup(startup),
            LoginEvent::OutputView(view) => self.state.apply_output_view(view),
            LoginEvent::Resync {
                context,
                host_generation,
            } => self.state.apply_resync(&context, &host_generation),
            LoginEvent::HostBound {
                scope,
                seq,
                host,
                binding_id,
                expires_at_ns,
            } => {
                if let Some(action) =
                    self.state
                        .apply_host_bound(scope, seq, host, binding_id, expires_at_ns)
                {
                    self.pending_attaches.push(action);
                    true
                } else {
                    false
                }
            }
            LoginEvent::HostRejected { scope, seq, reason } => {
                self.state.apply_host_error(scope, seq, reason)
            }
            LoginEvent::ReserveGranted {
                scope,
                seq,
                request_id,
                expires_at_ns,
            } => {
                if let Some(action) =
                    self.state
                        .apply_reserve_reply(scope, seq, request_id, expires_at_ns)
                {
                    self.dispatch(action);
                    true
                } else {
                    false
                }
            }
            LoginEvent::ReserveRejected { scope, seq, reason } => {
                self.state.apply_reserve_error(scope, seq, reason)
            }
            LoginEvent::PanelReceipt { scope, receipt } => self.state.apply_receipt(scope, receipt),
            LoginEvent::SetReservationFailed {
                scope,
                output_id,
                owner,
                request_id,
                expected_layout_revision,
                reason,
            } => self.state.apply_set_reservation_error(
                scope,
                &output_id,
                &owner,
                &request_id,
                expected_layout_revision,
                reason,
            ),
            LoginEvent::CapabilitiesChanged => true,
        }
    }
}

fn capture_availability_map(state: &LoginInputState) -> BTreeMap<Context, (bool, bool)> {
    state
        .startup()
        .map(|startup| {
            startup
                .seats
                .iter()
                .map(|seat| {
                    (
                        seat.context.clone(),
                        state.capture_availability_for(&seat.context),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}
