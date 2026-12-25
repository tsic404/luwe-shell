//! Production login input transport (C-218–C-222).
//!
//! The supervised Shell receives its startup channel as fd `3` (C-218.1).
//! This client speaks the frozen 1.0 schema on that channel and on each
//! registered domain-host control socket. Endpoints that are not registered
//! stay absent: the Shell never scans for sockets or falls back to a demo
//! fixture. When fd `3` is not a trusted startup channel the Shell records
//! "no verified facts" and renders the local fallback.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::os::unix::io::RawFd;
use std::time::Instant;

use gtk4::gdk;
use luwe_shell_core::architecture::login_input::{
    Availability, ConnectionScope, Context, Counter, Edge, Endpoint, HostBinding, Id, ObjectId,
    OutputViewRecord, PanelReceipt, Reason, Rect, Ref, ReserveReply, Startup, Target, SCHEMA_MAJOR,
    SCHEMA_MINOR, SCHEMA_NAME,
};
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::login_capture::CaptureTransport;
use crate::login_source::{LoginEvent, LoginRuntime, LoginSource, StartupInput, UnverifiedSource};
use crate::panel_wayland::PanelAttachOutcome;
use luwe_shell_core::intent::InteractionContext;

const MAX_PACKET: usize = 65536;
const LIVENESS_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

pub fn process_startup_input() -> StartupInput {
    if std::env::args().any(|arg| arg == "--screenshot-dir") {
        return StartupInput::Demo {
            outputs: None,
            width_override: true,
            capture_provider: None,
        };
    }
    match StartupChannelSource::from_inherited() {
        Some(source) => StartupInput::Login(LoginRuntime::new(Box::new(source))),
        None => StartupInput::Login(LoginRuntime::new(Box::new(UnverifiedSource))),
    }
}

pub(crate) fn call_id(sequence: u64) -> Id {
    Id::parse(&format!("{sequence:032x}")).expect("call id")
}

struct StrictJson(Value);

struct StrictJsonVisitor;

impl<'de> Visitor<'de> for StrictJsonVisitor {
    type Value = StrictJson;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::Bool(value)))
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::Number(value.into())))
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::Number(value.into())))
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Self::Value, E> {
        serde_json::Number::from_f64(value)
            .map(|number| StrictJson(Value::Number(number)))
            .ok_or_else(|| E::custom("non-finite JSON number"))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::String(value.to_string())))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::String(value)))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::Null))
    }

    fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(StrictJson(Value::Null))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Self::Value, A::Error> {
        let mut values = Vec::new();
        while let Some(StrictJson(value)) = sequence.next_element()? {
            values.push(value);
        }
        Ok(StrictJson(Value::Array(values)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate JSON object key"));
            }
            let StrictJson(value) = map.next_value()?;
            values.insert(key, value);
        }
        Ok(StrictJson(Value::Object(values)))
    }
}

impl<'de> Deserialize<'de> for StrictJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictJsonVisitor)
    }
}

pub(crate) fn decode_strict_packet(bytes: &[u8]) -> Result<Value, ()> {
    let text = std::str::from_utf8(bytes).map_err(|_| ())?;
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let StrictJson(value) = StrictJson::deserialize(&mut deserializer).map_err(|_| ())?;
    deserializer.end().map_err(|_| ())?;
    Ok(value)
}

struct ReceivedFds(Vec<RawFd>);

impl Drop for ReceivedFds {
    fn drop(&mut self) {
        for fd in self.0.drain(..) {
            unsafe {
                libc::close(fd);
            }
        }
    }
}

