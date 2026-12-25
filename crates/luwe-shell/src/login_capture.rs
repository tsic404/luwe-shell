//! Capture operations bound to one login registration (C-221/C-222).
//!
//! The UI only enqueues intents and pulls receipts. Each operation runs on a
//! dedicated thread so a pending Portal dialog cannot block another capture
//! action or the GTK main loop. Recorder polling is driven by the 200 ms
//! main-loop timer; duplicate polls are coalesced inside each job.

use std::collections::BTreeMap;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::io::RawFd;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use gtk4::gio;
use gtk4::glib::{self, prelude::*};
use gtk4::prelude::*;
use luwe_shell_core::architecture::login_input::{
    CaptureRef, Context, Endpoint, Id, JobKey, PortalEndpoint, ProbeRecorderArgs,
    ProbeRecorderReply, RecordingStateKind, RecordingStatus, StartRecordingArgs, SCHEMA_MAJOR,
    SCHEMA_MINOR, SCHEMA_NAME,
};
use luwe_shell_core::ids::LoginRef;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::capture::CaptureEvent;
use crate::login_transport::{call_id, decode_strict_packet, SeqPacket};

const PORTAL_BUS: &str = "org.freedesktop.portal.Desktop";
const PORTAL_DESKTOP_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SCREENSHOT: &str = "org.freedesktop.portal.Screenshot";
const PORTAL_SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";
const PORTAL_REQUEST: &str = "org.freedesktop.portal.Request";
const PORTAL_SESSION: &str = "org.freedesktop.portal.Session";
const RECORDER_TIMEOUT: Duration = Duration::from_secs(15);

struct TaggedEvent {
    epoch: u64,
    event: CaptureEvent,
}

enum JobControl {
    Poll,
    Stop { request_id: u64 },
}

pub(crate) struct CaptureTransport {
    events: Receiver<TaggedEvent>,
    sender: Sender<TaggedEvent>,
    epoch: Arc<AtomicU64>,
    jobs: Arc<Mutex<BTreeMap<String, Sender<JobControl>>>>,
    current_epoch: u64,
}

impl CaptureTransport {
    pub(crate) fn new() -> Self {
        let (sender, events) = mpsc::channel();
        Self {
            events,
            sender,
            epoch: Arc::new(AtomicU64::new(0)),
            jobs: Arc::new(Mutex::new(BTreeMap::new())),
            current_epoch: 0,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.current_epoch = self.current_epoch.saturating_add(1);
        self.epoch.store(self.current_epoch, Ordering::SeqCst);
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.clear();
        }
        while self.events.try_recv().is_ok() {}
    }

    pub(crate) fn request_screenshot(
        &mut self,
        login: LoginRef,
        request_id: u64,
        context: Context,
        endpoint: PortalEndpoint,
    ) {
        let epoch = self.current_epoch;
        let sender = self.sender.clone();
        let epoch_clock = Arc::clone(&self.epoch);
        thread::spawn(move || {
            let event = run_screenshot(&endpoint, context, &login, request_id, &epoch_clock, epoch);
            let _ = sender.send(TaggedEvent { epoch, event });
        });
    }

    pub(crate) fn start_recording(
        &mut self,
        login: LoginRef,
        request_id: u64,
        context: Context,
        screencast: PortalEndpoint,
        recorder: Endpoint,
    ) {
        let epoch = self.current_epoch;
        let sender = self.sender.clone();
        let epoch_clock = Arc::clone(&self.epoch);
        let jobs = Arc::clone(&self.jobs);
        let request = RecordingRequest {
            epoch,
            login,
            request_id,
            context,
            screencast,
            recorder,
        };
        thread::spawn(move || {
            run_recording(request, &epoch_clock, &sender, &jobs);
        });
    }

    pub(crate) fn stop_recording(&mut self, session_id: Option<&str>, request_id: u64) {
        let Some(session_id) = session_id else {
            return;
        };
        let control = self
            .jobs
            .lock()
            .ok()
            .and_then(|jobs| jobs.get(session_id).cloned());
        if let Some(control) = control {
            let _ = control.send(JobControl::Stop { request_id });
        }
    }

