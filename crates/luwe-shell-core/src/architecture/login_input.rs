//! Formal login input contracts (C-218–C-222).
//!
//! This module owns the frozen 1.0 wire types, their validation and the
//! Shell-side state machine for verified outputs, placeholder wishes, panel
//! host bindings and capture endpoint availability. Transports live in
//! `luwe-shell`; this module never opens a socket.

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::architecture::assembly::DefaultAssembly;
use crate::architecture::geometry::{self, TaskbarWindowSpec, TASKBAR_HORIZONTAL_GAP};
use crate::model::Size as ModelSize;

pub const SCHEMA_NAME: &str = "org.luwe.shell.login-input";
pub const SCHEMA_MAJOR: u32 = 1;
pub const SCHEMA_MINOR: u32 = 0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError {
    message: String,
}

impl SchemaError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for SchemaError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SchemaError {}

fn validate_id(value: &str) -> Result<(), SchemaError> {
    if value.len() != 32
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(SchemaError::new(
            "Id must be 32 lowercase hexadecimal characters",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(String);

impl Id {
    pub fn parse(value: &str) -> Result<Self, SchemaError> {
        validate_id(value)?;
        Ok(Self(value.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for Id {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(String);

impl ObjectId {
    pub fn parse(value: &str) -> Result<Self, SchemaError> {
        if value.is_empty()
            || value.len() > 128
            || !value.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            })
        {
            return Err(SchemaError::new(
                "ObjectId must be 1..128 lowercase object-id characters",
            ));
        }
        Ok(Self(value.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for ObjectId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ObjectId {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::parse(&value).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Counter(pub u64);

impl Counter {
    pub fn get(self) -> u64 {
        self.0
    }
}

impl Serialize for Counter {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0.to_string())
    }
}

impl<'de> Deserialize<'de> for Counter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        if value.is_empty()
            || !value.bytes().all(|byte| byte.is_ascii_digit())
            || (value.len() > 1 && value.starts_with('0'))
        {
            return Err(serde::de::Error::custom(
                "Counter must be a canonical unsigned decimal string",
            ));
        }
        value
            .parse::<u64>()
            .map(Counter)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    ProtocolMismatch,
    InvalidArgument,
    Unsupported,
    Unauthenticated,
    AuthorityUnavailable,
    NotAvailable,
    NotAuthorized,
    NotReady,
    StaleGeneration,
    StaleRevision,
    RequestExpired,
    Revoked,
    Conflict,
    ResourceLimit,
    ResyncRequired,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProtocolMismatch => "protocol_mismatch",
            Self::InvalidArgument => "invalid_argument",
            Self::Unsupported => "unsupported",
            Self::Unauthenticated => "unauthenticated",
            Self::AuthorityUnavailable => "authority_unavailable",
            Self::NotAvailable => "not_available",
            Self::NotAuthorized => "not_authorized",
            Self::NotReady => "not_ready",
            Self::StaleGeneration => "stale_generation",
            Self::StaleRevision => "stale_revision",
            Self::RequestExpired => "request_expired",
            Self::Revoked => "revoked",
            Self::Conflict => "conflict",
            Self::ResourceLimit => "resource_limit",
            Self::ResyncRequired => "resync_required",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Login,
    Domain,
    Seat,
    Output,
    PanelHost,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ref {
    pub kind: RefKind,
    pub id: Id,
    pub generation: Id,
}

impl Ref {
    pub fn new(kind: RefKind, id: &str, generation: &str) -> Result<Self, SchemaError> {
        Ok(Self {
            kind,
            id: Id::parse(id)?,
            generation: Id::parse(generation)?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub login: Ref,
    pub domain: Ref,
    pub seat: Ref,
    pub attachment_generation: Id,
}

impl Context {
    pub fn validate(&self) -> Result<(), SchemaError> {
        if self.login.kind != RefKind::Login {
            return Err(SchemaError::new("context.login must be kind login"));
        }
        if self.domain.kind != RefKind::Domain {
            return Err(SchemaError::new("context.domain must be kind domain"));
        }
        if self.seat.kind != RefKind::Seat {
            return Err(SchemaError::new("context.seat must be kind seat"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

fn validate_path(path: &str) -> Result<(), SchemaError> {
    if !path.starts_with('/') || path.is_empty() || path.len() > 107 || path.contains('\0') {
        return Err(SchemaError::new(
            "socket path must be an absolute UTF-8 Unix path of at most 107 bytes",
        ));
    }
    if path
        .split('/')
        .any(|segment| segment == "." || segment == "..")
    {
        return Err(SchemaError::new(
            "socket path must not contain dot path segments",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub socket_path: String,
    pub generation: Id,
}

impl Endpoint {
    pub fn validate(&self) -> Result<(), SchemaError> {
        validate_path(&self.socket_path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostEndpoint {
    pub control: Endpoint,
    pub panel_wayland: Availability<Endpoint>,
    pub host_generation: Id,
}

impl HostEndpoint {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.control.validate()?;
        if let Availability::Bound { value } = &self.panel_wayland {
            value.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortalEndpoint {
    pub bus_socket_path: String,
    pub owner: String,
    pub generation: Id,
}

impl PortalEndpoint {
    pub fn validate(&self) -> Result<(), SchemaError> {
        validate_path(&self.bus_socket_path)?;
        validate_dbus_unique_name(&self.owner)?;
        Ok(())
    }
}

fn validate_dbus_unique_name(name: &str) -> Result<(), SchemaError> {
    if !name.starts_with(':') || name.len() < 2 || name.len() > 255 || name.contains('\0') {
        return Err(SchemaError::new("must be a D-Bus unique name"));
    }
    let rest = &name[1..];
    if rest.starts_with('.')
        || rest.ends_with('.')
        || rest.contains("..")
        || !rest
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return Err(SchemaError::new("must be a D-Bus unique name"));
    }
    Ok(())
}

fn validate_dbus_object_path(path: &str) -> Result<(), SchemaError> {
    if !path.starts_with('/') || path.len() > 1024 || path.contains('\0') {
        return Err(SchemaError::new(
            "must be a D-Bus object path of at most 1024 bytes",
        ));
    }
    if path == "/" {
        return Ok(());
    }
    if path.ends_with('/') {
        return Err(SchemaError::new("must be a D-Bus object path"));
    }
    for segment in path[1..].split('/') {
        if segment.is_empty()
            || !segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return Err(SchemaError::new("must be a D-Bus object path"));
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum Availability<T> {
    Bound { value: T },
    Unavailable { reason: Reason },
}

impl<T> Availability<T> {
    pub fn bound(&self) -> Option<&T> {
        match self {
            Self::Bound { value } => Some(value),
            Self::Unavailable { .. } => None,
        }
    }

    pub fn is_bound(&self) -> bool {
        matches!(self, Self::Bound { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeatBinding {
    pub context: Context,
    pub host: Availability<HostEndpoint>,
    pub screenshot: Availability<PortalEndpoint>,
    pub screencast: Availability<PortalEndpoint>,
    pub recorder: Availability<Endpoint>,
}

impl SeatBinding {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.context.validate()?;
        match &self.host {
            Availability::Bound { value } => value.validate()?,
            Availability::Unavailable { .. } => {}
        }
        if let Availability::Bound { value } = &self.screenshot {
            value.validate()?;
        }
        if let Availability::Bound { value } = &self.screencast {
            value.validate()?;
        }
        if let Availability::Bound { value } = &self.recorder {
            value.validate()?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Startup {
    pub login: Ref,
    pub shell_generation: Id,
    pub session_generation: Id,
    pub seats: Vec<SeatBinding>,
}

impl Startup {
    pub fn validate(&self) -> Result<(), SchemaError> {
        if self.login.kind != RefKind::Login {
            return Err(SchemaError::new("startup login must be kind login"));
        }
        let mut seats = BTreeSet::new();
        for seat in &self.seats {
            seat.validate()?;
            if seat.context.login != self.login {
                return Err(SchemaError::new(
                    "seat context login must equal the startup login",
                ));
            }
            if !seats.insert(seat.context.seat.id.clone()) {
                return Err(SchemaError::new(
                    "each current seat attachment may appear at most once",
                ));
            }
        }
        Ok(())
    }

    pub fn seat(&self, context: &Context) -> Option<&SeatBinding> {
        self.seats.iter().find(|seat| &seat.context == context)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub fn validate(&self) -> Result<(), SchemaError> {
        const MAX: u32 = i32::MAX as u32;
        if self.width == 0 || self.height == 0 || self.width > MAX || self.height > MAX {
            return Err(SchemaError::new("Size values must be in 1..=2147483647"));
        }
        Ok(())
    }

    pub fn as_model(self) -> ModelSize {
        ModelSize::new(f64::from(self.width), f64::from(self.height))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub fn validate(&self) -> Result<(), SchemaError> {
        const MAX: u32 = i32::MAX as u32;
        if self.x > MAX || self.y > MAX || self.width > MAX || self.height > MAX {
            return Err(SchemaError::new("Rect values must be in 0..=2147483647"));
        }
        Ok(())
    }

    pub fn is_within(&self, size: &Size) -> bool {
        self.x
            .checked_add(self.width)
            .is_some_and(|right| right <= size.width)
            && self
                .y
                .checked_add(self.height)
                .is_some_and(|bottom| bottom <= size.height)
    }

    pub fn nonzero(&self) -> bool {
        self.width > 0 && self.height > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reservation {
    pub owner: ObjectId,
    pub edge: Edge,
    pub pixels: u32,
    pub request_id: Id,
    pub layout_revision: Counter,
}

impl Reservation {
    fn validate(&self, logical_size: &Size) -> Result<(), SchemaError> {
        if self.layout_revision.get() == 0 {
            return Err(SchemaError::new("Reservation layout_revision starts at 1"));
        }
        if self.pixels == 0 || self.pixels > i32::MAX as u32 {
            return Err(SchemaError::new(
                "Reservation pixels must be in 1..=2147483647",
            ));
        }
        let normal = match self.edge {
            Edge::Top | Edge::Bottom => logical_size.height,
            Edge::Left | Edge::Right => logical_size.width,
        };
        if self.pixels > normal {
            return Err(SchemaError::new(
                "Reservation pixels must not exceed the edge normal size",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostState {
    Mapped,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelHost {
    pub window: ObjectId,
    pub owner: ObjectId,
    pub host: Ref,
    pub rect: Rect,
    pub state: HostState,
}

impl PanelHost {
    fn validate(&self, logical_size: &Size) -> Result<(), SchemaError> {
        if self.host.kind != RefKind::PanelHost {
            return Err(SchemaError::new("panel host ref must be kind panel_host"));
        }
        self.rect.validate()?;
        if !self.rect.is_within(logical_size) {
            return Err(SchemaError::new(
                "panel host rect must lie inside the output frame",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Output {
    pub output: Ref,
    pub logical_size: Size,
    pub scale_num: u32,
    pub scale_den: u32,
    pub primary: bool,
    pub panel_allowed: bool,
    pub work_area: Rect,
    pub reservations: Vec<Reservation>,
    pub hosts: Vec<PanelHost>,
}

impl Output {
    pub fn validate(&self) -> Result<(), SchemaError> {
        if self.output.kind != RefKind::Output {
            return Err(SchemaError::new("output ref must be kind output"));
        }
        self.logical_size.validate()?;
        if self.scale_num == 0 || self.scale_den == 0 {
            return Err(SchemaError::new("scale must be a positive rational"));
        }
        if gcd(self.scale_num, self.scale_den) != 1 {
            return Err(SchemaError::new(
                "scale numerator and denominator must be reduced",
            ));
        }
        self.work_area.validate()?;
        if !self.work_area.is_within(&self.logical_size) {
            return Err(SchemaError::new(
                "work_area must lie inside the output frame",
            ));
        }
        if !self.panel_allowed && (!self.reservations.is_empty() || !self.hosts.is_empty()) {
            return Err(SchemaError::new(
                "panel_allowed=false requires empty reservations and hosts",
            ));
        }
        let mut owners = BTreeSet::new();
        for reservation in &self.reservations {
            reservation.validate(&self.logical_size)?;
            if !owners.insert(reservation.owner.clone()) {
                return Err(SchemaError::new(
                    "reservation owner must be unique per output",
                ));
            }
        }
        let mut windows = BTreeSet::new();
        for host in &self.hosts {
            host.validate(&self.logical_size)?;
            if !windows.insert(host.window.clone()) {
                return Err(SchemaError::new(
                    "panel host window must be unique per output",
                ));
            }
        }
        Ok(())
    }
}

fn gcd(mut left: u32, mut right: u32) -> u32 {
    while right != 0 {
        let remainder = left % right;
        left = right;
        right = remainder;
    }
    left
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum OutputViewRecord {
    Verified {
        context: Context,
        host_generation: Id,
        layout_revision: Counter,
        outputs: Vec<Output>,
    },
    Unverified {
        context: Context,
        host_generation: Id,
        reason: Reason,
    },
}

impl OutputViewRecord {
    pub fn context(&self) -> &Context {
        match self {
            Self::Verified { context, .. } | Self::Unverified { context, .. } => context,
        }
    }

    pub fn host_generation(&self) -> &Id {
        match self {
            Self::Verified {
                host_generation, ..
            }
            | Self::Unverified {
                host_generation, ..
            } => host_generation,
        }
    }

    pub fn validate(&self) -> Result<(), SchemaError> {
        match self {
            Self::Verified {
                context,
                layout_revision,
                outputs,
                ..
            } => {
                context.validate()?;
                if layout_revision.get() == 0 {
                    return Err(SchemaError::new("layout_revision starts at 1"));
                }
                let mut ids = BTreeSet::new();
                let mut primary_seen = false;
                for output in outputs {
                    output.validate()?;
                    if !ids.insert(output.output.id.clone()) {
                        return Err(SchemaError::new(
                            "the same stable output ID may appear at most once",
                        ));
                    }
                    if output.primary {
                        if primary_seen {
                            return Err(SchemaError::new("at most one output may be primary"));
                        }
                        primary_seen = true;
                    }
                }
                Ok(())
            }
            Self::Unverified { context, .. } => context.validate(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub context: Context,
    pub host_generation: Id,
    pub output: Ref,
}

impl Target {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.context.validate()?;
        if self.output.kind != RefKind::Output {
            return Err(SchemaError::new("target output must be kind output"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatusKind {
    Pending,
    Confirmed,
    Rejected,
    Expired,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelReceipt {
    pub target: Target,
    pub owner: ObjectId,
    pub expected_layout_revision: Counter,
    pub request_id: Id,
    pub status: ReceiptStatusKind,
    pub decided_layout_revision: Option<Counter>,
    pub edge: Option<Edge>,
    pub pixels: Option<u32>,
    pub reason: Option<Reason>,
}

impl PanelReceipt {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.target.validate()?;
        if self.expected_layout_revision.get() == 0 {
            return Err(SchemaError::new(
                "receipt expected_layout_revision starts at 1",
            ));
        }
        if self.pixels.is_some_and(|pixels| pixels > i32::MAX as u32) {
            return Err(SchemaError::new(
                "receipt pixels must not exceed 2147483647",
            ));
        }
        match self.status {
            ReceiptStatusKind::Pending => {
                if self.decided_layout_revision.is_some()
                    || self.edge.is_some()
                    || self.pixels.is_some()
                    || self.reason.is_some()
                {
                    return Err(SchemaError::new(
                        "pending receipts must not carry terminal fields",
                    ));
                }
            }
            ReceiptStatusKind::Confirmed => {
                let decided = self
                    .decided_layout_revision
                    .ok_or_else(|| SchemaError::new("confirmed receipt needs decided revision"))?;
                if decided.get() == 0 {
                    return Err(SchemaError::new("decided revision starts at 1"));
                }
                if self.edge.is_none() || self.pixels.is_none() || self.reason.is_some() {
                    return Err(SchemaError::new(
                        "confirmed receipt must carry edge and pixels only",
                    ));
                }
            }
            ReceiptStatusKind::Rejected => {
                let decided = self
                    .decided_layout_revision
                    .ok_or_else(|| SchemaError::new("rejected receipt needs decided revision"))?;
                if decided.get() == 0
                    || self.reason.is_none()
                    || self.edge.is_some()
                    || self.pixels.is_some()
                {
                    return Err(SchemaError::new(
                        "rejected receipt must carry reason and decided revision only",
                    ));
                }
            }
            ReceiptStatusKind::Expired => {
                let decided = self
                    .decided_layout_revision
                    .ok_or_else(|| SchemaError::new("expired receipt needs decided revision"))?;
                if decided.get() == 0
                    || self.reason != Some(Reason::RequestExpired)
                    || self.edge.is_some()
                    || self.pixels.is_some()
                {
                    return Err(SchemaError::new(
                        "expired receipt must carry request_expired and decided revision",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Serialize for PanelReceipt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let field_count = 5
            + usize::from(self.decided_layout_revision.is_some())
            + usize::from(self.edge.is_some())
            + usize::from(self.pixels.is_some())
            + usize::from(self.reason.is_some());
        let mut state = serializer.serialize_struct("PanelReceipt", field_count)?;
        state.serialize_field("target", &self.target)?;
        state.serialize_field("owner", &self.owner)?;
        state.serialize_field("expected_layout_revision", &self.expected_layout_revision)?;
        state.serialize_field("request_id", &self.request_id)?;
        state.serialize_field("status", &self.status)?;
        if let Some(value) = &self.decided_layout_revision {
            state.serialize_field("decided_layout_revision", value)?;
        }
        if let Some(value) = &self.edge {
            state.serialize_field("edge", value)?;
        }
        if let Some(value) = &self.pixels {
            state.serialize_field("pixels", value)?;
        }
        if let Some(value) = &self.reason {
            state.serialize_field("reason", value)?;
        }
        state.end()
    }
}

impl<'de> Deserialize<'de> for PanelReceipt {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawReceipt {
            target: Target,
            owner: ObjectId,
            expected_layout_revision: Counter,
            request_id: Id,
            status: ReceiptStatusKind,
            #[serde(default)]
            decided_layout_revision: Option<Counter>,
            #[serde(default)]
            edge: Option<Edge>,
            #[serde(default)]
            pixels: Option<u32>,
            #[serde(default)]
            reason: Option<Reason>,
        }
        let raw = RawReceipt::deserialize(deserializer)?;
        let receipt = PanelReceipt {
            target: raw.target,
            owner: raw.owner,
            expected_layout_revision: raw.expected_layout_revision,
            request_id: raw.request_id,
            status: raw.status,
            decided_layout_revision: raw.decided_layout_revision,
            edge: raw.edge,
            pixels: raw.pixels,
            reason: raw.reason,
        };
        receipt.validate().map_err(serde::de::Error::custom)?;
        Ok(receipt)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReserveReply {
    pub request_id: Id,
    pub expires_at_ns: Counter,
}

impl ReserveReply {
    pub fn validate(&self) -> Result<(), SchemaError> {
        if self.expires_at_ns.get() == 0 {
            return Err(SchemaError::new("reservation reply must carry an expiry"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostBinding {
    pub host: Ref,
    pub binding_id: Id,
    pub expires_at_ns: Counter,
}

impl HostBinding {
    pub fn validate(&self) -> Result<(), SchemaError> {
        if self.host.kind != RefKind::PanelHost {
            return Err(SchemaError::new("host binding must be kind panel_host"));
        }
        if self.expires_at_ns.get() == 0 {
            return Err(SchemaError::new("host binding must carry an expiry"));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureRef {
    pub context: Context,
    pub portal_generation: Id,
    pub frontend: String,
    pub sender: String,
    pub start_request: String,
    pub session: String,
}

impl CaptureRef {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.context.validate()?;
        validate_dbus_unique_name(&self.frontend)?;
        validate_dbus_unique_name(&self.sender)?;
        validate_dbus_object_path(&self.start_request)?;
        validate_dbus_object_path(&self.session)?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeRecorderArgs {
    pub context: Context,
    pub endpoint_generation: Id,
    pub portal_generation: Id,
}

impl ProbeRecorderArgs {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.context.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeRecorderReply {
    pub context: Context,
    pub endpoint_generation: Id,
    pub portal_generation: Id,
    pub mode: String,
}

impl ProbeRecorderReply {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.context.validate()?;
        if self.mode != "portal_screencast_video" {
            return Err(SchemaError::new(
                "recorder probe mode must be portal_screencast_video",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobKey {
    pub capture: CaptureRef,
    pub recorder_generation: Id,
    pub job_id: Id,
}

impl JobKey {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.capture.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartRecordingArgs {
    pub job: JobKey,
    pub stream_ids: Vec<u32>,
    pub handle_kind: String,
}

impl StartRecordingArgs {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.job.validate()?;
        if self.stream_ids.is_empty() {
            return Err(SchemaError::new("recording needs at least one stream"));
        }
        let mut unique = BTreeSet::new();
        for stream_id in &self.stream_ids {
            if *stream_id == 0 || !unique.insert(*stream_id) {
                return Err(SchemaError::new(
                    "recording stream IDs must be distinct non-zero values",
                ));
            }
        }
        if self.handle_kind != "portal_video_connection" {
            return Err(SchemaError::new(
                "recording handle_kind must be portal_video_connection",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecordingStateKind {
    Starting,
    Recording,
    Stopping,
    Closed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordingStatus {
    pub job: JobKey,
    pub revision: Counter,
    pub state: RecordingStateKind,
    pub writer_closed: bool,
    pub portal_closed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<Reason>,
}

impl RecordingStatus {
    pub fn validate(&self) -> Result<(), SchemaError> {
        self.job.validate()?;
        if self.revision.get() == 0 {
            return Err(SchemaError::new("recording revision starts at 1"));
        }
        match self.state {
            RecordingStateKind::Starting | RecordingStateKind::Recording => {
                if self.writer_closed || self.portal_closed {
                    return Err(SchemaError::new(
                        "starting and recording jobs must keep both doors open",
                    ));
                }
                if self.reason.is_some() {
                    return Err(SchemaError::new(
                        "only stopping and failed jobs may carry a reason",
                    ));
                }
            }
            RecordingStateKind::Stopping => {
                if self.writer_closed && self.portal_closed {
                    return Err(SchemaError::new(
                        "both closed doors settle the job as closed or failed",
                    ));
                }
            }
            RecordingStateKind::Closed => {
                if !self.writer_closed || !self.portal_closed || self.reason.is_some() {
                    return Err(SchemaError::new(
                        "closed recording needs both doors closed and no reason",
                    ));
                }
            }
            RecordingStateKind::Failed => {
                if !self.writer_closed || !self.portal_closed || self.reason.is_none() {
                    return Err(SchemaError::new(
                        "failed recording needs both doors closed and a reason",
                    ));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionScope {
    pub context: Context,
    pub host_generation: Id,
    pub connection: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedOutputFacts {
    pub scope: ConnectionScope,
    pub layout_revision: Counter,
    pub output: Output,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfirmedWorkspace {
    pub work_area: Rect,
    pub edge: Edge,
    pub pixels: u32,
    pub decided_layout_revision: Counter,
    pub request_id: Id,
}

impl VerifiedOutputFacts {
    pub fn output_id(&self) -> &str {
        self.output.output.id.as_str()
    }

    pub fn logical_size(&self) -> Size {
        self.output.logical_size
    }

    pub fn work_area(&self) -> Rect {
        self.output.work_area
    }

    pub fn panel_allowed(&self) -> bool {
        self.output.panel_allowed
    }

    pub fn primary(&self) -> bool {
        self.output.primary
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginAction {
    PrepareHost {
        seq: u64,
        scope: ConnectionScope,
        output_id: String,
        target: Target,
        window: ObjectId,
        owner: ObjectId,
        rect: Rect,
        expected_layout_revision: Counter,
    },
    AttachHost {
        scope: ConnectionScope,
        output_id: String,
        window: ObjectId,
        host: Ref,
        binding_id: Id,
        panel_wayland: Endpoint,
    },
    ReservePanel {
        seq: u64,
        scope: ConnectionScope,
        output_id: String,
        target: Target,
        owner: ObjectId,
        expected_layout_revision: Counter,
    },
    SetReservation {
        scope: ConnectionScope,
        output_id: String,
        target: Target,
        owner: ObjectId,
        expected_layout_revision: Counter,
        request_id: Id,
        edge: Edge,
        pixels: u32,
    },
}

#[derive(Clone, Debug)]
struct ScopeEntry {
    connection: u64,
    view: Option<OutputViewRecord>,
}

#[derive(Clone, Debug)]
struct PendingHostPrepare {
    scope: ConnectionScope,
    output_id: String,
    output_ref: Ref,
    window: ObjectId,
    panel_wayland: Endpoint,
}

#[derive(Clone, Debug)]
struct HostBindingState {
    output_ref: Ref,
    host: Ref,
}

#[derive(Clone, Debug)]
struct PendingReserveRequest {
    scope: ConnectionScope,
    output_id: String,
    output_ref: Ref,
    owner: ObjectId,
    edge: Edge,
    pixels: u32,
    expected_layout_revision: Counter,
}

#[derive(Clone, Debug)]
enum AttemptPhase {
    AwaitingRequestId,
    AwaitingReceipt {
        request_id: Id,
    },
    ConfirmedAwaitingView {
        request_id: Id,
        decided_layout_revision: Counter,
        edge: Edge,
        pixels: u32,
    },
    Adopted {
        request_id: Id,
        decided_layout_revision: Counter,
        edge: Edge,
        pixels: u32,
    },
    Closed {
        last_layout_revision: Counter,
        reason: Option<Reason>,
    },
}

#[derive(Clone, Debug)]
struct ReservationAttempt {
    phase: AttemptPhase,
    owner: ObjectId,
    edge: Edge,
    pixels: u32,
    expected_layout_revision: Counter,
    output_ref: Ref,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelHostTarget {
    pub window: ObjectId,
    pub owner: ObjectId,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct LoginInputState {
    startup: Option<Startup>,
    views: BTreeMap<(Context, Id), ScopeEntry>,
    next_connection: u64,
    next_seq: u64,
    pending_hosts: BTreeMap<u64, PendingHostPrepare>,
    host_bindings: BTreeMap<(ConnectionScope, String, ObjectId), HostBindingState>,
    closed_host_windows: BTreeSet<(ConnectionScope, String, ObjectId)>,
    pending_reserves: BTreeMap<u64, PendingReserveRequest>,
    attempts: BTreeMap<(ConnectionScope, String, String), ReservationAttempt>,
    receipts: BTreeMap<(ConnectionScope, Id), PanelReceipt>,
    retired_request_ids: BTreeSet<(ConnectionScope, Id)>,
    tracked_outputs: BTreeMap<(ConnectionScope, String), Ref>,
}

impl LoginInputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn startup(&self) -> Option<&Startup> {
        self.startup.as_ref()
    }

    pub fn seat_bindings(&self) -> Vec<&SeatBinding> {
        self.startup
            .as_ref()
            .map(|startup| startup.seats.iter().collect())
            .unwrap_or_default()
    }

    pub fn has_verified_scope(&self) -> bool {
        self.views.values().any(|entry| {
            entry.connection > 0 && matches!(entry.view, Some(OutputViewRecord::Verified { .. }))
        })
    }

    pub fn has_verified_empty(&self) -> bool {
        self.views.values().any(|entry| {
            matches!(
                &entry.view,
                Some(OutputViewRecord::Verified { outputs, .. }) if outputs.is_empty()
            )
        })
    }

    pub fn verified_outputs(&self) -> Vec<VerifiedOutputFacts> {
        let mut outputs = Vec::new();
        for ((context, host_generation), entry) in &self.views {
            if let Some(OutputViewRecord::Verified {
                layout_revision,
                outputs: view_outputs,
                ..
            }) = &entry.view
            {
                let scope = ConnectionScope {
                    context: context.clone(),
                    host_generation: host_generation.clone(),
                    connection: entry.connection,
                };
                for output in view_outputs {
                    outputs.push(VerifiedOutputFacts {
                        scope: scope.clone(),
                        layout_revision: *layout_revision,
                        output: output.clone(),
                    });
                }
            }
        }
        outputs
    }

    pub fn verified_output(&self, output_id: &str) -> Option<VerifiedOutputFacts> {
        self.verified_outputs()
            .into_iter()
            .find(|facts| facts.output_id() == output_id)
    }

    pub fn capture_endpoints(
        &self,
        context: &Context,
    ) -> Option<(
        Availability<PortalEndpoint>,
        Availability<PortalEndpoint>,
        Availability<Endpoint>,
    )> {
        let seat = self.startup.as_ref()?.seat(context)?;
        Some((
            seat.screenshot.clone(),
            seat.screencast.clone(),
            seat.recorder.clone(),
        ))
    }

    /// Screenshot and recording readiness derived from the seat's capture
    /// registration (C-221): recording needs both ScreenCast and recorder.
    pub fn capture_availability_for(&self, context: &Context) -> (bool, bool) {
        let Some(seat) = self
            .startup
            .as_ref()
            .and_then(|startup| startup.seat(context))
        else {
            return (false, false);
        };
        let screenshot = seat.screenshot.is_bound();
        let recording = seat.screencast.is_bound() && seat.recorder.is_bound();
        (screenshot, recording)
    }

    fn panel_wayland_for_context(&self, context: &Context) -> Option<Endpoint> {
        let seat = self.startup.as_ref()?.seat(context)?;
        let Availability::Bound { value: host } = &seat.host else {
            return None;
        };
        host.panel_wayland.bound().cloned()
    }

    pub fn panel_wayland_for_output(&self, output_id: &str) -> Option<Endpoint> {
        let facts = self.verified_output(output_id)?;
        self.panel_wayland_for_context(&facts.scope.context)
    }

    pub fn host_targets_for_output(
        &self,
        output_id: &str,
        assembly: &DefaultAssembly,
    ) -> Vec<PanelHostTarget> {
        self.verified_output(output_id)
            .map(|facts| panel_host_targets(assembly, &facts.output))
            .unwrap_or_default()
    }

    pub fn host_binding_for(
        &self,
        scope: &ConnectionScope,
        output_id: &str,
        window: &ObjectId,
    ) -> Option<&Ref> {
        self.host_bindings
            .get(&(scope.clone(), output_id.to_string(), window.clone()))
            .map(|binding| &binding.host)
    }

    pub fn work_area(&self, output_id: &str) -> Option<Rect> {
        self.verified_output(output_id)
            .map(|facts| facts.work_area())
    }

    pub fn output_ref(&self, output_id: &str) -> Option<Ref> {
        self.verified_output(output_id)
            .map(|facts| facts.output.output)
    }

    pub fn scope_for_output(&self, output_id: &str) -> Option<ConnectionScope> {
        self.verified_output(output_id).map(|facts| facts.scope)
    }

    fn next_connection_id(&mut self) -> u64 {
        self.next_connection = self.next_connection.saturating_add(1);
        self.next_connection
    }

    fn next_sequence(&mut self) -> u64 {
        self.next_seq = self.next_seq.saturating_add(1);
        self.next_seq
    }

    pub fn apply_startup(&mut self, startup: Option<Startup>) -> bool {
        let validated = match startup {
            Some(value) => match value.validate() {
                Ok(()) => Some(value),
                Err(_) => return false,
            },
            None => None,
        };
        if let (Some(existing), Some(incoming)) = (&self.startup, &validated) {
            if existing.login.id != incoming.login.id {
                return false;
            }
        }
        if self.startup == validated {
            return false;
        }
        let generation_changed = match (&self.startup, &validated) {
            (Some(old), Some(new)) => {
                old.login != new.login
                    || old.shell_generation != new.shell_generation
                    || old.session_generation != new.session_generation
            }
            (Some(_), None) | (None, Some(_)) => true,
            (None, None) => false,
        };
        if generation_changed {
            self.clear_all();
        }
        let valid_scopes: BTreeSet<(Context, Id)> = validated
            .as_ref()
            .map(|startup| {
                startup
                    .seats
                    .iter()
                    .filter_map(|seat| match &seat.host {
                        Availability::Bound { value } => {
                            Some((seat.context.clone(), value.host_generation.clone()))
                        }
                        Availability::Unavailable { .. } => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let stale: Vec<(Context, Id)> = self
            .views
            .keys()
            .filter(|key| !valid_scopes.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            self.remove_scope(&key);
        }
        self.startup = validated;
        true
    }

    pub fn apply_output_view(&mut self, view: OutputViewRecord) -> bool {
        if view.validate().is_err() {
            return false;
        }
        let Some(startup) = &self.startup else {
            return false;
        };
        let context = view.context().clone();
        let host_generation = view.host_generation().clone();
        let host_matches = startup.seats.iter().any(|seat| {
            seat.context == context
                && matches!(
                    &seat.host,
                    Availability::Bound { value } if value.host_generation == host_generation
                )
        });
        if !host_matches {
            return false;
        }
        let key = (context, host_generation);
        if let Some(entry) = self.views.get(&key) {
            match (&entry.view, &view) {
                (
                    Some(OutputViewRecord::Verified {
                        layout_revision: previous,
                        ..
                    }),
                    OutputViewRecord::Verified {
                        layout_revision: current,
                        ..
                    },
                ) => {
                    if current < previous {
                        return false;
                    }
                    if current == previous {
                        if entry.view.as_ref() == Some(&view) {
                            return false;
                        }
                        // Same revision with different content: drop facts and
                        // wait for a fresh full read.
                        let scope = ConnectionScope {
                            context: key.0.clone(),
                            host_generation: key.1.clone(),
                            connection: entry.connection,
                        };
                        self.clear_scope_interactions(&scope);
                        let connection = self.next_connection_id();
                        if let Some(entry) = self.views.get_mut(&key) {
                            entry.connection = connection;
                            entry.view = Some(OutputViewRecord::Unverified {
                                context: key.0.clone(),
                                host_generation: key.1.clone(),
                                reason: Reason::ResyncRequired,
                            });
                        }
                        return true;
                    }
                }
                (Some(OutputViewRecord::Unverified { .. }), OutputViewRecord::Verified { .. })
                | (Some(OutputViewRecord::Verified { .. }), OutputViewRecord::Unverified { .. }) => {
                    let scope = ConnectionScope {
                        context: key.0.clone(),
                        host_generation: key.1.clone(),
                        connection: entry.connection,
                    };
                    self.clear_scope_interactions(&scope);
                    let connection = self.next_connection_id();
                    if let Some(entry) = self.views.get_mut(&key) {
                        entry.connection = connection;
                    }
                }
                _ => {}
            }
        }
        let previous_connection = self
            .views
            .get(&key)
            .map(|entry| entry.connection)
            .unwrap_or(0);
        let connection = if previous_connection == 0 {
            self.next_connection_id()
        } else {
            previous_connection
        };
        if let Some(entry) = self.views.get_mut(&key) {
            entry.connection = connection;
            entry.view = Some(view);
        } else {
            self.views.insert(
                key.clone(),
                ScopeEntry {
                    connection,
                    view: Some(view),
                },
            );
        }
        let scope = ConnectionScope {
            context: key.0.clone(),
            host_generation: key.1.clone(),
            connection,
        };
        self.prune_scope(&scope);
        self.reconcile_scope(&scope);
        true
    }

    pub fn apply_resync(&mut self, context: &Context, host_generation: &Id) -> bool {
        let key = (context.clone(), host_generation.clone());
        let Some(entry) = self.views.get(&key) else {
            return false;
        };
        let scope = ConnectionScope {
            context: key.0.clone(),
            host_generation: key.1.clone(),
            connection: entry.connection,
        };
        self.clear_scope_interactions(&scope);
        let connection = self.next_connection_id();
        if let Some(entry) = self.views.get_mut(&key) {
            entry.connection = connection;
            entry.view = None;
        }
        true
    }

    pub fn apply_host_bound(
        &mut self,
        scope: ConnectionScope,
        seq: u64,
        host: Ref,
        binding_id: Id,
        expires_at_ns: Counter,
    ) -> Option<LoginAction> {
        let pending = self.pending_hosts.remove(&seq)?;
        if pending.scope != scope || host.kind != RefKind::PanelHost || expires_at_ns.get() == 0 {
            return None;
        }
        let current = self.current_output(&scope, &pending.output_id).cloned()?;
        if current.output != pending.output_ref || !current.panel_allowed {
            return None;
        }
        self.host_bindings.insert(
            (
                scope.clone(),
                pending.output_id.clone(),
                pending.window.clone(),
            ),
            HostBindingState {
                output_ref: pending.output_ref,
                host: host.clone(),
            },
        );
        self.closed_host_windows.remove(&(
            scope.clone(),
            pending.output_id.clone(),
            pending.window.clone(),
        ));
        Some(LoginAction::AttachHost {
            scope,
            output_id: pending.output_id,
            window: pending.window,
            host,
            binding_id,
            panel_wayland: pending.panel_wayland,
        })
    }

    pub fn apply_host_error(&mut self, scope: ConnectionScope, seq: u64, reason: Reason) -> bool {
        let Some(pending) = self.pending_hosts.remove(&seq) else {
            return false;
        };
        if pending.scope != scope {
            return false;
        }
        self.host_bindings.remove(&(
            scope.clone(),
            pending.output_id.clone(),
            pending.window.clone(),
        ));
        if !matches!(
            reason,
            Reason::StaleRevision | Reason::StaleGeneration | Reason::NotReady | Reason::Revoked
        ) {
            self.closed_host_windows
                .insert((scope, pending.output_id, pending.window));
        }
        true
    }

    pub fn apply_attach_failure(
        &mut self,
        scope: &ConnectionScope,
        output_id: &str,
        window: &ObjectId,
        reason: Reason,
    ) -> bool {
        let key = (scope.clone(), output_id.to_string(), window.clone());
        if self.host_bindings.remove(&key).is_none() {
            return false;
        }
        if !matches!(
            reason,
            Reason::StaleRevision | Reason::StaleGeneration | Reason::Revoked
        ) {
            self.closed_host_windows.insert(key);
        }
        true
    }

    pub fn apply_reserve_reply(
        &mut self,
        scope: ConnectionScope,
        seq: u64,
        request_id: Id,
        expires_at_ns: Counter,
    ) -> Option<LoginAction> {
        let pending = self.pending_reserves.remove(&seq)?;
        if pending.scope != scope {
            self.pending_reserves.insert(seq, pending);
            return None;
        }
        if expires_at_ns.get() == 0 {
            self.close_pending_reserve(&pending, Some(Reason::RequestExpired));
            return None;
        }
        let Some(current) = self.current_output(&scope, &pending.output_id).cloned() else {
            self.close_pending_reserve(&pending, Some(Reason::Conflict));
            return None;
        };
        if current.output != pending.output_ref {
            self.close_pending_reserve(&pending, Some(Reason::StaleGeneration));
            return None;
        }
        if !current.panel_allowed {
            self.close_pending_reserve(&pending, Some(Reason::NotAuthorized));
            return None;
        }
        if self.current_layout_revision(&scope) != Some(pending.expected_layout_revision) {
            self.close_pending_reserve(&pending, Some(Reason::StaleRevision));
            return None;
        }
        let key = (
            scope.clone(),
            pending.output_id.clone(),
            pending.owner.as_str().to_string(),
        );
        if self
            .retired_request_ids
            .contains(&(scope.clone(), request_id.clone()))
        {
            self.close_pending_reserve(&pending, Some(Reason::Conflict));
            return None;
        }
        let attempt = self.attempts.get_mut(&key)?;
        if !matches!(attempt.phase, AttemptPhase::AwaitingRequestId) {
            return None;
        }
        attempt.phase = AttemptPhase::AwaitingReceipt {
            request_id: request_id.clone(),
        };
        let target = Target {
            context: pending.scope.context.clone(),
            host_generation: pending.scope.host_generation.clone(),
            output: pending.output_ref,
        };
        Some(LoginAction::SetReservation {
            scope: pending.scope,
            output_id: pending.output_id,
            target,
            owner: pending.owner,
            expected_layout_revision: pending.expected_layout_revision,
            request_id,
            edge: pending.edge,
            pixels: pending.pixels,
        })
    }

    pub fn apply_reserve_error(
        &mut self,
        scope: ConnectionScope,
        seq: u64,
        reason: Reason,
    ) -> bool {
        let Some(pending) = self.pending_reserves.remove(&seq) else {
            return false;
        };
        if pending.scope != scope {
            self.pending_reserves.insert(seq, pending);
            return false;
        }
        self.close_pending_reserve(&pending, Some(reason));
        true
    }

    pub fn apply_receipt(&mut self, scope: ConnectionScope, receipt: PanelReceipt) -> bool {
        if receipt.validate().is_err() {
            return false;
        }
        if receipt.target.context != scope.context
            || receipt.target.host_generation != scope.host_generation
        {
            return false;
        }
        let output_id = receipt.target.output.id.as_str().to_string();
        let Some(current) = self.current_output(&scope, &output_id).cloned() else {
            return false;
        };
        if current.output != receipt.target.output || !current.panel_allowed {
            return false;
        }
        let duplicate_key = (scope.clone(), receipt.request_id.clone());
        if self.retired_request_ids.contains(&duplicate_key) {
            return false;
        }
        if let Some(previous) = self.receipts.get(&duplicate_key) {
            if previous == &receipt || previous.status != ReceiptStatusKind::Pending {
                return false;
            }
        }
        let attempt_key = (
            scope.clone(),
            output_id.clone(),
            receipt.owner.as_str().to_string(),
        );
        let Some(attempt) = self.attempts.get(&attempt_key).cloned() else {
            return false;
        };
        let expected_request = match &attempt.phase {
            AttemptPhase::AwaitingReceipt { request_id } => request_id.clone(),
            _ => return false,
        };
        if receipt.request_id != expected_request
            || receipt.expected_layout_revision != attempt.expected_layout_revision
            || receipt.owner != attempt.owner
        {
            return false;
        }
        match receipt.status {
            ReceiptStatusKind::Pending => {
                self.receipts.insert(duplicate_key, receipt);
                true
            }
            ReceiptStatusKind::Confirmed => {
                let decided = receipt.decided_layout_revision.unwrap_or(Counter(0));
                let edge = receipt.edge.unwrap_or(attempt.edge);
                let pixels = receipt.pixels.unwrap_or(attempt.pixels);
                if edge != attempt.edge || pixels != attempt.pixels {
                    return false;
                }
                if let Some(entry) = self.attempts.get_mut(&attempt_key) {
                    entry.phase = AttemptPhase::ConfirmedAwaitingView {
                        request_id: receipt.request_id.clone(),
                        decided_layout_revision: decided,
                        edge,
                        pixels,
                    };
                }
                self.receipts.insert(duplicate_key.clone(), receipt);
                self.retired_request_ids.insert(duplicate_key);
                self.reconcile_scope(&scope);
                true
            }
            ReceiptStatusKind::Rejected | ReceiptStatusKind::Expired => {
                let decided = receipt.decided_layout_revision.unwrap_or(Counter(0));
                let reason = receipt.reason;
                self.receipts.insert(duplicate_key.clone(), receipt);
                self.retired_request_ids.insert(duplicate_key);
                self.close_attempt(&scope, &output_id, &attempt.owner, decided, reason);
                true
            }
        }
    }

    pub fn apply_set_reservation_error(
        &mut self,
        scope: ConnectionScope,
        output_id: &str,
        owner: &ObjectId,
        request_id: &Id,
        expected_layout_revision: Counter,
        reason: Reason,
    ) -> bool {
        let key = (
            scope.clone(),
            output_id.to_string(),
            owner.as_str().to_string(),
        );
        let Some(attempt) = self.attempts.get(&key) else {
            return false;
        };
        if attempt.expected_layout_revision != expected_layout_revision
            || !matches!(
                &attempt.phase,
                AttemptPhase::AwaitingReceipt { request_id: active } if active == request_id
            )
        {
            return false;
        }
        self.retired_request_ids
            .insert((scope.clone(), request_id.clone()));
        self.close_attempt(
            &scope,
            output_id,
            owner,
            expected_layout_revision,
            Some(reason),
        );
        true
    }

    pub fn plan_actions(&mut self, assembly: &DefaultAssembly) -> Vec<LoginAction> {
        let mut actions = Vec::new();
        let snapshots: Vec<(ConnectionScope, OutputViewRecord)> = self
            .views
            .iter()
            .filter_map(|((context, host_generation), entry)| {
                entry.view.clone().map(|view| {
                    (
                        ConnectionScope {
                            context: context.clone(),
                            host_generation: host_generation.clone(),
                            connection: entry.connection,
                        },
                        view,
                    )
                })
            })
            .collect();
        for (scope, view) in snapshots {
            let OutputViewRecord::Verified {
                layout_revision,
                outputs,
                ..
            } = view
            else {
                continue;
            };
            let Some(panel_wayland) = self.panel_wayland_for_context(&scope.context) else {
                self.clear_scope_host_state(&scope);
                continue;
            };
            let mut alive_outputs = BTreeSet::new();
            for output in &outputs {
                let output_id = output.output.id.as_str().to_string();
                alive_outputs.insert(output_id.clone());
                if !output.panel_allowed {
                    self.clear_output(&scope, &output_id);
                    continue;
                }
                let targets = panel_host_targets(assembly, output);
                for target in &targets {
                    let mapped = output.hosts.iter().any(|host| {
                        host.window == target.window
                            && host.owner == target.owner
                            && host.state == HostState::Mapped
                    });
                    if mapped
                        || self.host_bindings.contains_key(&(
                            scope.clone(),
                            output_id.clone(),
                            target.window.clone(),
                        ))
                        || self.pending_host_for(&scope, &output_id, &target.window)
                        || self.closed_host_windows.contains(&(
                            scope.clone(),
                            output_id.clone(),
                            target.window.clone(),
                        ))
                    {
                        continue;
                    }
                    let seq = self.next_sequence();
                    let target_wire = Target {
                        context: scope.context.clone(),
                        host_generation: scope.host_generation.clone(),
                        output: output.output.clone(),
                    };
                    self.pending_hosts.insert(
                        seq,
                        PendingHostPrepare {
                            scope: scope.clone(),
                            output_id: output_id.clone(),
                            output_ref: output.output.clone(),
                            window: target.window.clone(),
                            panel_wayland: panel_wayland.clone(),
                        },
                    );
                    actions.push(LoginAction::PrepareHost {
                        seq,
                        scope: scope.clone(),
                        output_id: output_id.clone(),
                        target: target_wire,
                        window: target.window.clone(),
                        owner: target.owner.clone(),
                        rect: target.rect,
                        expected_layout_revision: layout_revision,
                    });
                }
                self.plan_reservation_action(
                    &scope,
                    &output_id,
                    output,
                    layout_revision,
                    assembly,
                    &mut actions,
                );
            }
            let stale_outputs: Vec<String> = self
                .tracked_outputs
                .keys()
                .filter(|(key_scope, key_output)| {
                    key_scope == &scope && !alive_outputs.contains(key_output)
                })
                .map(|(_, output_id)| output_id.clone())
                .collect();
            for output_id in stale_outputs {
                self.clear_output(&scope, &output_id);
            }
        }
        actions
    }

    fn plan_reservation_action(
        &mut self,
        scope: &ConnectionScope,
        output_id: &str,
        output: &Output,
        layout_revision: Counter,
        assembly: &DefaultAssembly,
        actions: &mut Vec<LoginAction>,
    ) {
        let owner = group_owner(assembly);
        let attempt_key = (
            scope.clone(),
            output_id.to_string(),
            owner.as_str().to_string(),
        );
        if let Some(attempt) = self.attempts.get(&attempt_key) {
            match &attempt.phase {
                AttemptPhase::Closed {
                    last_layout_revision,
                    ..
                } if layout_revision > *last_layout_revision => {
                    self.attempts.remove(&attempt_key);
                }
                _ => return,
            }
        }
        if output
            .reservations
            .iter()
            .any(|reservation| reservation.owner == owner)
        {
            return;
        }
        let mapped_host = output.hosts.iter().any(|host| {
            host.owner == owner
                && host.state == HostState::Mapped
                && self
                    .host_bindings
                    .get(&(scope.clone(), output_id.to_string(), host.window.clone()))
                    .is_some_and(|binding| {
                        binding.host == host.host && binding.output_ref == output.output
                    })
        });
        if !mapped_host {
            return;
        }
        let edge = Edge::Bottom;
        let pixels = assembly.taskbar().reserve_total.round().max(1.0) as u32;
        let seq = self.next_sequence();
        let target = Target {
            context: scope.context.clone(),
            host_generation: scope.host_generation.clone(),
            output: output.output.clone(),
        };
        self.attempts.insert(
            attempt_key,
            ReservationAttempt {
                phase: AttemptPhase::AwaitingRequestId,
                owner: owner.clone(),
                edge,
                pixels,
                expected_layout_revision: layout_revision,
                output_ref: output.output.clone(),
            },
        );
        self.tracked_outputs.insert(
            (scope.clone(), output_id.to_string()),
            output.output.clone(),
        );
        self.pending_reserves.insert(
            seq,
            PendingReserveRequest {
                scope: scope.clone(),
                output_id: output_id.to_string(),
                output_ref: output.output.clone(),
                owner: owner.clone(),
                edge,
                pixels,
                expected_layout_revision: layout_revision,
            },
        );
        actions.push(LoginAction::ReservePanel {
            seq,
            scope: scope.clone(),
            output_id: output_id.to_string(),
            target,
            owner,
            expected_layout_revision: layout_revision,
        });
    }

    fn reconcile_scope(&mut self, scope: &ConnectionScope) {
        let Some(view) = self.view_for(scope).cloned() else {
            return;
        };
        let OutputViewRecord::Verified {
            layout_revision,
            outputs,
            ..
        } = view
        else {
            return;
        };
        let keys: Vec<(ConnectionScope, String, String)> = self
            .attempts
            .keys()
            .filter(|(attempt_scope, _, _)| attempt_scope == scope)
            .cloned()
            .collect();
        for key in keys {
            let Some(attempt) = self.attempts.get(&key).cloned() else {
                continue;
            };
            let Some(output) = outputs
                .iter()
                .find(|output| output.output.id.as_str() == key.1)
            else {
                self.attempts.remove(&key);
                continue;
            };
            if output.output != attempt.output_ref {
                self.attempts.remove(&key);
                continue;
            }
            match &attempt.phase {
                AttemptPhase::ConfirmedAwaitingView {
                    request_id,
                    decided_layout_revision,
                    edge,
                    pixels,
                } => {
                    if layout_revision < *decided_layout_revision {
                        continue;
                    }
                    let matched = output.reservations.iter().any(|reservation| {
                        reservation.owner == attempt.owner
                            && reservation.edge == *edge
                            && reservation.pixels == *pixels
                            && reservation.request_id == *request_id
                            && reservation.layout_revision == *decided_layout_revision
                    });
                    if matched {
                        if let Some(entry) = self.attempts.get_mut(&key) {
                            entry.phase = AttemptPhase::Adopted {
                                request_id: request_id.clone(),
                                decided_layout_revision: *decided_layout_revision,
                                edge: *edge,
                                pixels: *pixels,
                            };
                        }
                    } else if let Some(entry) = self.attempts.get_mut(&key) {
                        entry.phase = AttemptPhase::Closed {
                            last_layout_revision: *decided_layout_revision,
                            reason: Some(Reason::Conflict),
                        };
                    }
                }
                AttemptPhase::Adopted {
                    request_id,
                    decided_layout_revision,
                    edge,
                    pixels,
                } => {
                    let still_present = output.reservations.iter().any(|reservation| {
                        reservation.owner == attempt.owner
                            && reservation.edge == *edge
                            && reservation.pixels == *pixels
                            && reservation.request_id == *request_id
                            && reservation.layout_revision == *decided_layout_revision
                    });
                    if !still_present {
                        if let Some(entry) = self.attempts.get_mut(&key) {
                            entry.phase = AttemptPhase::Closed {
                                last_layout_revision: *decided_layout_revision,
                                reason: Some(Reason::Conflict),
                            };
                        }
                    }
                }
                AttemptPhase::AwaitingRequestId
                | AttemptPhase::AwaitingReceipt { .. }
                | AttemptPhase::Closed { .. } => {}
            }
        }
    }

    fn prune_scope(&mut self, scope: &ConnectionScope) {
        let Some(view) = self.view_for(scope).cloned() else {
            self.clear_scope_interactions(scope);
            return;
        };
        match view {
            OutputViewRecord::Unverified { .. } => self.clear_scope_interactions(scope),
            OutputViewRecord::Verified { outputs, .. } => {
                let alive: BTreeSet<String> = outputs
                    .iter()
                    .map(|output| output.output.id.as_str().to_string())
                    .collect();
                let stale: Vec<String> = self
                    .tracked_outputs
                    .keys()
                    .filter(|(key_scope, key_output)| {
                        key_scope == scope && !alive.contains(key_output)
                    })
                    .map(|(_, output_id)| output_id.clone())
                    .collect();
                for output_id in stale {
                    self.clear_output(scope, &output_id);
                }
                for output in &outputs {
                    let output_id = output.output.id.as_str().to_string();
                    let tracked_key = (scope.clone(), output_id.clone());
                    let generation_changed = self
                        .tracked_outputs
                        .get(&tracked_key)
                        .is_some_and(|previous| previous != &output.output);
                    if generation_changed || !output.panel_allowed {
                        self.clear_output(scope, &output_id);
                    }
                    self.tracked_outputs
                        .insert(tracked_key, output.output.clone());
                    if !output.panel_allowed {
                        continue;
                    }
                    let binding_keys: Vec<ObjectId> = self
                        .host_bindings
                        .iter()
                        .filter(|((key_scope, key_output, _), _)| {
                            key_scope == scope && key_output == &output_id
                        })
                        .map(|((_, _, window), _)| window.clone())
                        .collect();
                    for window in binding_keys {
                        let key = (scope.clone(), output_id.clone(), window.clone());
                        let Some(binding) = self.host_bindings.get(&key).cloned() else {
                            continue;
                        };
                        if binding.output_ref != output.output {
                            self.host_bindings.remove(&key);
                            continue;
                        }
                        let present = output
                            .hosts
                            .iter()
                            .any(|host| host.window == window && host.host == binding.host);
                        if !present {
                            self.host_bindings.remove(&key);
                        }
                    }
                }
            }
        }
    }

    fn current_output(&self, scope: &ConnectionScope, output_id: &str) -> Option<&Output> {
        let view = self.view_for(scope)?;
        let OutputViewRecord::Verified { outputs, .. } = view else {
            return None;
        };
        outputs
            .iter()
            .find(|output| output.output.id.as_str() == output_id)
    }

    fn current_layout_revision(&self, scope: &ConnectionScope) -> Option<Counter> {
        match self.view_for(scope)? {
            OutputViewRecord::Verified {
                layout_revision, ..
            } => Some(*layout_revision),
            OutputViewRecord::Unverified { .. } => None,
        }
    }

    fn view_for(&self, scope: &ConnectionScope) -> Option<&OutputViewRecord> {
        self.views
            .get(&(scope.context.clone(), scope.host_generation.clone()))
            .filter(|entry| entry.connection == scope.connection)
            .and_then(|entry| entry.view.as_ref())
    }

    fn pending_host_for(
        &self,
        scope: &ConnectionScope,
        output_id: &str,
        window: &ObjectId,
    ) -> bool {
        self.pending_hosts.values().any(|pending| {
            &pending.scope == scope && pending.output_id == output_id && &pending.window == window
        })
    }

    fn close_pending_reserve(&mut self, pending: &PendingReserveRequest, reason: Option<Reason>) {
        self.close_attempt(
            &pending.scope,
            &pending.output_id,
            &pending.owner,
            pending.expected_layout_revision,
            reason,
        );
    }

    fn close_attempt(
        &mut self,
        scope: &ConnectionScope,
        output_id: &str,
        owner: &ObjectId,
        last_layout_revision: Counter,
        reason: Option<Reason>,
    ) {
        let key = (
            scope.clone(),
            output_id.to_string(),
            owner.as_str().to_string(),
        );
        if let Some(attempt) = self.attempts.get_mut(&key) {
            let (last_layout_revision, reason) = match &attempt.phase {
                AttemptPhase::Closed {
                    last_layout_revision: previous,
                    reason: previous_reason,
                } => (
                    Counter(previous.get().max(last_layout_revision.get())),
                    previous_reason.or(reason),
                ),
                _ => (last_layout_revision, reason),
            };
            attempt.phase = AttemptPhase::Closed {
                last_layout_revision,
                reason,
            };
        }
    }

    fn clear_output(&mut self, scope: &ConnectionScope, output_id: &str) {
        let windows: Vec<ObjectId> = self
            .host_bindings
            .iter()
            .filter(|((key_scope, key_output, _), _)| key_scope == scope && key_output == output_id)
            .map(|((_, _, window), _)| window.clone())
            .collect();
        for window in windows {
            self.host_bindings
                .remove(&(scope.clone(), output_id.to_string(), window));
        }
        self.pending_hosts
            .retain(|_, pending| !(&pending.scope == scope && pending.output_id == output_id));
        self.pending_reserves
            .retain(|_, pending| !(&pending.scope == scope && pending.output_id == output_id));
        let retired: Vec<Id> = self
            .attempts
            .iter()
            .filter(|((key_scope, key_output, _), _)| key_scope == scope && key_output == output_id)
            .filter_map(|(_, attempt)| match &attempt.phase {
                AttemptPhase::AwaitingReceipt { request_id }
                | AttemptPhase::ConfirmedAwaitingView { request_id, .. }
                | AttemptPhase::Adopted { request_id, .. } => Some(request_id.clone()),
                AttemptPhase::AwaitingRequestId | AttemptPhase::Closed { .. } => None,
            })
            .collect();
        for request_id in retired {
            self.retired_request_ids.insert((scope.clone(), request_id));
        }
        self.attempts.retain(|(key_scope, key_output, _), _| {
            !(key_scope == scope && key_output == output_id)
        });
        self.closed_host_windows
            .retain(|(key_scope, key_output, _)| !(key_scope == scope && key_output == output_id));
        self.tracked_outputs
            .remove(&(scope.clone(), output_id.to_string()));
    }

    fn clear_scope_host_state(&mut self, scope: &ConnectionScope) {
        self.pending_hosts
            .retain(|_, pending| &pending.scope != scope);
        self.host_bindings
            .retain(|(key_scope, _, _), _| key_scope != scope);
        self.closed_host_windows
            .retain(|(key_scope, _, _)| key_scope != scope);
    }

    fn clear_scope_interactions(&mut self, scope: &ConnectionScope) {
        self.pending_hosts
            .retain(|_, pending| &pending.scope != scope);
        self.pending_reserves
            .retain(|_, pending| &pending.scope != scope);
        self.attempts
            .retain(|(key_scope, _, _), _| key_scope != scope);
        self.host_bindings
            .retain(|(key_scope, _, _), _| key_scope != scope);
        self.closed_host_windows
            .retain(|(key_scope, _, _)| key_scope != scope);
        self.receipts.retain(|(key_scope, _), _| key_scope != scope);
        self.retired_request_ids
            .retain(|(key_scope, _)| key_scope != scope);
    }

    fn remove_scope(&mut self, key: &(Context, Id)) {
        if let Some(entry) = self.views.remove(key) {
            let scope = ConnectionScope {
                context: key.0.clone(),
                host_generation: key.1.clone(),
                connection: entry.connection,
            };
            self.clear_scope_interactions(&scope);
            let outputs: Vec<String> = self
                .tracked_outputs
                .keys()
                .filter(|(key_scope, _)| key_scope == &scope)
                .map(|(_, output_id)| output_id.clone())
                .collect();
            for output_id in outputs {
                self.tracked_outputs.remove(&(scope.clone(), output_id));
            }
        }
    }

    fn clear_all(&mut self) {
        let keys: Vec<(Context, Id)> = self.views.keys().cloned().collect();
        for key in keys {
            self.remove_scope(&key);
        }
        self.pending_hosts.clear();
        self.pending_reserves.clear();
        self.attempts.clear();
        self.host_bindings.clear();
        self.closed_host_windows.clear();
        self.receipts.clear();
        self.retired_request_ids.clear();
        self.tracked_outputs.clear();
    }

    pub fn confirmed_workspace(
        &self,
        output_id: &str,
        assembly: &DefaultAssembly,
    ) -> Option<ConfirmedWorkspace> {
        let facts = self.verified_output(output_id)?;
        let owner = group_owner(assembly);
        let attempt_key = (
            facts.scope.clone(),
            output_id.to_string(),
            owner.as_str().to_string(),
        );
        let attempt = self.attempts.get(&attempt_key)?;
        if attempt.output_ref != facts.output.output {
            return None;
        }
        let AttemptPhase::Adopted {
            request_id,
            decided_layout_revision,
            edge,
            pixels,
        } = &attempt.phase
        else {
            return None;
        };
        if *pixels == 0 {
            return None;
        }
        let reservation = facts.output.reservations.iter().find(|reservation| {
            reservation.owner == owner
                && reservation.edge == *edge
                && reservation.pixels == *pixels
                && reservation.request_id == *request_id
                && reservation.layout_revision == *decided_layout_revision
        })?;
        Some(ConfirmedWorkspace {
            work_area: facts.output.work_area,
            edge: reservation.edge,
            pixels: reservation.pixels,
            decided_layout_revision: *decided_layout_revision,
            request_id: request_id.clone(),
        })
    }

    pub fn placeholder_confirmed(&self, output_id: &str, assembly: &DefaultAssembly) -> bool {
        self.confirmed_workspace(output_id, assembly).is_some()
    }

    pub fn output_is_verified(&self, output_id: &str) -> bool {
        self.verified_output(output_id).is_some()
    }
}

pub fn group_owner(assembly: &DefaultAssembly) -> ObjectId {
    ObjectId::parse(assembly.taskbar().group_id.as_str())
        .expect("taskbar group id must be a valid object id")
}

pub fn panel_host_targets(assembly: &DefaultAssembly, output: &Output) -> Vec<PanelHostTarget> {
    let taskbar = assembly.taskbar();
    let size = output.logical_size.as_model();
    let specs: Vec<TaskbarWindowSpec> = taskbar
        .member_specs
        .iter()
        .map(|member| member.window.clone())
        .collect();
    if specs.is_empty() {
        return Vec::new();
    }
    let layout = geometry::layout_horizontal_group(
        size,
        &specs,
        TASKBAR_HORIZONTAL_GAP,
        taskbar.reserve.margin,
    );
    let mut targets = Vec::new();
    for placed in layout.windows {
        let x = placed.rect.x.round().max(0.0) as u32;
        let height = placed.rect.height.round().max(1.0) as u32;
        let width = placed.rect.width.round().max(1.0) as u32;
        let y = placed.rect.y.round().max(0.0) as u32;
        let rect = Rect {
            x: x.min(output.logical_size.width.saturating_sub(1)),
            y: y.min(output.logical_size.height.saturating_sub(1)),
            width: width.min(output.logical_size.width.saturating_sub(x)),
            height: height.min(output.logical_size.height.saturating_sub(y)),
        };
        if let Ok(window) = ObjectId::parse(&placed.id) {
            targets.push(PanelHostTarget {
                window,
                owner: ObjectId::parse(taskbar.group_id.as_str())
                    .expect("taskbar group id must be a valid object id"),
                rect,
            });
        }
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::config::UserProfile;
    use crate::architecture::registry::{official_registry, HostCatalog};

    fn id(byte: u8) -> Id {
        let mut value = String::new();
        for _ in 0..32 {
            value.push(char::from(b'a' + (byte % 6)));
        }
        Id::parse(&value).expect("id")
    }

    fn reference(kind: RefKind, id: Id, generation: Id) -> Ref {
        Ref {
            kind,
            id,
            generation,
        }
    }

    fn context() -> Context {
        Context {
            login: reference(RefKind::Login, id(1), id(2)),
            domain: reference(RefKind::Domain, id(3), id(4)),
            seat: reference(RefKind::Seat, id(5), id(6)),
            attachment_generation: id(7),
        }
    }

    fn host_endpoint(generation: Id) -> HostEndpoint {
        HostEndpoint {
            control: Endpoint {
                socket_path: "/run/user/1000/luwe-host-control.sock".into(),
                generation: id(8),
            },
            panel_wayland: Availability::Bound {
                value: Endpoint {
                    socket_path: "/run/user/1000/luwe-panel-wayland.sock".into(),
                    generation: id(9),
                },
            },
            host_generation: generation,
        }
    }

    fn startup_for(host_generation: Id) -> Startup {
        Startup {
            login: reference(RefKind::Login, id(1), id(2)),
            shell_generation: id(10),
            session_generation: id(11),
            seats: vec![SeatBinding {
                context: context(),
                host: Availability::Bound {
                    value: host_endpoint(host_generation),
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
        }
    }

    fn output_ref(generation: Id) -> Ref {
        reference(RefKind::Output, id(20), generation)
    }

    fn output(
        output_ref: Ref,
        size: (u32, u32),
        primary: bool,
        panel_allowed: bool,
        work_area: Rect,
    ) -> Output {
        Output {
            output: output_ref,
            logical_size: Size {
                width: size.0,
                height: size.1,
            },
            scale_num: 1,
            scale_den: 1,
            primary,
            panel_allowed,
            work_area,
            reservations: Vec::new(),
            hosts: Vec::new(),
        }
    }

    fn assembly() -> DefaultAssembly {
        DefaultAssembly::assemble(
            &UserProfile::default(),
            &official_registry(),
            &HostCatalog::bundled_official(),
            1,
        )
        .expect("default assembly")
    }

    fn verified_view(
        host_generation: Id,
        layout_revision: u64,
        outputs: Vec<Output>,
    ) -> OutputViewRecord {
        OutputViewRecord::Verified {
            context: context(),
            host_generation,
            layout_revision: Counter(layout_revision),
            outputs,
        }
    }

    fn host_ref(host_generation: Id) -> Ref {
        reference(RefKind::PanelHost, id(30), host_generation)
    }

    #[test]
    fn unverified_and_verified_empty_are_distinct_and_produce_no_actions() {
        let mut state = LoginInputState::new();
        assert!(!state.has_verified_scope());
        let host_generation = id(40);
        assert!(state.apply_startup(Some(startup_for(host_generation.clone()))));
        assert!(state.apply_output_view(OutputViewRecord::Unverified {
            context: context(),
            host_generation: host_generation.clone(),
            reason: Reason::AuthorityUnavailable,
        }));
        assert!(!state.has_verified_scope());
        assert!(!state.has_verified_empty());
        let assembly = assembly();
        assert!(state.plan_actions(&assembly).is_empty());

        assert!(state.apply_output_view(verified_view(host_generation.clone(), 1, Vec::new())));
        assert!(state.has_verified_scope());
        assert!(state.has_verified_empty());
        assert!(state.verified_outputs().is_empty());
        assert!(state.plan_actions(&assembly).is_empty());
    }

    #[test]
    fn prepare_attach_reserve_and_adopt_follow_matching_keys() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let output_generation = id(50);
        let assembly = assembly();
        state.apply_startup(Some(startup_for(host_generation.clone())));
        state.apply_output_view(verified_view(
            host_generation.clone(),
            20,
            vec![output(
                output_ref(output_generation.clone()),
                (1920, 1080),
                true,
                true,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            )],
        ));
        let actions = state.plan_actions(&assembly);
        let (first_seq, scope) = actions
            .iter()
            .find_map(|action| match action {
                LoginAction::PrepareHost { seq, scope, .. } => Some((*seq, scope.clone())),
                _ => None,
            })
            .expect("prepare action");

        let host = host_ref(host_generation.clone());
        let mut mapped_hosts = Vec::new();
        let mut pending: Vec<(u64, Rect)> = actions
            .iter()
            .filter_map(|action| match action {
                LoginAction::PrepareHost { seq, rect, .. } => Some((*seq, *rect)),
                _ => None,
            })
            .collect();
        pending.sort_by_key(|(seq, _)| *seq);
        assert!(
            pending.iter().all(|(_, rect)| rect.y == 1000),
            "floating taskbar margin must stay in member targets: {pending:?}"
        );
        let first_index = pending
            .iter()
            .position(|(seq, _)| *seq == first_seq)
            .expect("first prepare sequence");
        for (position, (seq, rect)) in pending.iter().copied().enumerate() {
            let window = state
                .pending_hosts
                .get(&seq)
                .expect("pending host")
                .window
                .clone();
            let attach = state
                .apply_host_bound(scope.clone(), seq, host.clone(), id(60), Counter(1))
                .expect("attach action");
            match attach {
                LoginAction::AttachHost { panel_wayland, .. } => assert_eq!(
                    panel_wayland,
                    Endpoint {
                        socket_path: "/run/user/1000/luwe-panel-wayland.sock".into(),
                        generation: id(9),
                    },
                    "attach carries the registered panel Wayland endpoint"
                ),
                _ => panic!("expected attach"),
            }
            if position == first_index {
                assert_eq!(mapped_hosts.len(), 0);
            }
            mapped_hosts.push(PanelHost {
                window,
                owner: group_owner(&assembly),
                host: host.clone(),
                rect,
                state: HostState::Mapped,
            });
        }
        // Attach replies are not mapped; reservation waits for the view.
        assert!(!state
            .plan_actions(&assembly)
            .iter()
            .any(|action| matches!(action, LoginAction::ReservePanel { .. })));
        state.apply_output_view(verified_view(
            host_generation.clone(),
            21,
            vec![Output {
                hosts: mapped_hosts.clone(),
                ..output(
                    output_ref(output_generation.clone()),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        let reserve = state
            .plan_actions(&assembly)
            .into_iter()
            .find(|action| matches!(action, LoginAction::ReservePanel { .. }))
            .expect("reserve action");
        let (seq, owner, expected_revision) = match reserve {
            LoginAction::ReservePanel {
                seq,
                owner,
                expected_layout_revision,
                ..
            } => (seq, owner, expected_layout_revision),
            _ => unreachable!(),
        };
        assert_eq!(expected_revision, Counter(21));
        let set = state
            .apply_reserve_reply(scope.clone(), seq, id(70), Counter(99))
            .expect("set reservation action");
        let (request_id, edge, pixels) = match set {
            LoginAction::SetReservation {
                request_id,
                edge,
                pixels,
                ..
            } => (request_id, edge, pixels),
            _ => unreachable!(),
        };
        assert_eq!(edge, Edge::Bottom);
        assert_eq!(pixels, 80);
        let receipt = PanelReceipt {
            target: Target {
                context: context(),
                host_generation: host_generation.clone(),
                output: output_ref(output_generation.clone()),
            },
            owner: owner.clone(),
            expected_layout_revision: Counter(21),
            request_id: request_id.clone(),
            status: ReceiptStatusKind::Confirmed,
            decided_layout_revision: Some(Counter(22)),
            edge: Some(edge),
            pixels: Some(pixels),
            reason: None,
        };
        let output_id = output_ref(output_generation.clone())
            .id
            .as_str()
            .to_string();
        // Every component of the C-219 matching key must match before a
        // receipt may settle this wish.
        let mut wrong_output = receipt.clone();
        wrong_output.target.output.id = id(21);
        assert!(!state.apply_receipt(scope.clone(), wrong_output));
        let mut wrong_generation = receipt.clone();
        wrong_generation.target.output.generation = id(51);
        assert!(!state.apply_receipt(scope.clone(), wrong_generation));
        let mut wrong_revision = receipt.clone();
        wrong_revision.expected_layout_revision = Counter(20);
        assert!(!state.apply_receipt(scope.clone(), wrong_revision));
        let mut wrong_host_generation = receipt.clone();
        wrong_host_generation.target.host_generation = id(41);
        assert!(!state.apply_receipt(scope.clone(), wrong_host_generation));
        let mut wrong_owner = receipt.clone();
        wrong_owner.owner = ObjectId::parse("group.other-taskbar").unwrap();
        assert!(!state.apply_receipt(scope.clone(), wrong_owner));
        let pending = PanelReceipt {
            status: ReceiptStatusKind::Pending,
            decided_layout_revision: None,
            edge: None,
            pixels: None,
            reason: None,
            ..receipt.clone()
        };
        assert!(state.apply_receipt(scope.clone(), pending));
        assert!(state.apply_receipt(scope.clone(), receipt.clone()));
        assert!(!state.apply_receipt(scope.clone(), receipt.clone()));
        assert!(state.confirmed_workspace(&output_id, &assembly).is_none());
        assert!(!state.placeholder_confirmed(&output_id, &assembly));
        assert_eq!(
            state.work_area(&output_id),
            Some(Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            })
        );
        let reserved_view = OutputViewRecord::Verified {
            context: context(),
            host_generation: host_generation.clone(),
            layout_revision: Counter(22),
            outputs: vec![Output {
                output: output_ref(output_generation.clone()),
                logical_size: Size {
                    width: 1920,
                    height: 1080,
                },
                scale_num: 1,
                scale_den: 1,
                primary: true,
                panel_allowed: true,
                work_area: Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1000,
                },
                reservations: vec![Reservation {
                    owner,
                    edge,
                    pixels,
                    request_id,
                    layout_revision: Counter(22),
                }],
                hosts: mapped_hosts.clone(),
            }],
        };
        state.apply_output_view(reserved_view);
        assert_eq!(
            state.work_area(&output_id),
            Some(Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1000
            })
        );
        let confirmed = state
            .confirmed_workspace(&output_id, &assembly)
            .expect("adopted reservation confirms the workspace");
        assert_eq!(
            confirmed.work_area,
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1000
            }
        );
        assert_eq!(confirmed.edge, Edge::Bottom);
        assert_eq!(confirmed.pixels, 80);
        assert_eq!(confirmed.decided_layout_revision, Counter(22));
        assert!(state.placeholder_confirmed(&output_id, &assembly));
        assert!(!state.apply_receipt(scope.clone(), receipt.clone()));
        let mut conflicting = receipt.clone();
        conflicting.decided_layout_revision = Some(Counter(23));
        assert!(!state.apply_receipt(scope.clone(), conflicting));

        // Removing the placeholder is authoritative; replaying the old
        // confirmation must not bring it back.
        state.apply_output_view(verified_view(
            host_generation,
            23,
            vec![Output {
                hosts: mapped_hosts,
                ..output(
                    output_ref(output_generation),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        assert_eq!(
            state.work_area(&output_id),
            Some(Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080
            })
        );
        assert!(state.confirmed_workspace(&output_id, &assembly).is_none());
        assert!(!state.placeholder_confirmed(&output_id, &assembly));
        assert!(!state.apply_receipt(scope, receipt));
    }

    #[test]
    fn closed_attempt_waits_for_newer_revision_then_requests_again() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let output_generation = id(50);
        let assembly = assembly();
        state.apply_startup(Some(startup_for(host_generation.clone())));
        state.apply_output_view(verified_view(
            host_generation.clone(),
            20,
            vec![output(
                output_ref(output_generation.clone()),
                (1920, 1080),
                true,
                true,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            )],
        ));
        let actions = state.plan_actions(&assembly);
        let scope = actions
            .iter()
            .find_map(|action| match action {
                LoginAction::PrepareHost { scope, .. } => Some(scope.clone()),
                _ => None,
            })
            .expect("prepare scope");
        let mut mapped_hosts = Vec::new();
        for action in &actions {
            let LoginAction::PrepareHost {
                seq, window, rect, ..
            } = action
            else {
                continue;
            };
            state
                .apply_host_bound(
                    scope.clone(),
                    *seq,
                    host_ref(host_generation.clone()),
                    id(60),
                    Counter(1),
                )
                .expect("attach action");
            mapped_hosts.push(PanelHost {
                window: window.clone(),
                owner: group_owner(&assembly),
                host: host_ref(host_generation.clone()),
                rect: *rect,
                state: HostState::Mapped,
            });
        }
        state.apply_output_view(verified_view(
            host_generation.clone(),
            21,
            vec![Output {
                hosts: mapped_hosts.clone(),
                ..output(
                    output_ref(output_generation.clone()),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        let first = state
            .plan_actions(&assembly)
            .into_iter()
            .find_map(|action| match action {
                LoginAction::ReservePanel {
                    seq,
                    owner,
                    expected_layout_revision,
                    ..
                } => Some((seq, owner, expected_layout_revision)),
                _ => None,
            })
            .expect("first reserve action");
        assert_eq!(first.2, Counter(21));
        assert!(state.apply_reserve_error(scope.clone(), first.0, Reason::Conflict));
        assert!(
            !state
                .plan_actions(&assembly)
                .iter()
                .any(|action| matches!(action, LoginAction::ReservePanel { .. })),
            "a closed attempt at revision 21 must not retry on the same revision"
        );

        state.apply_output_view(verified_view(
            host_generation.clone(),
            22,
            vec![Output {
                hosts: mapped_hosts.clone(),
                ..output(
                    output_ref(output_generation.clone()),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        let second = state
            .plan_actions(&assembly)
            .into_iter()
            .find_map(|action| match action {
                LoginAction::ReservePanel {
                    seq,
                    owner,
                    expected_layout_revision,
                    ..
                } => Some((seq, owner, expected_layout_revision)),
                _ => None,
            })
            .expect("newer revision reissues the reserve");
        assert_ne!(second.0, first.0);
        assert_eq!(second.2, Counter(22));
        let output_id = output_ref(output_generation.clone())
            .id
            .as_str()
            .to_string();
        let owner = second.1.clone();
        let set = state
            .apply_reserve_reply(scope.clone(), second.0, id(71), Counter(99))
            .expect("set reservation action");
        let (request_id, edge, pixels) = match set {
            LoginAction::SetReservation {
                request_id,
                edge,
                pixels,
                ..
            } => (request_id, edge, pixels),
            _ => unreachable!(),
        };
        assert!(!state.apply_set_reservation_error(
            scope.clone(),
            &output_id,
            &owner,
            &id(72),
            Counter(22),
            Reason::Conflict
        ));
        assert!(!state.apply_set_reservation_error(
            scope.clone(),
            &output_id,
            &owner,
            &request_id,
            Counter(21),
            Reason::Conflict
        ));
        assert!(state.apply_set_reservation_error(
            scope.clone(),
            &output_id,
            &owner,
            &request_id,
            Counter(22),
            Reason::Conflict
        ));
        let late_after_set_error = PanelReceipt {
            target: Target {
                context: context(),
                host_generation: host_generation.clone(),
                output: output_ref(output_generation.clone()),
            },
            owner: owner.clone(),
            expected_layout_revision: Counter(22),
            request_id: request_id.clone(),
            status: ReceiptStatusKind::Confirmed,
            decided_layout_revision: Some(Counter(22)),
            edge: Some(edge),
            pixels: Some(pixels),
            reason: None,
        };
        assert!(
            !state.apply_receipt(scope.clone(), late_after_set_error),
            "a set-reservation error retires the original request id"
        );
        assert!(
            !state
                .plan_actions(&assembly)
                .iter()
                .any(|action| matches!(action, LoginAction::ReservePanel { .. })),
            "a closed attempt at revision 22 must not retry on the same revision"
        );

        state.apply_output_view(verified_view(
            host_generation.clone(),
            23,
            vec![Output {
                hosts: mapped_hosts.clone(),
                ..output(
                    output_ref(output_generation.clone()),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        let third = state
            .plan_actions(&assembly)
            .into_iter()
            .find_map(|action| match action {
                LoginAction::ReservePanel {
                    seq,
                    expected_layout_revision,
                    ..
                } => Some((seq, expected_layout_revision)),
                _ => None,
            })
            .expect("set-reservation error also reissues on a newer revision");
        assert!(third.0 > second.0);
        assert_eq!(third.1, Counter(23));
        let set = state
            .apply_reserve_reply(scope.clone(), third.0, id(73), Counter(99))
            .expect("second set reservation action");
        let (request_id, edge, pixels) = match set {
            LoginAction::SetReservation {
                request_id,
                edge,
                pixels,
                ..
            } => (request_id, edge, pixels),
            _ => unreachable!(),
        };
        let rejected = PanelReceipt {
            target: Target {
                context: context(),
                host_generation: host_generation.clone(),
                output: output_ref(output_generation.clone()),
            },
            owner: owner.clone(),
            expected_layout_revision: Counter(23),
            request_id: request_id.clone(),
            status: ReceiptStatusKind::Rejected,
            decided_layout_revision: Some(Counter(23)),
            edge: None,
            pixels: None,
            reason: Some(Reason::NotAuthorized),
        };
        assert!(state.apply_receipt(scope.clone(), rejected.clone()));
        assert!(
            !state
                .plan_actions(&assembly)
                .iter()
                .any(|action| matches!(action, LoginAction::ReservePanel { .. })),
            "a rejected attempt at revision 23 must not retry on the same revision"
        );
        state.apply_output_view(verified_view(
            host_generation,
            24,
            vec![Output {
                hosts: mapped_hosts,
                ..output(
                    output_ref(output_generation.clone()),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                )
            }],
        ));
        let fourth = state
            .plan_actions(&assembly)
            .into_iter()
            .find_map(|action| match action {
                LoginAction::ReservePanel {
                    seq,
                    expected_layout_revision,
                    ..
                } => Some((seq, expected_layout_revision)),
                _ => None,
            })
            .expect("rejection also reissues on a newer revision");
        assert!(fourth.0 > third.0);
        assert_eq!(fourth.1, Counter(24));
        let mut late_confirmation = rejected;
        late_confirmation.status = ReceiptStatusKind::Confirmed;
        late_confirmation.decided_layout_revision = Some(Counter(23));
        late_confirmation.edge = Some(edge);
        late_confirmation.pixels = Some(pixels);
        late_confirmation.reason = None;
        assert!(
            !state.apply_receipt(scope, late_confirmation),
            "a retired request id cannot settle the replacement attempt"
        );
    }

    #[test]
    fn wire_validation_rejects_zero_revisions_and_oversized_pixels() {
        let mut invalid_output = output(
            output_ref(id(50)),
            (1920, 1080),
            true,
            true,
            Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
            },
        );
        invalid_output.reservations.push(Reservation {
            owner: ObjectId::parse("group.bottom-taskbar").unwrap(),
            edge: Edge::Bottom,
            pixels: 80,
            request_id: id(70),
            layout_revision: Counter(0),
        });
        assert!(invalid_output.validate().is_err());

        let base_receipt = PanelReceipt {
            target: Target {
                context: context(),
                host_generation: id(40),
                output: output_ref(id(50)),
            },
            owner: ObjectId::parse("group.bottom-taskbar").unwrap(),
            expected_layout_revision: Counter(1),
            request_id: id(70),
            status: ReceiptStatusKind::Confirmed,
            decided_layout_revision: Some(Counter(1)),
            edge: Some(Edge::Bottom),
            pixels: Some(80),
            reason: None,
        };
        assert!(base_receipt.validate().is_ok());
        let mut zero_expected = base_receipt.clone();
        zero_expected.expected_layout_revision = Counter(0);
        assert!(zero_expected.validate().is_err());
        let mut oversized = base_receipt;
        oversized.pixels = Some(i32::MAX as u32 + 1);
        assert!(oversized.validate().is_err());

        assert!(HostBinding {
            host: host_ref(id(40)),
            binding_id: id(60),
            expires_at_ns: Counter(0),
        }
        .validate()
        .is_err());
        assert!(ReserveReply {
            request_id: id(70),
            expires_at_ns: Counter(0),
        }
        .validate()
        .is_err());
    }

    #[test]
    fn panel_allowed_false_never_prepares_or_reserves() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let assembly = assembly();
        state.apply_startup(Some(startup_for(host_generation.clone())));
        state.apply_output_view(verified_view(
            host_generation,
            5,
            vec![output(
                output_ref(id(50)),
                (1920, 1080),
                true,
                false,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            )],
        ));
        assert!(state.plan_actions(&assembly).is_empty());
    }

    #[test]
    fn foreign_login_registration_is_not_adopted() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        state.apply_startup(Some(startup_for(host_generation.clone())));
        let mut foreign = startup_for(id(41));
        foreign.login = reference(RefKind::Login, id(2), id(2));
        foreign.seats[0].context.login = foreign.login.clone();
        assert!(!state.apply_startup(Some(foreign)));
        assert_eq!(state.startup(), Some(&startup_for(host_generation.clone())));
        let mut foreign_view = verified_view(host_generation, 1, Vec::new());
        if let OutputViewRecord::Verified { context, .. } = &mut foreign_view {
            context.login = reference(RefKind::Login, id(2), id(2));
        }
        assert!(!state.apply_output_view(foreign_view));
        assert!(!state.has_verified_scope());
    }

    #[test]
    fn capture_registration_requires_screencast_and_recorder() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let mut startup = startup_for(host_generation);
        let portal = PortalEndpoint {
            bus_socket_path: "/run/user/1000/bus".into(),
            owner: ":1.42".into(),
            generation: id(70),
        };
        startup.seats[0].screenshot = Availability::Bound {
            value: portal.clone(),
        };
        assert!(state.apply_startup(Some(startup.clone())));
        assert_eq!(state.capture_availability_for(&context()), (true, false));
        startup.seats[0].screencast = Availability::Bound { value: portal };
        assert!(state.apply_startup(Some(startup.clone())));
        assert_eq!(state.capture_availability_for(&context()), (true, false));
        startup.seats[0].recorder = Availability::Bound {
            value: Endpoint {
                socket_path: "/run/user/1000/luwe-recorder.sock".into(),
                generation: id(71),
            },
        };
        assert!(state.apply_startup(Some(startup.clone())));
        assert_eq!(state.capture_availability_for(&context()), (true, true));
        startup.seats[0].recorder = Availability::Unavailable {
            reason: Reason::Revoked,
        };
        assert!(state.apply_startup(Some(startup)));
        assert_eq!(state.capture_availability_for(&context()), (true, false));
    }

    #[test]
    fn two_outputs_share_window_ids_but_bind_separately() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let assembly = assembly();
        let output_a = reference(RefKind::Output, id(50), id(51));
        let output_b = reference(RefKind::Output, id(52), id(53));
        state.apply_startup(Some(startup_for(host_generation.clone())));
        state.apply_output_view(verified_view(
            host_generation.clone(),
            20,
            vec![
                output(
                    output_a.clone(),
                    (1920, 1080),
                    true,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                ),
                output(
                    output_b.clone(),
                    (1920, 1080),
                    false,
                    true,
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                ),
            ],
        ));
        let actions = state.plan_actions(&assembly);
        let prepares: Vec<(u64, ConnectionScope, String)> = actions
            .iter()
            .filter_map(|action| match action {
                LoginAction::PrepareHost {
                    seq,
                    scope,
                    output_id,
                    ..
                } => Some((*seq, scope.clone(), output_id.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            prepares.len(),
            4,
            "two outputs x two taskbar windows each prepare once"
        );
        let mut bound_outputs = BTreeSet::new();
        for (seq, scope, output_id) in prepares {
            let attach = state
                .apply_host_bound(
                    scope,
                    seq,
                    host_ref(host_generation.clone()),
                    id(60),
                    Counter(1),
                )
                .expect("attach action");
            match attach {
                LoginAction::AttachHost {
                    output_id: attached,
                    ..
                } => {
                    assert_eq!(attached, output_id);
                    bound_outputs.insert(attached);
                }
                _ => panic!("expected attach"),
            }
        }
        assert_eq!(
            bound_outputs,
            BTreeSet::from([
                output_a.id.as_str().to_string(),
                output_b.id.as_str().to_string()
            ])
        );
    }

    #[test]
    fn missing_panel_wayland_prepares_nothing_and_clears_host_state() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let output_generation = id(50);
        let assembly = assembly();
        state.apply_startup(Some(startup_for(host_generation.clone())));
        state.apply_output_view(verified_view(
            host_generation.clone(),
            20,
            vec![output(
                output_ref(output_generation.clone()),
                (1920, 1080),
                true,
                true,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
            )],
        ));
        let first = state.plan_actions(&assembly);
        assert!(
            first
                .iter()
                .all(|action| matches!(action, LoginAction::PrepareHost { .. })),
            "the established panel endpoint prepares hosts: {first:?}"
        );
        let (seq, scope) = first
            .iter()
            .find_map(|action| match action {
                LoginAction::PrepareHost { seq, scope, .. } => Some((*seq, scope.clone())),
                _ => None,
            })
            .expect("prepare request");
        assert!(state
            .apply_host_bound(
                scope.clone(),
                seq,
                host_ref(host_generation.clone()),
                id(60),
                Counter(1),
            )
            .is_some());
        assert!(!state.host_bindings.is_empty());

        let mut startup = startup_for(host_generation.clone());
        let Availability::Bound { value: host } = &mut startup.seats[0].host else {
            panic!("host endpoint must be bound");
        };
        host.panel_wayland = Availability::Unavailable {
            reason: Reason::AuthorityUnavailable,
        };
        assert!(state.apply_startup(Some(startup)));
        let actions = state.plan_actions(&assembly);
        assert!(
            actions.iter().all(|action| !matches!(
                action,
                LoginAction::PrepareHost { .. }
                    | LoginAction::AttachHost { .. }
                    | LoginAction::ReservePanel { .. }
            )),
            "unavailable panel Wayland emits zero host or reserve actions: {actions:?}"
        );
        assert!(state.pending_hosts.is_empty());
        assert!(state.host_bindings.is_empty());
    }

    #[test]
    fn capture_records_enforce_dbus_and_single_door_rules() {
        let capture = CaptureRef {
            context: context(),
            portal_generation: id(70),
            frontend: ":1.42".into(),
            sender: ":1.43".into(),
            start_request: "/org/freedesktop/portal/desktop/request/1_42/t1".into(),
            session: "/org/freedesktop/portal/desktop/session/1_42/s1".into(),
        };
        assert!(capture.validate().is_ok());
        let mut bad_frontend = capture.clone();
        bad_frontend.frontend = "org.freedesktop.portal.Desktop".into();
        assert!(bad_frontend.validate().is_err());
        let mut bad_path = capture.clone();
        bad_path.session = "/org/freedesktop/portal/desktop/session//s1".into();
        assert!(bad_path.validate().is_err());

        let job = JobKey {
            capture,
            recorder_generation: id(71),
            job_id: id(72),
        };
        assert!(StartRecordingArgs {
            job: job.clone(),
            stream_ids: vec![1],
            handle_kind: "portal_video_connection".into(),
        }
        .validate()
        .is_ok());
        assert!(StartRecordingArgs {
            job: job.clone(),
            stream_ids: vec![0],
            handle_kind: "portal_video_connection".into(),
        }
        .validate()
        .is_err());
        assert!(StartRecordingArgs {
            job: job.clone(),
            stream_ids: vec![1, 1],
            handle_kind: "portal_video_connection".into(),
        }
        .validate()
        .is_err());

        let status = |state, writer_closed, portal_closed, reason| RecordingStatus {
            job: job.clone(),
            revision: Counter(1),
            state,
            writer_closed,
            portal_closed,
            reason,
        };
        assert!(status(RecordingStateKind::Starting, false, false, None)
            .validate()
            .is_ok());
        assert!(status(RecordingStateKind::Recording, false, false, None)
            .validate()
            .is_ok());
        assert!(status(RecordingStateKind::Stopping, true, false, None)
            .validate()
            .is_ok());
        assert!(status(
            RecordingStateKind::Stopping,
            false,
            false,
            Some(Reason::NotAvailable)
        )
        .validate()
        .is_ok());
        assert!(status(RecordingStateKind::Closed, true, true, None)
            .validate()
            .is_ok());
        assert!(
            status(RecordingStateKind::Closed, true, false, None)
                .validate()
                .is_err(),
            "one closed door must not settle a recording"
        );
        assert!(status(
            RecordingStateKind::Closed,
            true,
            true,
            Some(Reason::Conflict)
        )
        .validate()
        .is_err());
        assert!(status(
            RecordingStateKind::Failed,
            true,
            true,
            Some(Reason::NotAvailable)
        )
        .validate()
        .is_ok());
        assert!(status(RecordingStateKind::Failed, true, true, None)
            .validate()
            .is_err());
        assert!(status(RecordingStateKind::Recording, true, false, None)
            .validate()
            .is_err());
    }

    #[test]
    fn capture_registration_is_isolated_per_mount() {
        let mut state = LoginInputState::new();
        let host_generation = id(40);
        let mut startup = startup_for(host_generation);
        let portal = PortalEndpoint {
            bus_socket_path: "/run/user/1000/bus".into(),
            owner: ":1.42".into(),
            generation: id(70),
        };
        startup.seats[0].screenshot = Availability::Bound {
            value: portal.clone(),
        };
        let first_context = startup.seats[0].context.clone();
        let mut second_context = first_context.clone();
        second_context.seat = reference(RefKind::Seat, id(15), id(16));
        second_context.attachment_generation = id(17);
        let mut second = startup.seats[0].clone();
        second.context = second_context.clone();
        second.screenshot = Availability::Unavailable {
            reason: Reason::NotReady,
        };
        second.screencast = Availability::Bound { value: portal };
        second.recorder = Availability::Bound {
            value: Endpoint {
                socket_path: "/run/user/1000/luwe-recorder.sock".into(),
                generation: id(71),
            },
        };
        startup.seats.push(second);
        assert!(state.apply_startup(Some(startup)));
        assert_eq!(
            state.capture_availability_for(&first_context),
            (true, false),
            "first mount keeps only its own screenshot registration"
        );
        assert_eq!(
            state.capture_availability_for(&second_context),
            (false, true),
            "second mount gets recording without borrowing the screenshot endpoint"
        );
    }
}