unsafe fn received_fds(message: &libc::msghdr) -> ReceivedFds {
    let mut fds = Vec::new();
    let mut cmsg = libc::CMSG_FIRSTHDR(message);
    while !cmsg.is_null() {
        if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
            let header = libc::CMSG_LEN(0) as usize;
            let length = (*cmsg).cmsg_len as usize;
            if length >= header {
                let count = (length - header) / std::mem::size_of::<RawFd>();
                let data = libc::CMSG_DATA(cmsg);
                for index in 0..count {
                    let mut fd: RawFd = -1;
                    std::ptr::copy_nonoverlapping(
                        data.add(index * std::mem::size_of::<RawFd>()),
                        (&mut fd as *mut RawFd).cast::<u8>(),
                        std::mem::size_of::<RawFd>(),
                    );
                    if fd >= 0 {
                        fds.push(fd);
                    }
                }
            }
        }
        cmsg = libc::CMSG_NXTHDR(message, cmsg);
    }
    ReceivedFds(fds)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NegotiateReply {
    schema: String,
    major: u32,
    minor: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadReply {
    cursor: Id,
    sequence: Counter,
    record: Value,
}

enum ReplyOutcome {
    Result(Value),
    Error(Reason),
}

enum IncomingPacket {
    Reply {
        id: Id,
        outcome: ReplyOutcome,
    },
    Event {
        topic: String,
        sequence: Counter,
        record: Value,
    },
    Resync {
        topic: String,
    },
    Heartbeat,
}

fn has_only_keys(object: &Map<String, Value>, allowed: &[&str]) -> bool {
    object.keys().all(|key| allowed.contains(&key.as_str()))
}

fn parse_incoming(value: &Value) -> Option<IncomingPacket> {
    let object = value.as_object()?;
    match object.get("type")?.as_str()? {
        "reply" => {
            if object.len() != 3 || !has_only_keys(object, &["type", "id", "result", "error"]) {
                return None;
            }
            let id = serde_json::from_value(object.get("id")?.clone()).ok()?;
            let outcome = match (object.get("result"), object.get("error")) {
                (Some(result), None) if !result.is_null() => ReplyOutcome::Result(result.clone()),
                (None, Some(error)) if !error.is_null() => {
                    ReplyOutcome::Error(serde_json::from_value(error.clone()).ok()?)
                }
                _ => return None,
            };
            Some(IncomingPacket::Reply { id, outcome })
        }
        "event" => {
            if object.len() != 4 || !has_only_keys(object, &["type", "topic", "sequence", "record"])
            {
                return None;
            }
            let topic = object.get("topic")?.as_str()?.to_string();
            let sequence: Counter = serde_json::from_value(object.get("sequence")?.clone()).ok()?;
            if sequence.get() == 0 {
                return None;
            }
            let record = object.get("record")?;
            if !record.is_object() {
                return None;
            }
            Some(IncomingPacket::Event {
                topic,
                sequence,
                record: record.clone(),
            })
        }
        "resync" => {
            if object.len() != 3 || !has_only_keys(object, &["type", "topic", "error"]) {
                return None;
            }
            let topic = object.get("topic")?.as_str()?.to_string();
            if object.get("error").and_then(Value::as_str) != Some("resync_required") {
                return None;
            }
            Some(IncomingPacket::Resync { topic })
        }
        "heartbeat" => (object.len() == 1).then_some(IncomingPacket::Heartbeat),
        _ => None,
    }
}

/// One local `SOCK_SEQPACKET` datagram endpoint.
pub(crate) struct SeqPacket {
    fd: RawFd,
}

impl SeqPacket {
    fn from_inherited(fd: RawFd) -> Option<Self> {
        let mut kind: libc::c_int = 0;
        let mut length = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_TYPE,
                &mut kind as *mut libc::c_int as *mut libc::c_void,
                &mut length,
            )
        };
        if rc != 0 || kind != libc::SOCK_SEQPACKET {
            return None;
        }
        let duplicate = unsafe { libc::dup(fd) };
        if duplicate < 0 {
            return None;
        }
        let packet = Self { fd: duplicate };
        packet.set_nonblocking()?;
        Some(packet)
    }

    pub(crate) fn connect(path: &str) -> io::Result<Self> {
        let fd =
            unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let packet = Self { fd };
        let bytes = path.as_bytes();
        if bytes.len() >= 108 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "socket path too long",
            ));
        }
        let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        address.sun_family = libc::AF_UNIX as libc::sa_family_t;
        for (slot, byte) in address.sun_path.iter_mut().zip(bytes.iter()) {
            *slot = *byte as libc::c_char;
        }
        let length =
            (std::mem::size_of::<libc::sa_family_t>() + bytes.len() + 1) as libc::socklen_t;
        let rc = unsafe {
            libc::connect(
                fd,
                &address as *const libc::sockaddr_un as *const libc::sockaddr,
                length,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        packet
            .set_nonblocking()
            .ok_or_else(|| io::Error::other("cannot make host socket non-blocking"))?;
        Ok(packet)
    }

    fn set_nonblocking(&self) -> Option<()> {
        let flags = unsafe { libc::fcntl(self.fd, libc::F_GETFL) };
        if flags < 0 {
            return None;
        }
        let rc = unsafe { libc::fcntl(self.fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
        (rc >= 0).then_some(())
    }

    pub(crate) fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let sent = unsafe {
            libc::send(
                self.fd,
                bytes.as_ptr() as *const libc::c_void,
                bytes.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn send_with_fd(&self, bytes: &[u8], fd: RawFd) -> io::Result<()> {
        let mut iov = libc::iovec {
            iov_base: bytes.as_ptr() as *mut libc::c_void,
            iov_len: bytes.len(),
        };
        let mut control = [0 as libc::c_long; 8];
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen =
            unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
        let sent = unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&message);
            if cmsg.is_null() {
                return Err(io::Error::other("missing control header"));
            }
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as libc::size_t;
            std::ptr::copy_nonoverlapping(
                (&fd as *const RawFd).cast::<u8>(),
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
            libc::sendmsg(self.fd, &message, libc::MSG_NOSIGNAL)
        };
        if sent < 0 {
            return Err(io::Error::last_os_error());
        }
        if sent as usize != bytes.len() {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "short seqpacket write with fd",
            ));
        }
        Ok(())
    }

    pub(crate) fn recv(&self) -> io::Result<Option<Vec<u8>>> {
        let mut buffer = vec![0u8; MAX_PACKET + 1];
        let mut iov = libc::iovec {
            iov_base: buffer.as_mut_ptr().cast(),
            iov_len: buffer.len(),
        };
        let mut control = [0 as libc::c_long; 32];
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = std::mem::size_of_val(&control);
        let received = unsafe { libc::recvmsg(self.fd, &mut message, libc::MSG_CMSG_CLOEXEC) };
        if received < 0 {
            let error = io::Error::last_os_error();
            if matches!(
                error.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) {
                return Ok(None);
            }
            return Err(error);
        }
        let fds = unsafe { received_fds(&message) };
        let control_truncated = message.msg_flags & libc::MSG_CTRUNC != 0;
        let control_received = message.msg_controllen > 0 || !fds.0.is_empty();
        if control_truncated || control_received {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected control data on login channel",
            ));
        }
        if received == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "peer closed the channel",
            ));
        }
        if message.msg_flags & libc::MSG_TRUNC != 0 || received as usize > MAX_PACKET {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "packet exceeds the 65536-byte limit",
            ));
        }
        buffer.truncate(received as usize);
        Ok(Some(buffer))
    }
}