    pub(crate) fn open_screenshot(&mut self, location: &str) {
        let location = location.to_string();
        thread::spawn(move || {
            let uri = if location.contains("://") {
                location
            } else {
                gio::File::for_path(Path::new(&location)).uri().to_string()
            };
            let _ = gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>);
        });
    }

    pub(crate) fn poll(&mut self) {
        let jobs = self
            .jobs
            .lock()
            .map(|jobs| jobs.values().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for control in jobs {
            let _ = control.send(JobControl::Poll);
        }
    }

    pub(crate) fn take_events(&mut self, login: &LoginRef) -> Vec<CaptureEvent> {
        self.poll();
        let mut events = Vec::new();
        while let Ok(tagged) = self.events.try_recv() {
            if tagged.epoch != self.current_epoch {
                continue;
            }
            if capture_event_login(&tagged.event) == Some(login) {
                events.push(tagged.event);
            }
        }
        events
    }
}

impl Drop for CaptureTransport {
    fn drop(&mut self) {
        self.epoch.store(u64::MAX, Ordering::SeqCst);
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.clear();
        }
    }
}

fn capture_event_login(event: &CaptureEvent) -> Option<&LoginRef> {
    match event {
        CaptureEvent::Capabilities { login, .. }
        | CaptureEvent::ScreenshotCompleted { login, .. }
        | CaptureEvent::ScreenshotCancelled { login, .. }
        | CaptureEvent::ScreenshotFailed { login, .. }
        | CaptureEvent::StreamOpened { login, .. }
        | CaptureEvent::RecordingConfirmed { login, .. }
        | CaptureEvent::RecordingFailed { login, .. }
        | CaptureEvent::StopEvidence { login, .. } => Some(login),
    }
}

fn epoch_live(epoch_clock: &Arc<AtomicU64>, epoch: u64) -> bool {
    epoch_clock.load(Ordering::SeqCst) == epoch
}

fn run_screenshot(
    endpoint: &PortalEndpoint,
    context: Context,
    login: &LoginRef,
    request_id: u64,
    epoch_clock: &Arc<AtomicU64>,
    epoch: u64,
) -> CaptureEvent {
    let Some(portal) = PortalClient::connect(endpoint) else {
        return CaptureEvent::ScreenshotFailed {
            login: login.clone(),
            request_id,
            reason: "portal_unavailable".into(),
        };
    };
    let token = format!("luwe_screenshot_{request_id}");
    let options = glib::VariantDict::new(None);
    options.insert_value("handle_token", &token.to_variant());
    let params = ("", options.to_variant()).to_variant();
    let Some(request_path) = portal.call_string(
        PORTAL_DESKTOP_PATH,
        PORTAL_SCREENSHOT,
        "Screenshot",
        Some(&params),
    ) else {
        return CaptureEvent::ScreenshotFailed {
            login: login.clone(),
            request_id,
            reason: "screenshot_request_failed".into(),
        };
    };
    let Some((code, results)) = portal.wait_response(&request_path, epoch_clock, epoch) else {
        return CaptureEvent::ScreenshotFailed {
            login: login.clone(),
            request_id,
            reason: "screenshot_response_missing".into(),
        };
    };
    match code {
        0 => {
            let Some(uri) = results
                .lookup::<String>("uri")
                .ok()
                .flatten()
                .filter(|uri| !uri.is_empty())
            else {
                return CaptureEvent::ScreenshotFailed {
                    login: login.clone(),
                    request_id,
                    reason: "screenshot_uri_missing".into(),
                };
            };
            let file_name = if uri.starts_with("file://") {
                gio::File::for_uri(&uri)
                    .path()
                    .and_then(|path| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| "screenshot.png".into())
            } else {
                "screenshot".into()
            };
            let _ = context;
            CaptureEvent::ScreenshotCompleted {
                login: login.clone(),
                request_id,
                file_name,
                location: uri,
            }
        }
        1 => CaptureEvent::ScreenshotCancelled {
            login: login.clone(),
            request_id,
        },
        code => CaptureEvent::ScreenshotFailed {
            login: login.clone(),
            request_id,
            reason: format!("screenshot_failed_{code}"),
        },
    }
}

struct PortalClient {
    connection: gio::DBusConnection,
    owner: String,
}

impl PortalClient {
    fn connect(endpoint: &PortalEndpoint) -> Option<Self> {
        let address = format!("unix:path={}", endpoint.bus_socket_path);
        let connection = gio::DBusConnection::for_address_sync(
            &address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            None::<&gio::Cancellable>,
        )
        .ok()?;
        let _owner = connection.unique_name()?.to_string();
        let client = Self {
            connection,
            owner: endpoint.owner.clone(),
        };
        client.owner_matches().then_some(client)
    }

