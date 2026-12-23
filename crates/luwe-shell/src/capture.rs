//! Login-scoped capture boundary for the formal quick-settings entry (C-69).
//!
//! Quick-settings controls only emit capture intents. This boundary forwards
//! those intents to the Portal/ScreenCast provider and accepts receipts only
//! when they match the current login generation and the request or recording
//! session that produced them.

use chrono::{DateTime, Utc};
use luwe_shell_core::architecture::login_input::Context;
use luwe_shell_core::ids::LoginRef;
use luwe_shell_core::intent::{CaptureKind, Intent, InteractionContext};
use luwe_shell_core::model::{
    CaptureAttempt, CaptureCapability, CaptureView, RecordingState, RecordingView, ScreenshotResult,
};
use luwe_shell_core::shell::ShellController;

pub const UNVERIFIED_SCREENSHOT_REASON: &str = "截图能力未核实";
pub const UNVERIFIED_RECORDING_REASON: &str = "录制能力未核实";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureCapabilities {
    pub screenshot: CaptureCapability,
    pub recording: CaptureCapability,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureEvent {
    Capabilities {
        login: LoginRef,
        screenshot: CaptureCapability,
        recording: CaptureCapability,
    },
    ScreenshotCompleted {
        login: LoginRef,
        request_id: u64,
        file_name: String,
        location: String,
    },
    ScreenshotCancelled {
        login: LoginRef,
        request_id: u64,
    },
    ScreenshotFailed {
        login: LoginRef,
        request_id: u64,
        reason: String,
    },
    StreamOpened {
        login: LoginRef,
        request_id: u64,
        session_id: String,
        target: String,
    },
    RecordingConfirmed {
        login: LoginRef,
        request_id: u64,
        session_id: String,
        target: String,
    },
    RecordingFailed {
        login: LoginRef,
        request_id: u64,
        session_id: Option<String>,
        reason: String,
    },
    StopEvidence {
        login: LoginRef,
        request_id: u64,
        session_id: String,
        restricted_stream_closed: bool,
        recorder_closed: bool,
    },
}

pub trait CaptureProvider {
    /// Availability derived from the login's capture endpoint registration
    /// (C-221). `None` keeps capability updates driven by explicit events.
    fn capabilities(&self, _context: Option<&Context>) -> Option<CaptureCapabilities> {
        None
    }
    fn request_screenshot(&mut self, context: &InteractionContext, request_id: u64);
    fn start_recording(&mut self, context: &InteractionContext, request_id: u64);
    fn stop_recording(
        &mut self,
        context: &InteractionContext,
        session_id: Option<&str>,
        request_id: u64,
    );
    fn open_screenshot(&mut self, context: &InteractionContext, location: &str);
    fn take_events(&mut self) -> Vec<CaptureEvent>;
}

#[derive(Default)]
pub struct UnverifiedCaptureProvider;

impl CaptureProvider for UnverifiedCaptureProvider {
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

    fn take_events(&mut self) -> Vec<CaptureEvent> {
        Vec::new()
    }
}

pub fn unverified_capture_view() -> CaptureView {
    CaptureView {
        screenshot_capability: CaptureCapability::Disabled(UNVERIFIED_SCREENSHOT_REASON.into()),
        recording_capability: CaptureCapability::Disabled(UNVERIFIED_RECORDING_REASON.into()),
        screenshot_attempt: CaptureAttempt::Idle,
        screenshot_result: None,
        recording: RecordingView {
            state: RecordingState::Idle,
            target: None,
            started_at: None,
            revision: 0,
        },
        revision: 0,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingScreenshot {
    login: LoginRef,
    request_id: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingRecording {
    login: LoginRef,
    request_id: u64,
    session_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActiveRecording {
    login: LoginRef,
    session_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingStop {
    login: LoginRef,
    request_id: u64,
    session_id: String,
}

pub struct CaptureAdapter {
    provider: Box<dyn CaptureProvider>,
    bound_login: Option<LoginRef>,
    processed_intents: usize,
    pending_screenshot: Option<PendingScreenshot>,
    pending_recording: Option<PendingRecording>,
    active_recording: Option<ActiveRecording>,
    pending_stop: Option<PendingStop>,
}

impl CaptureAdapter {
    pub fn new(provider: Box<dyn CaptureProvider>) -> Self {
        Self {
            provider,
            bound_login: None,
            processed_intents: 0,
            pending_screenshot: None,
            pending_recording: None,
            active_recording: None,
            pending_stop: None,
        }
    }

    pub fn unverified() -> Self {
        Self::new(Box::new(UnverifiedCaptureProvider))
    }

    fn reset_for_login(&mut self, login: &LoginRef, intent_count: usize) {
        self.bound_login = Some(login.clone());
        self.processed_intents = intent_count;
        self.pending_screenshot = None;
        self.pending_recording = None;
        self.active_recording = None;
        self.pending_stop = None;
    }

    /// Drains newly emitted capture intents and provider receipts. Returns
    /// true when the authoritative capture view changed.
    pub fn sync(&mut self, controller: &mut ShellController, context: Option<&Context>) -> bool {
        let Some(login) = controller.snapshot().map(|snapshot| snapshot.login.clone()) else {
            self.bound_login = None;
            self.processed_intents = 0;
            self.pending_screenshot = None;
            self.pending_recording = None;
            self.active_recording = None;
            self.pending_stop = None;
            return false;
        };

        let login_changed = self.bound_login.as_ref() != Some(&login);
        if login_changed {
            let intent_count = controller.intents().len();
            self.reset_for_login(&login, intent_count);
        }

        let intents = {
            let all = controller.intents();
            if self.processed_intents > all.len() {
                self.processed_intents = 0;
            }
            all[self.processed_intents..].to_vec()
        };
        let now = controller.now();
        let preview = controller
            .snapshot()
            .map(|snapshot| snapshot.quick.capture.clone());
        let Some(mut view) = preview else {
            return false;
        };
        if login_changed {
            view = unverified_capture_view();
        }

        let mut changed = login_changed;
        if let Some(capabilities) = self.provider.capabilities(context) {
            if view.screenshot_capability != capabilities.screenshot {
                view.screenshot_capability = capabilities.screenshot;
                changed = true;
            }
            if view.recording_capability != capabilities.recording {
                view.recording_capability = capabilities.recording;
                changed = true;
            }
        }
        for intent in &intents {
            if self.dispatch_intent(intent, &login, &mut view) {
                changed = true;
            }
        }
        self.processed_intents = controller.intents().len();

        for event in self.provider.take_events() {
            if self.apply_event(event, &login, &mut view, now) {
                changed = true;
            }
        }

        if changed {
            let Some(mut snapshot) = controller.snapshot().cloned() else {
                return false;
            };
            snapshot.quick.capture = view;
            controller.apply_snapshot(snapshot);
        }
        changed
    }

    fn dispatch_intent(
        &mut self,
        intent: &Intent,
        login: &LoginRef,
        view: &mut CaptureView,
    ) -> bool {
        match intent {
            Intent::RequestScreenshotCapture {
                context,
                request_id,
            } => {
                if &context.login != login || !view.screenshot_capability.is_available() {
                    return false;
                }
                self.pending_screenshot = Some(PendingScreenshot {
                    login: login.clone(),
                    request_id: *request_id,
                });
                view.screenshot_attempt = CaptureAttempt::Selecting;
                view.screenshot_result = None;
                self.provider.request_screenshot(context, *request_id);
                true
            }
            Intent::StartCapture {
                context,
                kind: CaptureKind::Recording,
                request_id,
            } => {
                if &context.login != login || !view.recording_capability.is_available() {
                    return false;
                }
                if !matches!(
                    view.recording.state,
                    RecordingState::Idle | RecordingState::Stopped | RecordingState::Failed(_)
                ) {
                    return false;
                }
                self.pending_recording = Some(PendingRecording {
                    login: login.clone(),
                    request_id: *request_id,
                    session_id: None,
                });
                view.recording.state = RecordingState::Starting;
                view.recording.target = None;
                view.recording.started_at = None;
                self.provider.start_recording(context, *request_id);
                true
            }
            Intent::StopRecording {
                context,
                expected_revision,
                request_id,
            } => {
                if &context.login != login || view.recording.state != RecordingState::Recording {
                    return false;
                }
                let Some(active) = &self.active_recording else {
                    return false;
                };
                if active.login != *login || *expected_revision != view.recording.revision {
                    return false;
                }
                self.pending_stop = Some(PendingStop {
                    login: login.clone(),
                    request_id: *request_id,
                    session_id: active.session_id.clone(),
                });
                view.recording.state = RecordingState::StopPending;
                self.provider
                    .stop_recording(context, Some(&active.session_id), *request_id);
                true
            }
            Intent::OpenScreenshot { context, location } => {
                if &context.login != login {
                    return false;
                }
                let Some(result) = &view.screenshot_result else {
                    return false;
                };
                if view.screenshot_attempt != CaptureAttempt::Completed
                    || &result.location != location
                {
                    return false;
                }
                self.provider.open_screenshot(context, location);
                false
            }
            _ => false,
        }
    }

    fn apply_event(
        &mut self,
        event: CaptureEvent,
        login: &LoginRef,
        view: &mut CaptureView,
        now: DateTime<Utc>,
    ) -> bool {
        match event {
            CaptureEvent::Capabilities {
                login: event_login,
                screenshot,
                recording,
            } => {
                if &event_login != login {
                    return false;
                }
                let mut changed = false;
                if view.screenshot_capability != screenshot {
                    view.screenshot_capability = screenshot;
                    changed = true;
                }
                if view.recording_capability != recording {
                    view.recording_capability = recording;
                    changed = true;
                }
                changed
            }
            CaptureEvent::ScreenshotCompleted {
                login: event_login,
                request_id,
                file_name,
                location,
            } => {
                if &event_login != login || !view.screenshot_capability.is_available() {
                    return false;
                }
                let matches = self.pending_screenshot.as_ref().is_some_and(|pending| {
                    pending.login == event_login && pending.request_id == request_id
                });
                if !matches {
                    return false;
                }
                self.pending_screenshot = None;
                view.screenshot_attempt = CaptureAttempt::Completed;
                let revision = view.revision.saturating_add(1);
                view.screenshot_result = Some(ScreenshotResult {
                    file_name,
                    location,
                    revision,
                });
                view.revision = revision;
                true
            }
            CaptureEvent::ScreenshotCancelled {
                login: event_login,
                request_id,
            } => {
                if &event_login != login {
                    return false;
                }
                let matches = self.pending_screenshot.as_ref().is_some_and(|pending| {
                    pending.login == event_login && pending.request_id == request_id
                });
                if !matches {
                    return false;
                }
                self.pending_screenshot = None;
                view.screenshot_attempt = CaptureAttempt::Cancelled;
                view.screenshot_result = None;
                view.revision = view.revision.saturating_add(1);
                true
            }
            CaptureEvent::ScreenshotFailed {
                login: event_login,
                request_id,
                reason,
            } => {
                if &event_login != login {
                    return false;
                }
                let matches = self.pending_screenshot.as_ref().is_some_and(|pending| {
                    pending.login == event_login && pending.request_id == request_id
                });
                if !matches {
                    return false;
                }
                self.pending_screenshot = None;
                view.screenshot_attempt = CaptureAttempt::Failed(reason);
                view.screenshot_result = None;
                view.revision = view.revision.saturating_add(1);
                true
            }
            CaptureEvent::StreamOpened {
                login: event_login,
                request_id,
                session_id,
                target,
            } => {
                if &event_login != login || !view.recording_capability.is_available() {
                    return false;
                }
                let Some(pending) = self.pending_recording.as_mut() else {
                    return false;
                };
                if pending.login != event_login || pending.request_id != request_id {
                    return false;
                }
                if pending
                    .session_id
                    .as_ref()
                    .is_some_and(|existing| existing != &session_id)
                {
                    return false;
                }
                pending.session_id = Some(session_id);
                view.recording.state = RecordingState::Starting;
                view.recording.target = Some(target);
                view.recording.started_at = None;
                true
            }
            CaptureEvent::RecordingConfirmed {
                login: event_login,
                request_id,
                session_id,
                target,
            } => {
                if &event_login != login || !view.recording_capability.is_available() {
                    return false;
                }
                let Some(pending) = self.pending_recording.as_ref() else {
                    return false;
                };
                if pending.login != event_login || pending.request_id != request_id {
                    return false;
                }
                if pending
                    .session_id
                    .as_ref()
                    .is_some_and(|existing| existing != &session_id)
                {
                    return false;
                }
                self.pending_recording = None;
                self.active_recording = Some(ActiveRecording {
                    login: event_login,
                    session_id,
                });
                view.recording.state = RecordingState::Recording;
                view.recording.target = Some(target);
                view.recording.started_at = Some(now);
                view.recording.revision = view.recording.revision.saturating_add(1);
                view.revision = view.revision.saturating_add(1);
                true
            }
            CaptureEvent::RecordingFailed {
                login: event_login,
                request_id,
                session_id,
                reason,
            } => {
                if &event_login != login {
                    return false;
                }
                let pending_match = self.pending_recording.as_ref().is_some_and(|pending| {
                    pending.login == event_login
                        && pending.request_id == request_id
                        && match (&pending.session_id, &session_id) {
                            (Some(expected), Some(actual)) => expected == actual,
                            (Some(_), None) => false,
                            (None, _) => true,
                        }
                });
                let active_match = self.active_recording.as_ref().is_some_and(|active| {
                    active.login == event_login
                        && session_id.as_deref() == Some(active.session_id.as_str())
                });
                if !pending_match && !active_match {
                    return false;
                }
                self.pending_recording = None;
                self.pending_stop = None;
                self.active_recording = None;
                view.recording.state = RecordingState::Failed(reason);
                view.recording.target = None;
                view.recording.started_at = None;
                view.recording.revision = view.recording.revision.saturating_add(1);
                view.revision = view.revision.saturating_add(1);
                true
            }
            CaptureEvent::StopEvidence {
                login: event_login,
                request_id,
                session_id,
                restricted_stream_closed,
                recorder_closed,
            } => {
                if &event_login != login {
                    return false;
                }
                let Some(pending) = self.pending_stop.as_ref() else {
                    return false;
                };
                if pending.login != event_login
                    || pending.request_id != request_id
                    || pending.session_id != session_id
                {
                    return false;
                }
                if !(restricted_stream_closed && recorder_closed) {
                    return false;
                }
                self.pending_stop = None;
                self.active_recording = None;
                view.recording.state = RecordingState::Stopped;
                view.recording.target = None;
                view.recording.started_at = None;
                view.recording.revision = view.recording.revision.saturating_add(1);
                view.revision = view.revision.saturating_add(1);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Scenario;
    use crate::demo;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Default)]
    struct ProviderState {
        capabilities: Option<CaptureCapabilities>,
        events: VecDeque<CaptureEvent>,
        screenshots: usize,
        recordings: usize,
    }

    struct FakeProvider(Rc<RefCell<ProviderState>>);

    impl CaptureProvider for FakeProvider {
        fn capabilities(&self, _context: Option<&Context>) -> Option<CaptureCapabilities> {
            self.0.borrow().capabilities.clone()
        }

        fn request_screenshot(&mut self, _context: &InteractionContext, _request_id: u64) {
            self.0.borrow_mut().screenshots += 1;
        }

        fn start_recording(&mut self, _context: &InteractionContext, _request_id: u64) {
            self.0.borrow_mut().recordings += 1;
        }

        fn stop_recording(
            &mut self,
            _context: &InteractionContext,
            _session_id: Option<&str>,
            _request_id: u64,
        ) {
        }

        fn open_screenshot(&mut self, _context: &InteractionContext, _location: &str) {}

        fn take_events(&mut self) -> Vec<CaptureEvent> {
            self.0.borrow_mut().events.drain(..).collect()
        }
    }

    fn available() -> CaptureCapabilities {
        CaptureCapabilities {
            screenshot: CaptureCapability::Available,
            recording: CaptureCapability::Available,
        }
    }

    #[test]
    fn generation_change_clears_pending_and_active_capture() {
        let mut controller = ShellController::new();
        demo::configure(&mut controller, Scenario::Ready);
        let state = Rc::new(RefCell::new(ProviderState {
            capabilities: Some(available()),
            ..ProviderState::default()
        }));
        let mut adapter = CaptureAdapter::new(Box::new(FakeProvider(Rc::clone(&state))));
        assert!(adapter.sync(&mut controller, None));
        let login = controller.snapshot().expect("snapshot").login.clone();

        controller.request_screenshot().expect("screenshot intent");
        assert!(adapter.sync(&mut controller, None));
        let screenshot_id = controller
            .intents()
            .iter()
            .rev()
            .find_map(|intent| match intent {
                Intent::RequestScreenshotCapture { request_id, .. } => Some(*request_id),
                _ => None,
            })
            .expect("screenshot request id");
        assert_eq!(
            controller
                .snapshot()
                .unwrap()
                .quick
                .capture
                .screenshot_attempt,
            CaptureAttempt::Selecting
        );

        controller.request_recording().expect("recording intent");
        assert!(adapter.sync(&mut controller, None));
        let recording_id = controller
            .intents()
            .iter()
            .rev()
            .find_map(|intent| match intent {
                Intent::StartCapture { request_id, .. } => Some(*request_id),
                _ => None,
            })
            .expect("recording request id");
        state
            .borrow_mut()
            .events
            .push_back(CaptureEvent::StreamOpened {
                login: login.clone(),
                request_id: recording_id,
                session_id: "screencast-old".into(),
                target: "旧屏".into(),
            });
        state
            .borrow_mut()
            .events
            .push_back(CaptureEvent::RecordingConfirmed {
                login: login.clone(),
                request_id: recording_id,
                session_id: "screencast-old".into(),
                target: "旧屏".into(),
            });
        assert!(adapter.sync(&mut controller, None));
        assert_eq!(
            controller.snapshot().unwrap().quick.capture.recording.state,
            RecordingState::Recording
        );

        let mut snapshot = controller.snapshot().cloned().expect("snapshot");
        snapshot.login.generation = snapshot.login.generation.saturating_add(1);
        controller.apply_snapshot(snapshot);
        assert!(adapter.sync(&mut controller, None));
        let capture = controller.snapshot().unwrap().quick.capture.clone();
        assert_eq!(capture.screenshot_attempt, CaptureAttempt::Idle);
        assert_eq!(capture.recording.state, RecordingState::Idle);
        assert_eq!(capture.recording.target, None);

        // A late receipt from the previous generation cannot resurrect it.
        state
            .borrow_mut()
            .events
            .push_back(CaptureEvent::ScreenshotCompleted {
                login,
                request_id: screenshot_id,
                file_name: "old.png".into(),
                location: "/tmp/old.png".into(),
            });
        assert!(!adapter.sync(&mut controller, None));
        assert_eq!(
            controller
                .snapshot()
                .unwrap()
                .quick
                .capture
                .screenshot_result,
            None
        );
        assert_eq!(
            state.borrow().screenshots,
            1,
            "old intents are not replayed"
        );
        assert_eq!(
            state.borrow().recordings,
            1,
            "old recording intents are not replayed"
        );
    }
}