impl Drop for SeqPacket {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
enum ChannelKey {
    Startup,
    Host {
        context: Context,
        host_generation: Id,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChannelPhase {
    Init,
    Negotiating,
    Reading,
    Subscribing,
    Subscribed,
}

struct Channel {
    socket: SeqPacket,
    phase: ChannelPhase,
    cursor: Option<Id>,
    sequence: Option<Counter>,
    last_record: Option<Value>,
    last_seen: Instant,
}

#[allow(clippy::large_enum_variant)]
enum PendingCall {
    Negotiate,
    Read,
    Subscribe,
    PrepareHost {
        scope: ConnectionScope,
        seq: u64,
    },
    ReservePanel {
        scope: ConnectionScope,
        seq: u64,
    },
    SetReservation {
        scope: ConnectionScope,
        output_id: String,
        owner: ObjectId,
        request_id: Id,
        expected_layout_revision: Counter,
    },
}

/// Shell-side client for the supervised startup and domain-host channels.
pub struct StartupChannelSource {
    startup_channel: Option<Channel>,
    hosts: BTreeMap<(Context, Id), Channel>,
    calls: BTreeMap<Id, (ChannelKey, PendingCall)>,
    next_call: u64,
    startup: Option<Startup>,
    latched_failed_hosts: BTreeSet<(Context, Id)>,
    capture: CaptureTransport,
    capture_key: Option<String>,
    started: bool,
    closed: bool,
}

impl StartupChannelSource {
    /// Consumes the inherited fd `3` only when it is an actual
    /// `SOCK_SEQPACKET` channel.
    pub fn from_inherited() -> Option<Self> {
        let socket = SeqPacket::from_inherited(3)?;
        Some(Self::with_startup_channel(socket))
    }

    fn with_startup_channel(socket: SeqPacket) -> Self {
        Self {
            startup_channel: Some(Channel {
                socket,
                phase: ChannelPhase::Init,
                cursor: None,
                sequence: None,
                last_record: None,
                last_seen: Instant::now(),
            }),
            hosts: BTreeMap::new(),
            calls: BTreeMap::new(),
            next_call: 0,
            startup: None,
            latched_failed_hosts: BTreeSet::new(),
            capture: CaptureTransport::new(),
            capture_key: None,
            started: false,
            closed: false,
        }
    }

    fn new_call_id(&mut self) -> Id {
        self.next_call = self.next_call.saturating_add(1);
        call_id(self.next_call)
    }

    fn channel_mut(&mut self, key: &ChannelKey) -> Option<&mut Channel> {
        match key {
            ChannelKey::Startup => self.startup_channel.as_mut(),
            ChannelKey::Host {
                context,
                host_generation,
            } => self
                .hosts
                .get_mut(&(context.clone(), host_generation.clone())),
        }
    }

    fn send_call(&mut self, key: &ChannelKey, op: &str, args: Value, call: PendingCall) -> bool {
        let id = self.new_call_id();
        let message = json!({
            "type": "call",
            "id": id,
            "op": op,
            "args": args,
        });
        let Ok(bytes) = serde_json::to_vec(&message) else {
            return false;
        };
        let sent = self
            .channel_mut(key)
            .is_some_and(|channel| channel.socket.send(&bytes).is_ok());
        if sent {
            self.calls.insert(id, (key.clone(), call));
        }
        sent
    }

    fn begin_channel(&mut self, key: &ChannelKey) {
        if let Some(channel) = self.channel_mut(key) {
            channel.phase = ChannelPhase::Negotiating;
            channel.last_seen = Instant::now();
        }
        self.send_call(
            key,
            "negotiate",
            json!({
                "schema": SCHEMA_NAME,
                "major": SCHEMA_MAJOR,
                "minor": SCHEMA_MINOR,
            }),
            PendingCall::Negotiate,
        );
    }

    fn request_read(&mut self, key: &ChannelKey) {
        match key {
            ChannelKey::Startup => {
                self.send_call(key, "read_startup", json!({}), PendingCall::Read);
            }
            ChannelKey::Host {
                context,
                host_generation,
            } => {
                self.send_call(
                    key,
                    "read_outputs",
                    json!({
                        "context": context,
                        "host_generation": host_generation,
                    }),
                    PendingCall::Read,
                );
            }
        }
        if let Some(channel) = self.channel_mut(key) {
            channel.phase = ChannelPhase::Reading;
            channel.cursor = None;
            channel.sequence = None;
            channel.last_record = None;
        }
    }

    fn subscribe(&mut self, key: &ChannelKey, cursor: Id) {
        let (op, args) = match key {
            ChannelKey::Startup => ("subscribe_startup", json!({ "cursor": cursor })),
            ChannelKey::Host { .. } => ("subscribe_outputs", json!({ "cursor": cursor })),
        };
        if let Some(channel) = self.channel_mut(key) {
            channel.phase = ChannelPhase::Subscribing;
            channel.cursor = Some(cursor);
        }
        self.send_call(key, op, args, PendingCall::Subscribe);
    }

    fn fail_channel(&mut self, key: &ChannelKey, events: &mut Vec<LoginEvent>) {
        self.close_channel(key, events, false);
    }

    fn fuse_channel(&mut self, key: &ChannelKey, events: &mut Vec<LoginEvent>) {
        self.close_channel(key, events, true);
    }

    fn close_channel(
        &mut self,
        key: &ChannelKey,
        events: &mut Vec<LoginEvent>,
        protocol_violation: bool,
    ) {
        match key {
            ChannelKey::Startup => {
                if !self.closed {
                    self.closed = true;
                    self.startup = None;
                    self.capture.reset();
                    self.capture_key = None;
                    self.startup_channel = None;
                    self.hosts.clear();
                    self.calls.clear();
                    events.push(LoginEvent::Startup(None));
                }
            }
            ChannelKey::Host {
                context,
                host_generation,
            } => {
                let host_key = (context.clone(), host_generation.clone());
                self.hosts.remove(&host_key);
                self.calls.retain(|_, (call_key, _)| call_key != key);
                if protocol_violation {
                    self.latched_failed_hosts.insert(host_key);
                }
                events.push(LoginEvent::Resync {
                    context: context.clone(),
                    host_generation: host_generation.clone(),
                });
            }
        }
    }

    fn reconcile_hosts(&mut self, startup: &Startup) {
        let mut desired = BTreeSet::new();
        for seat in &startup.seats {
            let Availability::Bound { value: host } = &seat.host else {
                continue;
            };
            let key = (seat.context.clone(), host.host_generation.clone());
            desired.insert(key.clone());
            if self.latched_failed_hosts.contains(&key) {
                continue;
            }
            if self.hosts.contains_key(&key) {
                continue;
            }
            let Ok(socket) = SeqPacket::connect(&host.control.socket_path) else {
                continue;
            };
            self.hosts.insert(
                key.clone(),
                Channel {
                    socket,
                    phase: ChannelPhase::Init,
                    cursor: None,
                    sequence: None,
                    last_record: None,
                    last_seen: Instant::now(),
                },
            );
            self.begin_channel(&ChannelKey::Host {
                context: key.0.clone(),
                host_generation: key.1.clone(),
            });
        }
        let stale: Vec<(Context, Id)> = self
            .hosts
            .keys()
            .filter(|key| !desired.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            self.hosts.remove(&key);
        }
        self.latched_failed_hosts
            .retain(|key| desired.contains(key));
    }

    fn drain_channel(&mut self, key: &ChannelKey, events: &mut Vec<LoginEvent>) {
        loop {
            let received = self.channel_mut(key).map(|channel| channel.socket.recv());
            let packet = match received {
                Some(Ok(Some(bytes))) => bytes,
                Some(Ok(None)) | None => break,
                Some(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                    self.fuse_channel(key, events);
                    break;
                }
                Some(Err(_)) => {
                    self.fail_channel(key, events);
                    break;
                }
            };
            let Ok(value) = decode_strict_packet(&packet) else {
                self.fuse_channel(key, events);
                break;
            };
            let Some(incoming) = parse_incoming(&value) else {
                self.fuse_channel(key, events);
                break;
            };
            if let Some(channel) = self.channel_mut(key) {
                channel.last_seen = Instant::now();
            }
            match incoming {
                IncomingPacket::Reply { id, outcome } => {
                    let Some((call_key, call)) = self.calls.remove(&id) else {
                        self.fuse_channel(key, events);
                        break;
                    };
                    if &call_key != key {
                        self.fuse_channel(key, events);
                        break;
                    }
                    self.handle_reply(key, call, outcome, events);
                }
                IncomingPacket::Event {
                    topic,
                    sequence,
                    record,
                } => {
                    self.handle_event(key, &topic, sequence, record, events);
                }
                IncomingPacket::Resync { topic } => {
                    if !matches!(
                        (key, topic.as_str()),
                        (ChannelKey::Startup, "startup") | (ChannelKey::Host { .. }, "outputs")
                    ) {
                        self.fuse_channel(key, events);
                        break;
                    }
                    self.resync(key, events);
                }
                IncomingPacket::Heartbeat => {}
            }
        }
    }

    fn handle_reply(
        &mut self,
        key: &ChannelKey,
        call: PendingCall,
        outcome: ReplyOutcome,
        events: &mut Vec<LoginEvent>,
    ) {
        if let ReplyOutcome::Error(reason) = outcome {
            if reason == Reason::ProtocolMismatch {
                self.fuse_channel(key, events);
                return;
            }
            match call {
                PendingCall::Negotiate | PendingCall::Read | PendingCall::Subscribe => {
                    self.fail_channel(key, events);
                }
                PendingCall::PrepareHost { scope, seq } => {
                    events.push(LoginEvent::HostRejected { scope, seq, reason });
                }
                PendingCall::ReservePanel { scope, seq } => {
                    events.push(LoginEvent::ReserveRejected { scope, seq, reason });
                }
                PendingCall::SetReservation {
                    scope,
                    output_id,
                    owner,
                    request_id,
                    expected_layout_revision,
                } => events.push(LoginEvent::SetReservationFailed {
                    scope,
                    output_id,
                    owner,
                    request_id,
                    expected_layout_revision,
                    reason,
                }),
            }
            return;
        }
        let ReplyOutcome::Result(result) = outcome else {
            return;
        };
        if !result.is_object() {
            self.fuse_channel(key, events);
            return;
        }
        match call {
            PendingCall::Negotiate => {
                let Ok(reply) = serde_json::from_value::<NegotiateReply>(result) else {
                    self.fuse_channel(key, events);
                    return;
                };
                if reply.schema != SCHEMA_NAME
                    || reply.major != SCHEMA_MAJOR
                    || reply.minor != SCHEMA_MINOR
                {
                    self.fuse_channel(key, events);
                    return;
                }
                self.request_read(key);
            }
            PendingCall::Read => {
                let Ok(reply) = serde_json::from_value::<ReadReply>(result) else {
                    self.fuse_channel(key, events);
                    return;
                };
                if reply.sequence.get() == 0 || !reply.record.is_object() {
                    self.fuse_channel(key, events);
                    return;
                }
                if let Some(channel) = self.channel_mut(key) {
                    channel.cursor = Some(reply.cursor.clone());
                    channel.phase = ChannelPhase::Subscribing;
                }
                if !self.accept_record(key, reply.sequence, reply.record, events) {
                    self.fuse_channel(key, events);
                    return;
                }
                self.subscribe(key, reply.cursor);
            }
            PendingCall::Subscribe => {
                if !result.as_object().is_some_and(Map::is_empty) {
                    self.fuse_channel(key, events);
                    return;
                }
                if let Some(channel) = self.channel_mut(key) {
                    if channel.phase == ChannelPhase::Subscribing {
                        channel.phase = ChannelPhase::Subscribed;
                    }
                }
            }
            PendingCall::PrepareHost { scope, seq } => {
                let Ok(binding) = serde_json::from_value::<HostBinding>(result) else {
                    self.fuse_channel(key, events);
                    return;
                };
                if binding.validate().is_err() {
                    self.fuse_channel(key, events);
                    return;
                };
                events.push(LoginEvent::HostBound {
                    scope,
                    seq,
                    host: binding.host,
                    binding_id: binding.binding_id,
                    expires_at_ns: binding.expires_at_ns,
                });
            }
            PendingCall::ReservePanel { scope, seq } => {
                let Ok(reply) = serde_json::from_value::<ReserveReply>(result) else {
                    self.fuse_channel(key, events);
                    return;
                };
                if reply.validate().is_err() {
                    self.fuse_channel(key, events);
                    return;
                };
                events.push(LoginEvent::ReserveGranted {
                    scope,
                    seq,
                    request_id: reply.request_id,
                    expires_at_ns: reply.expires_at_ns,
                });
            }
            PendingCall::SetReservation { scope, .. } => {
                let Ok(receipt) = serde_json::from_value::<PanelReceipt>(result) else {
                    self.fuse_channel(key, events);
                    return;
                };
                if receipt.validate().is_err() {
                    self.fuse_channel(key, events);
                    return;
                };
                events.push(LoginEvent::PanelReceipt { scope, receipt });
            }
        }
    }

    fn accept_record(
        &mut self,
        key: &ChannelKey,
        sequence: Counter,
        record: Value,
        events: &mut Vec<LoginEvent>,
    ) -> bool {
        match key {
            ChannelKey::Startup => {
                let Ok(startup) = serde_json::from_value::<Startup>(record) else {
                    return false;
                };
                if startup.validate().is_err() {
                    return false;
                }
                if self
                    .startup
                    .as_ref()
                    .is_some_and(|existing| existing.login.id != startup.login.id)
                {
                    return false;
                }
                let desired_hosts: BTreeSet<(Context, Id)> = startup
                    .seats
                    .iter()
                    .filter_map(|seat| match &seat.host {
                        Availability::Bound { value } => {
                            Some((seat.context.clone(), value.host_generation.clone()))
                        }
                        Availability::Unavailable { .. } => None,
                    })
                    .collect();
                self.latched_failed_hosts
                    .retain(|key| desired_hosts.contains(key));
                let capture_key = serde_json::to_string(&startup).unwrap_or_default();
                if self.capture_key.as_deref() != Some(capture_key.as_str()) {
                    self.capture.reset();
                    self.capture_key = Some(capture_key);
                }
                self.startup = Some(startup.clone());
                if let Some(channel) = self.channel_mut(key) {
                    channel.sequence = Some(sequence);
                    channel.last_record =
                        Some(serde_json::to_value(&startup).unwrap_or(Value::Null));
                }
                events.push(LoginEvent::Startup(Some(startup)));
            }
            ChannelKey::Host {
                context,
                host_generation,
            } => {
                let Ok(view) = serde_json::from_value::<OutputViewRecord>(record) else {
                    return false;
                };
                if view.validate().is_err() {
                    return false;
                }
                if view.context() != context || view.host_generation() != host_generation {
                    return false;
                }
                let serialized = serde_json::to_value(&view).unwrap_or(Value::Null);
                if let Some(channel) = self.channel_mut(key) {
                    channel.sequence = Some(sequence);
                    channel.last_record = Some(serialized);
                }
                events.push(LoginEvent::OutputView(view));
            }
        }
        true
    }

    fn handle_event(
        &mut self,
        key: &ChannelKey,
        topic: &str,
        sequence: Counter,
        record: Value,
        events: &mut Vec<LoginEvent>,
    ) {
        let topic_matches = matches!(
            (key, topic),
            (ChannelKey::Startup, "startup") | (ChannelKey::Host { .. }, "outputs")
        );
        if !topic_matches {
            self.fuse_channel(key, events);
            return;
        }
        let (previous, last) = self
            .channel_mut(key)
            .map(|channel| (channel.sequence, channel.last_record.clone()))
            .unwrap_or((None, None));
        if previous == Some(sequence) {
            if last.as_ref() == Some(&record) {
                return;
            }
            self.resync(key, events);
            return;
        }
        let expected = previous.map(|value| Counter(value.get().saturating_add(1)));
        if expected != Some(sequence) {
            self.resync(key, events);
            return;
        }
        if !self.accept_record(key, sequence, record, events) {
            self.fuse_channel(key, events);
        }
    }

    fn resync(&mut self, key: &ChannelKey, events: &mut Vec<LoginEvent>) {
        match key {
            ChannelKey::Startup => {
                self.startup = None;
                self.capture.reset();
                self.capture_key = None;
                if let Some(channel) = self.channel_mut(key) {
                    channel.sequence = None;
                    channel.last_record = None;
                    channel.cursor = None;
                }
                events.push(LoginEvent::Startup(None));
                self.request_read(key);
            }
            ChannelKey::Host {
                context,
                host_generation,
            } => {
                if let Some(channel) = self.channel_mut(key) {
                    channel.sequence = None;
                    channel.last_record = None;
                    channel.cursor = None;
                }
                events.push(LoginEvent::Resync {
                    context: context.clone(),
                    host_generation: host_generation.clone(),
                });
                self.request_read(key);
            }
        }
    }

    fn host_key(&self, scope: &ConnectionScope) -> Option<ChannelKey> {
        self.hosts
            .contains_key(&(scope.context.clone(), scope.host_generation.clone()))
            .then(|| ChannelKey::Host {
                context: scope.context.clone(),
                host_generation: scope.host_generation.clone(),
            })
    }

    fn capture_login(&self) -> Option<luwe_shell_core::ids::LoginRef> {
        let startup = self.startup.as_ref()?;
        Some(luwe_shell_core::ids::LoginRef::new(
            startup.login.id.as_str(),
            crate::formal::generation_u64(&startup.login.generation),
        ))
    }

    fn capture_context(&self, interaction: &InteractionContext) -> Option<Context> {
        let startup = self.startup.as_ref()?;
        let mut matches = startup.seats.iter().filter(|seat| {
            seat.context.seat.id.as_str() == interaction.seat.id.as_str()
                && seat.context.login.id.as_str() == interaction.login.id.as_str()
        });
        let first = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        Some(first.context.clone())
    }
}

impl LoginSource for StartupChannelSource {
    fn take_events(&mut self) -> Vec<LoginEvent> {
        let mut events = Vec::new();
        if self.closed {
            return events;
        }
        if !self.started {
            self.started = true;
            if self.startup_channel.is_some() {
                self.begin_channel(&ChannelKey::Startup);
            }
        }
        if let Some(startup) = self.startup.clone() {
            self.reconcile_hosts(&startup);
        }
        let stale: Vec<ChannelKey> = self
            .hosts
            .iter()
            .filter(|(_, channel)| channel.last_seen.elapsed() > LIVENESS_LIMIT)
            .map(|((context, host_generation), _)| ChannelKey::Host {
                context: context.clone(),
                host_generation: host_generation.clone(),
            })
            .chain(
                self.startup_channel
                    .as_ref()
                    .filter(|channel| channel.last_seen.elapsed() > LIVENESS_LIMIT)
                    .map(|_| ChannelKey::Startup),
            )
            .collect();
        for key in stale {
            self.fail_channel(&key, &mut events);
            if self.closed {
                return events;
            }
        }
        self.drain_channel(&ChannelKey::Startup, &mut events);
        let host_keys: Vec<(Context, Id)> = self.hosts.keys().cloned().collect();
        for (context, host_generation) in host_keys {
            self.drain_channel(
                &ChannelKey::Host {
                    context,
                    host_generation,
                },
                &mut events,
            );
        }
        events
    }

    fn prepare_host(
        &mut self,
        scope: &ConnectionScope,
        seq: u64,
        target: &Target,
        window: &ObjectId,
        owner: &ObjectId,
        rect: Rect,
        expected_layout_revision: Counter,
    ) {
        let Some(key) = self.host_key(scope) else {
            return;
        };
        self.send_call(
            &key,
            "prepare_host",
            json!({
                "target": target,
                "window": window,
                "owner": owner,
                "rect": rect,
                "expected_layout_revision": expected_layout_revision,
            }),
            PendingCall::PrepareHost {
                scope: scope.clone(),
                seq,
            },
        );
    }

    fn attach_host(
        &mut self,
        _scope: &ConnectionScope,
        _output_id: &str,
        _window: &ObjectId,
        _host: &Ref,
        binding_id: &Id,
        panel_wayland: &Endpoint,
        surface: Option<&gdk::Surface>,
    ) -> PanelAttachOutcome {
        // `attached` only binds the surface; mapping still arrives through the
        // authoritative output view. A non-Wayland display cannot consume the
        // binding and is never reported as mapped.
        surface
            .map(|surface| {
                crate::panel_wayland::attach_panel_surface(surface, binding_id, panel_wayland)
            })
            .unwrap_or(PanelAttachOutcome::Unavailable)
    }

    fn reserve_panel(
        &mut self,
        scope: &ConnectionScope,
        seq: u64,
        target: &Target,
        owner: &ObjectId,
        expected_layout_revision: Counter,
    ) {
        let Some(key) = self.host_key(scope) else {
            return;
        };
        self.send_call(
            &key,
            "reserve_panel_request",
            json!({
                "target": target,
                "owner": owner,
                "expected_layout_revision": expected_layout_revision,
            }),
            PendingCall::ReservePanel {
                scope: scope.clone(),
                seq,
            },
        );
    }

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
    ) {
        let Some(key) = self.host_key(scope) else {
            return;
        };
        self.send_call(
            &key,
            "set_panel_reservation",
            json!({
                "target": target,
                "owner": owner,
                "expected_layout_revision": expected_layout_revision,
                "request_id": request_id,
                "edge": edge,
                "pixels": pixels,
            }),
            PendingCall::SetReservation {
                scope: scope.clone(),
                output_id: output_id.to_string(),
                owner: owner.clone(),
                request_id: request_id.clone(),
                expected_layout_revision,
            },
        );
    }

    fn derives_capture_from_startup(&self) -> bool {
        true
    }

    fn request_screenshot(&mut self, context: &InteractionContext, request_id: u64) {
        let Some(login_context) = self.capture_context(context) else {
            return;
        };
        let Some(login) = self.capture_login() else {
            return;
        };
        let Some(seat) = self
            .startup
            .as_ref()
            .and_then(|startup| startup.seat(&login_context))
        else {
            return;
        };
        let Availability::Bound { value: endpoint } = seat.screenshot.clone() else {
            return;
        };
        self.capture
            .request_screenshot(login, request_id, login_context, endpoint);
    }

    fn start_recording(&mut self, context: &InteractionContext, request_id: u64) {
        let Some(login_context) = self.capture_context(context) else {
            return;
        };
        let Some(login) = self.capture_login() else {
            return;
        };
        let Some(seat) = self
            .startup
            .as_ref()
            .and_then(|startup| startup.seat(&login_context))
        else {
            return;
        };
        let (Availability::Bound { value: screencast }, Availability::Bound { value: recorder }) =
            (seat.screencast.clone(), seat.recorder.clone())
        else {
            return;
        };
        self.capture
            .start_recording(login, request_id, login_context, screencast, recorder);
    }

    fn stop_recording(
        &mut self,
        _context: &InteractionContext,
        session_id: Option<&str>,
        request_id: u64,
    ) {
        self.capture.stop_recording(session_id, request_id);
    }

    fn open_screenshot(&mut self, _context: &InteractionContext, location: &str) {
        self.capture.open_screenshot(location);
    }

    fn take_capture_events(&mut self) -> Vec<crate::capture::CaptureEvent> {
        let Some(login) = self.capture_login() else {
            return Vec::new();
        };
        self.capture.take_events(&login)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luwe_shell_core::architecture::login_input::{
        Endpoint, HostEndpoint, RefKind, SeatBinding,
    };
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::io::FromRawFd;
    use std::os::unix::net::UnixStream;
    use std::thread;

    fn seqpacket_pair() -> (SeqPacket, UnixStream) {
        let mut fds = [0 as libc::c_int; 2];
        let rc = unsafe {
            libc::socketpair(
                libc::AF_UNIX,
                libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
                0,
                fds.as_mut_ptr(),
            )
        };
        assert_eq!(rc, 0, "socketpair");
        let server = unsafe { UnixStream::from_raw_fd(fds[0]) };
        let duplicate = unsafe { libc::dup(fds[1]) };
        unsafe {
            libc::close(fds[1]);
        }
        let client = SeqPacket { fd: duplicate };
        assert!(client.set_nonblocking().is_some());
        (client, server)
    }

    fn read_packet(stream: &UnixStream) -> Value {
        let mut buffer = [0u8; MAX_PACKET];
        let mut handle = stream;
        let size = handle.read(&mut buffer).expect("read packet");
        serde_json::from_slice(&buffer[..size]).expect("json packet")
    }

    fn write_packet(stream: &UnixStream, value: Value) {
        let bytes = serde_json::to_vec(&value).expect("json");
        let mut handle = stream;
        handle.write_all(&bytes).expect("write packet");
    }

    fn write_raw(stream: &UnixStream, bytes: &[u8]) {
        let sent = unsafe {
            libc::send(
                stream.as_raw_fd(),
                bytes.as_ptr().cast(),
                bytes.len(),
                libc::MSG_NOSIGNAL,
            )
        };
        assert_eq!(sent, bytes.len() as isize, "write raw packet");
    }

    fn write_with_fd(stream: &UnixStream, bytes: &[u8], fd: RawFd) {
        let mut iov = libc::iovec {
            iov_base: bytes.as_ptr() as *mut libc::c_void,
            iov_len: bytes.len(),
        };
        let mut control = [0 as libc::c_long; 8];
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen =
            unsafe { libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) } as usize;
        let sent = unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&message);
            assert!(!cmsg.is_null(), "control header");
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as libc::size_t;
            std::ptr::copy_nonoverlapping(
                (&fd as *const RawFd).cast::<u8>(),
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
            libc::sendmsg(stream.as_raw_fd(), &message, libc::MSG_NOSIGNAL)
        };
        assert_eq!(sent, bytes.len() as isize, "write packet with fd");
    }