    fn owner_matches(&self) -> bool {
        let reply = self
            .connection
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "GetNameOwner",
                Some(&(PORTAL_BUS,).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                5_000,
                None::<&gio::Cancellable>,
            )
            .ok();
        reply
            .and_then(|reply| first_string(&reply))
            .is_some_and(|owner| owner == self.owner)
    }

    fn shell_sender(&self) -> String {
        self.connection
            .unique_name()
            .map(|name| name.to_string())
            .unwrap_or_default()
    }

    fn call(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        params: Option<&glib::Variant>,
    ) -> Option<glib::Variant> {
        if !self.owner_matches() {
            return None;
        }
        self.connection
            .call_sync(
                Some(PORTAL_BUS),
                path,
                interface,
                method,
                params,
                None,
                gio::DBusCallFlags::NONE,
                30_000,
                None::<&gio::Cancellable>,
            )
            .ok()
    }

    fn call_string(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        params: Option<&glib::Variant>,
    ) -> Option<String> {
        self.call(path, interface, method, params)
            .and_then(|reply| first_string(&reply))
    }

    fn wait_response(
        &self,
        request_path: &str,
        epoch_clock: &Arc<AtomicU64>,
        epoch: u64,
    ) -> Option<(u32, glib::VariantDict)> {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let (tx, rx) = mpsc::channel::<glib::Variant>();
                let subscription = self.connection.subscribe_to_signal(
                    Some(&self.owner),
                    Some(PORTAL_REQUEST),
                    Some("Response"),
                    Some(request_path),
                    None,
                    gio::DBusSignalFlags::NONE,
                    move |signal| {
                        let _ = tx.send(signal.parameters.clone());
                    },
                );
                let deadline = Instant::now() + Duration::from_secs(120);
                let outcome = loop {
                    while context.pending() {
                        let _ = context.iteration(false);
                    }
                    if let Ok(parameters) = rx.try_recv() {
                        break parse_response(&parameters);
                    }
                    if !epoch_live(epoch_clock, epoch) || Instant::now() >= deadline {
                        break None;
                    }
                    thread::sleep(Duration::from_millis(10));
                };
                drop(subscription);
                outcome
            })
            .ok()
            .flatten()
    }

    fn create_screencast_session(
        &self,
        token: &str,
        epoch_clock: &Arc<AtomicU64>,
        epoch: u64,
    ) -> Option<String> {
        let options = glib::VariantDict::new(None);
        options.insert_value("handle_token", &format!("{token}_create").to_variant());
        options.insert_value(
            "session_handle_token",
            &format!("{token}_session").to_variant(),
        );
        let params = (options.to_variant(),).to_variant();
        let request = self.call_string(
            PORTAL_DESKTOP_PATH,
            PORTAL_SCREENCAST,
            "CreateSession",
            Some(&params),
        )?;
        let (code, results) = self.wait_response(&request, epoch_clock, epoch)?;
        if code != 0 {
            return None;
        }
        results
            .lookup::<String>("session_handle")
            .ok()
            .flatten()
            .or_else(|| {
                let sender = self
                    .shell_sender()
                    .trim_start_matches(':')
                    .replace('.', "_");
                Some(format!(
                    "/org/freedesktop/portal/desktop/session/{sender}/{token}_session"
                ))
            })
    }

    fn select_sources(
        &self,
        session: &str,
        token: &str,
        epoch_clock: &Arc<AtomicU64>,
        epoch: u64,
    ) -> bool {
        let options = glib::VariantDict::new(None);
        options.insert_value("handle_token", &format!("{token}_select").to_variant());
        options.insert_value("types", &1u32.to_variant());
        options.insert_value("multiple", &false.to_variant());
        options.insert_value("cursor_mode", &2u32.to_variant());
        let params = (session, options.to_variant()).to_variant();
        let Some(request) = self.call_string(
            PORTAL_DESKTOP_PATH,
            PORTAL_SCREENCAST,
            "SelectSources",
            Some(&params),
        ) else {
            return false;
        };
        self.wait_response(&request, epoch_clock, epoch)
            .is_some_and(|(code, _)| code == 0)
    }

    fn start_screencast(
        &self,
        session: &str,
        token: &str,
        epoch_clock: &Arc<AtomicU64>,
        epoch: u64,
    ) -> Option<(String, Vec<u32>)> {
        let options = glib::VariantDict::new(None);
        options.insert_value("handle_token", &format!("{token}_start").to_variant());
        let params = (session, "", options.to_variant()).to_variant();
        let request = self.call_string(
            PORTAL_DESKTOP_PATH,
            PORTAL_SCREENCAST,
            "Start",
            Some(&params),
        )?;
        let (code, results) = self.wait_response(&request, epoch_clock, epoch)?;
        if code != 0 {
            return None;
        }
        let streams: Vec<(u32, glib::VariantDict)> = results
            .lookup::<Vec<(u32, glib::VariantDict)>>("streams")
            .ok()
            .flatten()?;
        let stream_ids = streams.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        if stream_ids.is_empty() {
            return None;
        }
        Some((request, stream_ids))
    }

    fn open_pipewire_remote(&self, session: &str) -> Option<OwnedFd> {
        if !self.owner_matches() {
            return None;
        }
        let options = glib::VariantDict::new(None);
        let params = (session, options.to_variant()).to_variant();
        let (reply, fd_list) = self
            .connection
            .call_with_unix_fd_list_sync(
                Some(PORTAL_BUS),
                PORTAL_DESKTOP_PATH,
                PORTAL_SCREENCAST,
                "OpenPipeWireRemote",
                Some(&params),
                None,
                gio::DBusCallFlags::NONE,
                30_000,
                None::<&gio::UnixFDList>,
                None::<&gio::Cancellable>,
            )
            .ok()?;
        let handle = reply
            .get::<glib::variant::Handle>()
            .or_else(|| reply.child_value(0).get::<glib::variant::Handle>())?
            .0;
        let fd_list = fd_list?;
        fd_list.get(handle).ok()
    }

    fn close_session(&self, session: &str) {
        let _ = self.call(session, PORTAL_SESSION, "Close", None);
    }
}