    fn test_id(letter: char) -> Id {
        Id::parse(&letter.to_string().repeat(32)).expect("id")
    }

    fn test_ref(kind: RefKind, id: char, generation: char) -> Ref {
        Ref::new(kind, test_id(id).as_str(), test_id(generation).as_str()).expect("ref")
    }

    fn test_context() -> Context {
        Context {
            login: test_ref(RefKind::Login, '1', '2'),
            domain: test_ref(RefKind::Domain, '3', '4'),
            seat: test_ref(RefKind::Seat, '5', '6'),
            attachment_generation: test_id('7'),
        }
    }

    fn test_startup() -> Startup {
        let login = test_ref(RefKind::Login, '1', '2');
        Startup {
            login,
            shell_generation: test_id('8'),
            session_generation: test_id('9'),
            seats: Vec::new(),
        }
    }

    fn test_startup_with_host(host_generation: Id) -> Startup {
        Startup {
            seats: vec![SeatBinding {
                context: test_context(),
                host: Availability::Bound {
                    value: HostEndpoint {
                        control: Endpoint {
                            socket_path: "/nonexistent/luwe-host-control.sock".into(),
                            generation: test_id('b'),
                        },
                        panel_wayland: Availability::Bound {
                            value: Endpoint {
                                socket_path: "/nonexistent/luwe-panel-wayland.sock".into(),
                                generation: test_id('b'),
                            },
                        },
                        host_generation,
                    },
                },
                screenshot: Availability::Unavailable {
                    reason: Reason::NotReady,
                },
                screencast: Availability::Unavailable {
                    reason: Reason::NotReady,
                },
                recorder: Availability::Unavailable {
                    reason: Reason::NotReady,
                },
            }],
            ..test_startup()
        }
    }

    fn startup_after_negotiate() -> (StartupChannelSource, UnixStream, Value) {
        let (client, server) = seqpacket_pair();
        let mut source = StartupChannelSource::with_startup_channel(client);
        assert!(source.take_events().is_empty());
        let negotiate = read_packet(&server);
        (source, server, negotiate)
    }

    fn assert_startup_fused(
        source: &mut StartupChannelSource,
        events: Vec<LoginEvent>,
        context: &str,
    ) {
        assert!(
            matches!(events.as_slice(), [LoginEvent::Startup(None)]),
            "{context}: expected one Startup(None), got {events:?}"
        );
        assert!(source.closed, "{context}: channel did not close");
        assert!(
            source.startup_channel.is_none(),
            "{context}: startup channel was retained"
        );
        assert!(
            source.take_events().is_empty(),
            "{context}: a closed startup channel produced more events"
        );
    }

    fn host_source(
        host_generation: Id,
    ) -> (StartupChannelSource, (Context, Id), UnixStream, UnixStream) {
        let (startup_client, startup_server) = seqpacket_pair();
        let (host_client, host_server) = seqpacket_pair();
        let mut source = StartupChannelSource::with_startup_channel(startup_client);
        source.started = true;
        let context = test_context();
        let key = (context.clone(), host_generation.clone());
        source.hosts.insert(
            key.clone(),
            Channel {
                socket: host_client,
                phase: ChannelPhase::Subscribed,
                cursor: None,
                sequence: None,
                last_record: None,
                last_seen: Instant::now(),
            },
        );
        (source, key, host_server, startup_server)
    }