fn first_string(reply: &glib::Variant) -> Option<String> {
    reply
        .get::<String>()
        .or_else(|| reply.child_value(0).get::<String>())
}

fn parse_response(parameters: &glib::Variant) -> Option<(u32, glib::VariantDict)> {
    let code = parameters.child_value(0).get::<u32>()?;
    let results = parameters.child_value(1).get::<glib::VariantDict>()?;
    Some((code, results))
}

struct RecordingRequest {
    epoch: u64,
    login: LoginRef,
    request_id: u64,
    context: Context,
    screencast: PortalEndpoint,
    recorder: Endpoint,
}

fn run_recording(
    request: RecordingRequest,
    epoch_clock: &Arc<AtomicU64>,
    events: &Sender<TaggedEvent>,
    jobs: &Arc<Mutex<BTreeMap<String, Sender<JobControl>>>>,
) {
    let RecordingRequest {
        epoch,
        login,
        request_id,
        context,
        screencast,
        recorder,
    } = request;
    let send = |event: CaptureEvent| {
        let _ = events.send(TaggedEvent { epoch, event });
    };
    let fail = |reason: &str, session_id: Option<String>| {
        send(CaptureEvent::RecordingFailed {
            login: login.clone(),
            request_id,
            session_id,
            reason: reason.to_string(),
        });
    };
    let Some(portal) = PortalClient::connect(&screencast) else {
        fail("screencast_unavailable", None);
        return;
    };
    let token = format!("luwe_recording_{request_id}");
    let Some(session) = portal.create_screencast_session(&token, epoch_clock, epoch) else {
        fail("screencast_session_failed", None);
        return;
    };
    send(CaptureEvent::StreamOpened {
        login: login.clone(),
        request_id,
        session_id: session.clone(),
        target: "portal_screencast_video".into(),
    });
    let (control_tx, control_rx) = mpsc::channel();
    if let Ok(mut active) = jobs.lock() {
        active.insert(session.clone(), control_tx);
    }
    let cleanup = |jobs: &Arc<Mutex<BTreeMap<String, Sender<JobControl>>>>, session: &str| {
        if let Ok(mut active) = jobs.lock() {
            active.remove(session);
        }
    };
    if !epoch_live(epoch_clock, epoch) {
        portal.close_session(&session);
        cleanup(jobs, &session);
        return;
    }
    if !portal.select_sources(&session, &token, epoch_clock, epoch) {
        portal.close_session(&session);
        fail("screencast_select_failed", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    }
    let Some((start_request, stream_ids)) =
        portal.start_screencast(&session, &token, epoch_clock, epoch)
    else {
        portal.close_session(&session);
        fail("screencast_start_failed", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    };
    let Some(fd) = portal.open_pipewire_remote(&session) else {
        portal.close_session(&session);
        fail("pipewire_remote_failed", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    };
    let capture = CaptureRef {
        context: context.clone(),
        portal_generation: screencast.generation.clone(),
        frontend: screencast.owner.clone(),
        sender: portal.shell_sender(),
        start_request,
        session: session.clone(),
    };
    if capture.validate().is_err() {
        portal.close_session(&session);
        fail("capture_ref_invalid", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    }
    let job_id = call_id(0x8000_0000_0000_0000 + request_id);
    let job = JobKey {
        capture,
        recorder_generation: recorder.generation.clone(),
        job_id,
    };
    let Some(mut recorder_client) = RecorderClient::connect(&recorder) else {
        portal.close_session(&session);
        fail("recorder_unavailable", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    };
    if !recorder_client.negotiate() {
        portal.close_session(&session);
        fail("recorder_protocol_mismatch", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    }
    if !recorder_client.probe(&context, &recorder.generation, &screencast.generation) {
        portal.close_session(&session);
        fail("recorder_probe_failed", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    }
    let args = StartRecordingArgs {
        job: job.clone(),
        stream_ids,
        handle_kind: "portal_video_connection".into(),
    };
    if args.validate().is_err() {
        portal.close_session(&session);
        fail("recording_args_invalid", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    }
    let Some(start_status) = recorder_client.start_recording(&args, fd.as_raw_fd()) else {
        portal.close_session(&session);
        fail("recorder_start_failed", Some(session.clone()));
        cleanup(jobs, &session);
        return;
    };
    drop(fd);
    let mut last_revision = 0u64;
    let mut confirmed = false;
    let mut stop_pending: Option<u64> = None;
    let mut apply_status = |status: &RecordingStatus, stop_pending: &mut Option<u64>| -> bool {
        if status.validate().is_err() || status.job != job || status.revision.get() <= last_revision
        {
            return false;
        }
        last_revision = status.revision.get();
        match status.state {
            RecordingStateKind::Starting => {}
            RecordingStateKind::Recording => {
                if !confirmed {
                    confirmed = true;
                    send(CaptureEvent::RecordingConfirmed {
                        login: login.clone(),
                        request_id,
                        session_id: session.clone(),
                        target: "portal_screencast_video".into(),
                    });
                }
            }
            RecordingStateKind::Stopping => {}
            RecordingStateKind::Closed => {
                if stop_pending.is_some() {
                    if let Some(stop_request) = stop_pending.take() {
                        send(CaptureEvent::StopEvidence {
                            login: login.clone(),
                            request_id: stop_request,
                            session_id: session.clone(),
                            restricted_stream_closed: status.portal_closed,
                            recorder_closed: status.writer_closed,
                        });
                    }
                } else {
                    fail("recording_closed", Some(session.clone()));
                }
                return true;
            }
            RecordingStateKind::Failed => {
                fail(
                    status
                        .reason
                        .map(|reason| reason.as_str())
                        .unwrap_or("recording_failed"),
                    Some(session.clone()),
                );
                return true;
            }
        }
        false
    };
    if apply_status(&start_status, &mut stop_pending) {
        portal.close_session(&session);
        cleanup(jobs, &session);
        return;
    }
    loop {
        if !epoch_live(epoch_clock, epoch) {
            portal.close_session(&session);
            cleanup(jobs, &session);
            return;
        }
        let command = match control_rx.recv_timeout(Duration::from_millis(250)) {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                portal.close_session(&session);
                cleanup(jobs, &session);
                return;
            }
        };
        let mut do_poll = false;
        let mut commands = vec![command];
        while let Ok(next) = control_rx.try_recv() {
            commands.push(next);
        }
        for command in commands {
            match command {
                JobControl::Poll => do_poll = true,
                JobControl::Stop { request_id } => {
                    if stop_pending.is_none() {
                        stop_pending = Some(request_id);
                        portal.close_session(&session);
                        match recorder_client.stop_recording(&job) {
                            Some(status) => {
                                if apply_status(&status, &mut stop_pending) {
                                    portal.close_session(&session);
                                    cleanup(jobs, &session);
                                    return;
                                }
                            }
                            None => {
                                fail("recorder_stop_failed", Some(session.clone()));
                                cleanup(jobs, &session);
                                return;
                            }
                        }
                    }
                }
            }
        }
        if do_poll {
            match recorder_client.read_recording(&job) {
                Some(status) => {
                    if apply_status(&status, &mut stop_pending) {
                        portal.close_session(&session);
                        cleanup(jobs, &session);
                        return;
                    }
                }
                None => {
                    fail("recorder_read_failed", Some(session.clone()));
                    cleanup(jobs, &session);
                    return;
                }
            }
        }
    }
}

struct RecorderClient {
    socket: SeqPacket,
    next_call: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecorderNegotiate {
    schema: String,
    major: u32,
    minor: u32,
}

impl RecorderClient {
    fn connect(endpoint: &Endpoint) -> Option<Self> {
        let socket = SeqPacket::connect(&endpoint.socket_path).ok()?;
        Some(Self {
            socket,
            next_call: 0,
        })
    }

    fn call(&mut self, op: &str, args: Value, fd: Option<RawFd>) -> Option<Value> {
        self.next_call = self.next_call.saturating_add(1);
        let id = call_id(self.next_call);
        let message = json!({
            "type": "call",
            "id": id,
            "op": op,
            "args": args,
        });
        let bytes = serde_json::to_vec(&message).ok()?;
        match fd {
            Some(fd) => self.socket.send_with_fd(&bytes, fd).ok()?,
            None => self.socket.send(&bytes).ok()?,
        }
        let deadline = Instant::now() + RECORDER_TIMEOUT;
        loop {
            match self.socket.recv() {
                Ok(Some(bytes)) => {
                    let value = decode_strict_packet(&bytes).ok()?;
                    let object = value.as_object()?;
                    if object.get("type")?.as_str()? != "reply"
                        || object.get("id").and_then(Value::as_str) != Some(id.as_str())
                    {
                        return None;
                    }
                    match (object.get("result"), object.get("error")) {
                        (Some(result), None) if object.len() == 3 && !result.is_null() => {
                            return Some(result.clone());
                        }
                        (None, Some(error)) if object.len() == 3 && error.is_string() => {
                            return None;
                        }
                        _ => return None,
                    }
                }
                Ok(None) => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return None,
            }
        }
    }

    fn negotiate(&mut self) -> bool {
        let Some(result) = self.call(
            "negotiate",
            json!({
                "schema": SCHEMA_NAME,
                "major": SCHEMA_MAJOR,
                "minor": SCHEMA_MINOR,
            }),
            None,
        ) else {
            return false;
        };
        let Ok(reply) = serde_json::from_value::<RecorderNegotiate>(result) else {
            return false;
        };
        reply.schema == SCHEMA_NAME && reply.major == SCHEMA_MAJOR && reply.minor == SCHEMA_MINOR
    }

    fn probe(
        &mut self,
        context: &Context,
        endpoint_generation: &Id,
        portal_generation: &Id,
    ) -> bool {
        let args = ProbeRecorderArgs {
            context: context.clone(),
            endpoint_generation: endpoint_generation.clone(),
            portal_generation: portal_generation.clone(),
        };
        let Ok(args_value) = serde_json::to_value(args) else {
            return false;
        };
        let Some(result) = self.call("probe_recorder", args_value, None) else {
            return false;
        };
        let Ok(reply) = serde_json::from_value::<ProbeRecorderReply>(result) else {
            return false;
        };
        reply.validate().is_ok()
            && reply.context == *context
            && reply.endpoint_generation == *endpoint_generation
            && reply.portal_generation == *portal_generation
    }

    fn start_recording(&mut self, args: &StartRecordingArgs, fd: RawFd) -> Option<RecordingStatus> {
        let args_value = serde_json::to_value(args).ok()?;
        let result = self.call("start_recording", args_value, Some(fd))?;
        let status = serde_json::from_value::<RecordingStatus>(result).ok()?;
        status.validate().ok()?;
        Some(status)
    }

    fn read_recording(&mut self, job: &JobKey) -> Option<RecordingStatus> {
        let result = self.call("read_recording", json!({ "job": job }), None)?;
        let status = serde_json::from_value::<RecordingStatus>(result).ok()?;
        status.validate().ok()?;
        Some(status)
    }

    fn stop_recording(&mut self, job: &JobKey) -> Option<RecordingStatus> {
        let result = self.call("stop_recording", json!({ "job": job }), None)?;
        let status = serde_json::from_value::<RecordingStatus>(result).ok()?;
        status.validate().ok()?;
        Some(status)
    }
}