    fn host_channel_key(key: &(Context, Id)) -> ChannelKey {
        ChannelKey::Host {
            context: key.0.clone(),
            host_generation: key.1.clone(),
        }
    }

    #[test]
    fn startup_channel_negotiates_reads_and_subscribes() {
        let (client, server) = seqpacket_pair();
        let startup = test_startup();
        let server_startup = startup.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let host = thread::spawn(move || {
            let negotiate = read_packet(&server);
            assert_eq!(negotiate["op"], "negotiate");
            assert_eq!(negotiate["args"]["schema"], SCHEMA_NAME);
            write_packet(
                &server,
                json!({
                    "type": "reply",
                    "id": negotiate["id"],
                    "result": { "schema": SCHEMA_NAME, "major": 1, "minor": 0 },
                }),
            );
            let read = read_packet(&server);
            assert_eq!(read["op"], "read_startup");
            write_packet(
                &server,
                json!({
                    "type": "reply",
                    "id": read["id"],
                    "result": {
                        "cursor": test_id('a'),
                        "sequence": "10",
                        "record": server_startup,
                    },
                }),
            );
            let subscribe = read_packet(&server);
            assert_eq!(subscribe["op"], "subscribe_startup");
            write_packet(
                &server,
                json!({
                    "type": "reply",
                    "id": subscribe["id"],
                    "result": {},
                }),
            );
            write_packet(
                &server,
                json!({
                    "type": "event",
                    "topic": "startup",
                    "sequence": "11",
                    "record": startup,
                }),
            );
            let _ = done_rx.recv();
        });
        let mut source = StartupChannelSource::with_startup_channel(client);
        let mut events = Vec::new();
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        while Instant::now() < deadline && events.len() < 2 {
            events.extend(source.take_events());
            thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = done_tx.send(());
        host.join().expect("fake startup server");
        assert_eq!(events.len(), 2, "read plus subscribed replacement");
        assert!(matches!(events[0], LoginEvent::Startup(Some(_))));
        assert!(matches!(events[1], LoginEvent::Startup(Some(_))));
    }

    #[test]
    fn strict_packet_decoder_rejects_duplicate_keys_and_unknown_fields() {
        assert!(decode_strict_packet(br#"{"a":1,"a":2}"#).is_err());
        assert!(decode_strict_packet(br#"{"a":{"b":1,"b":2}}"#).is_err());
        assert!(decode_strict_packet(br#"{"a":[{"b":1,"b":2}]}"#).is_err());
        assert!(decode_strict_packet(br#"{"type":"heartbeat"} trailing"#).is_err());
        assert!(
            decode_strict_packet(&[b'{', b'"', b'x', b'"', b':', b'"', 0xff, b'"', b'}']).is_err()
        );
        assert!(decode_strict_packet(br#"{"ok":true,"items":[1,{"nested":null}]}"#).is_ok());

        let id = test_id('a');
        assert!(parse_incoming(&json!({
            "type": "reply",
            "id": id,
            "result": {},
            "error": "conflict",
        }))
        .is_none());
        assert!(parse_incoming(&json!({
            "type": "heartbeat",
            "extra": true,
        }))
        .is_none());
        assert!(parse_incoming(&json!({
            "type": "resync",
            "topic": "startup",
            "error": "conflict",
        }))
        .is_none());
        assert!(parse_incoming(&json!({
            "type": "event",
            "topic": "startup",
            "sequence": "0",
            "record": {},
        }))
        .is_none());
    }

    #[test]
    fn protocol_mismatch_and_malformed_startup_replies_fuse_channel() {
        let (mut source, server, negotiate) = startup_after_negotiate();
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": negotiate["id"],
                "error": "protocol_mismatch",
            }),
        );
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "protocol_mismatch error");

        let (mut source, server, negotiate) = startup_after_negotiate();
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": negotiate["id"],
                "result": { "schema": SCHEMA_NAME, "major": 2, "minor": 0 },
            }),
        );
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "unsupported schema version");

        let (mut source, server, negotiate) = startup_after_negotiate();
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": negotiate["id"],
                "result": {
                    "schema": SCHEMA_NAME,
                    "major": 1,
                    "minor": 0,
                    "extra": true,
                },
            }),
        );
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "unknown negotiate result field");

        let (mut source, server, negotiate) = startup_after_negotiate();
        let id = negotiate["id"].as_str().expect("negotiate id");
        let duplicate = format!(
            r#"{{"type":"reply","id":"{id}","result":{{"schema":"{SCHEMA_NAME}","major":1,"minor":0}},"type":"reply"}}"#
        );
        write_raw(&server, duplicate.as_bytes());
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "duplicate JSON key");

        let (mut source, server, _negotiate) = startup_after_negotiate();
        write_raw(&server, &[0xff, 0xfe, 0x00]);
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "invalid UTF-8");

        let (mut source, server, negotiate) = startup_after_negotiate();
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": negotiate["id"],
                "result": { "schema": SCHEMA_NAME, "major": 1, "minor": 0 },
            }),
        );
        assert!(source.take_events().is_empty());
        let read = read_packet(&server);
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": read["id"],
                "result": {
                    "cursor": test_id('a'),
                    "sequence": "0",
                    "record": test_startup(),
                },
            }),
        );
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "zero read sequence");

        let (mut source, server, negotiate) = startup_after_negotiate();
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": negotiate["id"],
                "result": { "schema": SCHEMA_NAME, "major": 1, "minor": 0 },
            }),
        );
        assert!(source.take_events().is_empty());
        let read = read_packet(&server);
        let mut invalid_startup = test_startup_with_host(test_id('c'));
        invalid_startup.seats[0].context.login = test_ref(RefKind::Login, '3', '4');
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": read["id"],
                "result": {
                    "cursor": test_id('a'),
                    "sequence": "1",
                    "record": invalid_startup,
                },
            }),
        );
        let events = source.take_events();
        assert_startup_fused(&mut source, events, "invalid Startup record");
    }

    #[test]
    fn host_protocol_violation_latches_only_that_generation() {
        let host_generation = test_id('c');
        let newer_generation = test_id('d');
        let (mut source, key, server, _startup_server) = host_source(host_generation.clone());
        write_raw(&server, br#"{"type":"heartbeat","type":"heartbeat"}"#);
        let events = source.take_events();
        assert!(
            matches!(
                events.as_slice(),
                [LoginEvent::Resync {
                    context,
                    host_generation: generation,
                }] if context == &key.0 && generation == &key.1
            ),
            "protocol violation must invalidate the host view: {events:?}"
        );
        assert!(source.hosts.is_empty());
        assert!(source.latched_failed_hosts.contains(&key));

        let same = test_startup_with_host(host_generation);
        source.reconcile_hosts(&same);
        assert!(
            source.hosts.is_empty(),
            "the failed host generation must not reconnect before a new Startup"
        );
        assert!(source.latched_failed_hosts.contains(&key));

        let newer = test_startup_with_host(newer_generation);
        source.reconcile_hosts(&newer);
        assert!(
            !source.latched_failed_hosts.contains(&key),
            "a Startup without the failed generation must clear the latch"
        );
    }

    #[test]
    fn oversized_and_unexpected_fd_packets_fuse_host_channel() {
        let host_generation = test_id('c');
        let (mut source, key, server, _startup_server) = host_source(host_generation.clone());
        let heartbeat = br#"{"type":"heartbeat"}"#;
        let mut padded = vec![b' '; MAX_PACKET + 1 - heartbeat.len()];
        padded.extend_from_slice(heartbeat);
        write_raw(&server, &padded);
        let events = source.take_events();
        assert!(
            matches!(events.as_slice(), [LoginEvent::Resync { .. }]),
            "oversized packet must invalidate the host channel: {events:?}"
        );
        assert!(source.latched_failed_hosts.contains(&key));

        let host_generation = test_id('d');
        let (mut source, key, server, _startup_server) = host_source(host_generation);
        let fd = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
        assert!(fd >= 0, "open /dev/null");
        write_with_fd(&server, br#"{"type":"heartbeat"}"#, fd);
        unsafe {
            libc::close(fd);
        }
        let events = source.take_events();
        assert!(
            matches!(events.as_slice(), [LoginEvent::Resync { .. }]),
            "unexpected SCM_RIGHTS must invalidate the host channel: {events:?}"
        );
        assert!(source.latched_failed_hosts.contains(&key));
    }

    #[test]
    fn set_reservation_error_is_reported_and_protocol_mismatch_fuses() {
        let host_generation = test_id('c');
        let (mut source, key, server, _startup_server) = host_source(host_generation.clone());
        let channel_key = host_channel_key(&key);
        let scope = ConnectionScope {
            context: key.0.clone(),
            host_generation: key.1.clone(),
            connection: 1,
        };
        let output_id = "output.test";
        let owner = ObjectId::parse("group.bottom-taskbar").expect("owner");
        let request_id = test_id('e');
        let call = call_id(1);
        source.calls.insert(
            call.clone(),
            (
                channel_key.clone(),
                PendingCall::SetReservation {
                    scope: scope.clone(),
                    output_id: output_id.to_string(),
                    owner: owner.clone(),
                    request_id: request_id.clone(),
                    expected_layout_revision: Counter(21),
                },
            ),
        );
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": call,
                "error": "conflict",
            }),
        );
        let events = source.take_events();
        assert!(
            matches!(
                events.as_slice(),
                [LoginEvent::SetReservationFailed {
                    scope: event_scope,
                    output_id: event_output,
                    owner: event_owner,
                    request_id: event_request,
                    expected_layout_revision: event_revision,
                    reason: Reason::Conflict,
                }] if event_scope == &scope
                    && event_output == output_id
                    && event_owner == &owner
                    && event_request == &request_id
                    && *event_revision == Counter(21)
            ),
            "terminal error must settle the original request: {events:?}"
        );
        assert!(source.hosts.contains_key(&key));
        assert!(source.latched_failed_hosts.is_empty());

        let call = call_id(2);
        source.calls.insert(
            call.clone(),
            (
                channel_key,
                PendingCall::SetReservation {
                    scope,
                    output_id: output_id.to_string(),
                    owner,
                    request_id,
                    expected_layout_revision: Counter(21),
                },
            ),
        );
        write_packet(
            &server,
            json!({
                "type": "reply",
                "id": call,
                "error": "protocol_mismatch",
            }),
        );
        let events = source.take_events();
        assert!(
            matches!(events.as_slice(), [LoginEvent::Resync { .. }]),
            "protocol_mismatch on a request must fuse the channel: {events:?}"
        );
        assert!(source.latched_failed_hosts.contains(&key));
    }
}
