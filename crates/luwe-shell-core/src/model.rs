use chrono::{DateTime, Utc};

use crate::ids::{
    AppId, AudioDeviceId, DesktopItemId, LoginRef, MediaPlayerId, OutputId, SeatRef,
    SettingsSubpanelId, SharingId, ViewRef, VolumeId, WindowId, WorkspaceId,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub const fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

// ---------------------------------------------------------------------------
// Panel preferences and placements (C-64, C-65, C-66)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelThickness {
    Thin,
    Standard,
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PanelScope {
    PerScreen,
    FollowPrimary,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelPreferences {
    pub edge: PanelEdge,
    pub thickness: PanelThickness,
    pub auto_hide: bool,
    pub scope: PanelScope,
}

impl Default for PanelPreferences {
    fn default() -> Self {
        Self {
            edge: PanelEdge::Bottom,
            thickness: PanelThickness::Standard,
            auto_hide: false,
            scope: PanelScope::PerScreen,
        }
    }
}

/// Confirmed presentation of a panel on one approved output.
#[derive(Clone, Debug, PartialEq)]
pub struct PanelPlacement {
    pub output_id: OutputId,
    pub edge: PanelEdge,
    pub thickness: PanelThickness,
    pub thickness_px: f64,
    /// Presentation confirmed by the compositor for this output.
    pub confirmed: bool,
    /// Reason when this output rejected or has not confirmed the placement.
    pub rejection_reason: Option<String>,
    /// Whether the compositor confirmed the panel placeholder on this output.
    pub placeholder_confirmed: bool,
    /// Reason when the placeholder was not granted.
    pub placeholder_reason: Option<String>,
}

// ---------------------------------------------------------------------------
// Desktop, layout and window read models (C-4, C-5, C-77, C-78)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct OutputView {
    pub id: OutputId,
    pub name: String,
    pub logical_size: Size,
    pub scale: f64,
    pub enabled: bool,
    pub authorized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceScope {
    Global,
    PerOutput(OutputId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceView {
    pub id: WorkspaceId,
    pub name: String,
    pub short_marker: String,
    pub scope: WorkspaceScope,
    pub active: bool,
    /// The authority confirmed the scope allows switching.
    pub switchable: bool,
    pub read_only_reason: Option<String>,
    /// `None` means the count is unknown and must be omitted, never shown as 0.
    pub window_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowView {
    pub id: WindowId,
    pub title: Option<String>,
    pub app_id: AppId,
    pub app_name: String,
    pub workspace_id: WorkspaceId,
    pub output_id: OutputId,
    /// The scope whose current workspace is compared when activating.
    pub activation_scope: WorkspaceScope,
    pub minimized: bool,
    pub hidden: bool,
    pub paused: bool,
    pub focused: bool,
    pub readable: bool,
    /// Activation eligibility confirmed by the compositor for this seat.
    pub activatable: bool,
    pub read_only_reason: Option<String>,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutView {
    pub view: ViewRef,
    pub outputs: Vec<OutputView>,
    pub workspaces: Vec<WorkspaceView>,
    pub windows: Vec<WindowView>,
    pub focused_window: Option<WindowId>,
    pub current_workspace: Option<WorkspaceId>,
    /// Per-output current workspace for split (per-output) scope.
    pub per_output_current: Vec<(OutputId, WorkspaceId)>,
    pub primary_output: Option<OutputId>,
    pub placeholders: Vec<PanelPlaceholder>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PanelPlaceholder {
    pub output_id: OutputId,
    pub edge: PanelEdge,
    pub thickness_px: f64,
    pub confirmed: bool,
}

impl LayoutView {
    pub fn output(&self, id: &str) -> Option<&OutputView> {
        self.outputs.iter().find(|output| output.id.as_str() == id)
    }

    pub fn workspace(&self, id: &str) -> Option<&WorkspaceView> {
        self.workspaces
            .iter()
            .find(|workspace| workspace.id.as_str() == id)
    }

    pub fn window(&self, id: &str) -> Option<&WindowView> {
        self.windows.iter().find(|window| window.id.as_str() == id)
    }

    pub fn current_workspace_for(&self, scope: &WorkspaceScope) -> Option<&WorkspaceId> {
        match scope {
            WorkspaceScope::Global => self.current_workspace.as_ref(),
            WorkspaceScope::PerOutput(output_id) => self
                .per_output_current
                .iter()
                .find(|(id, _)| id == output_id)
                .map(|(_, workspace)| workspace)
                .or(self.current_workspace.as_ref()),
        }
    }
}

// ---------------------------------------------------------------------------
// Desktop and files read models (C-70 .. C-73)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopSortOrder {
    Name,
    Modified,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopItemKind {
    File,
    Folder,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopItem {
    pub id: DesktopItemId,
    pub name: String,
    pub sort_key: String,
    pub kind: DesktopItemKind,
    pub modified: Option<DateTime<Utc>>,
    pub location: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeView {
    pub id: VolumeId,
    pub name: String,
    pub mount_location: String,
    /// Services confirmed the mount fact for this login.
    pub mounted: bool,
    /// Files/user presentation may open it, but this is not file access.
    pub openable: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardFileItem {
    pub source_location: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WallpaperView {
    /// Whether the wallpaper resource could be read.
    pub readable: bool,
    pub source: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopDirectoryView {
    pub location: String,
    pub writable: bool,
    pub read_only_reason: Option<String>,
    pub items: Vec<DesktopItem>,
    pub clipboard_files: Vec<ClipboardFileItem>,
    pub clipboard_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashView {
    /// Files confirmed this login's trash is manageable.
    pub manageable: bool,
    pub empty: bool,
    pub scope_items: Vec<String>,
    pub unavailable_reason: Option<String>,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopView {
    pub wallpaper: WallpaperView,
    pub directory: DesktopDirectoryView,
    pub trash: TrashView,
    pub volumes: Vec<VolumeView>,
    pub home_location: String,
    pub sort_order: DesktopSortOrder,
}

// ---------------------------------------------------------------------------
// Launcher, settings and hotkey read models (C-27, C-60 .. C-63, C-76)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AppCategory {
    AudioVideo,
    Audio,
    Video,
    Development,
    Education,
    Game,
    Graphics,
    Network,
    Office,
    Science,
    Settings,
    System,
    Utility,
    Uncategorized,
}

impl AppCategory {
    /// Desktop Entry Main Categories in the order presented to users.
    pub const STANDARD: [AppCategory; 13] = [
        AppCategory::AudioVideo,
        AppCategory::Audio,
        AppCategory::Video,
        AppCategory::Development,
        AppCategory::Education,
        AppCategory::Game,
        AppCategory::Graphics,
        AppCategory::Network,
        AppCategory::Office,
        AppCategory::Science,
        AppCategory::Settings,
        AppCategory::System,
        AppCategory::Utility,
    ];

    pub fn from_desktop_entry(value: &str) -> Option<Self> {
        match value {
            "AudioVideo" => Some(AppCategory::AudioVideo),
            "Audio" => Some(AppCategory::Audio),
            "Video" => Some(AppCategory::Video),
            "Development" => Some(AppCategory::Development),
            "Education" => Some(AppCategory::Education),
            "Game" => Some(AppCategory::Game),
            "Graphics" => Some(AppCategory::Graphics),
            "Network" => Some(AppCategory::Network),
            "Office" => Some(AppCategory::Office),
            "Science" => Some(AppCategory::Science),
            "Settings" => Some(AppCategory::Settings),
            "System" => Some(AppCategory::System),
            "Utility" => Some(AppCategory::Utility),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub app_id: AppId,
    pub name: String,
    pub sort_key: String,
    pub keywords: Vec<String>,
    pub categories: Vec<AppCategory>,
    pub icon_name: Option<String>,
    pub visible: bool,
    pub launchable: bool,
    pub invalid_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsSubpanel {
    pub id: SettingsSubpanelId,
    pub title: String,
    pub keywords: Vec<String>,
    pub available: bool,
    pub invalid_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyRegistration {
    Registered,
    Unavailable(String),
    Conflict(String),
    Revoked(String),
}

impl HotkeyRegistration {
    pub fn problem(&self) -> Option<&str> {
        match self {
            HotkeyRegistration::Registered => None,
            HotkeyRegistration::Unavailable(reason)
            | HotkeyRegistration::Conflict(reason)
            | HotkeyRegistration::Revoked(reason) => Some(reason.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionActionKind {
    Lock,
    Logout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionAction {
    pub kind: SessionActionKind,
    pub label: String,
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherView {
    pub apps: Vec<AppEntry>,
    pub pinned: Vec<AppId>,
    pub recent: Vec<AppId>,
    /// `None` when Settings published no entry catalogue at all.
    pub settings_subpanels: Option<Vec<SettingsSubpanel>>,
    pub settings_entry_available: bool,
    pub settings_entry_reason: Option<String>,
    pub hotkey: HotkeyRegistration,
    pub session_actions: Vec<SessionAction>,
}

// ---------------------------------------------------------------------------
// Notification and DND read models (C-18, C-19, C-74, C-75)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AppIdentity {
    /// Verified desktop identity (e.g. desktop id with instance scope).
    pub desktop_id: String,
    pub instance: String,
}

impl AppIdentity {
    pub fn new(desktop_id: impl Into<String>, instance: impl Into<String>) -> Self {
        Self {
            desktop_id: desktop_id.into(),
            instance: instance.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DndSchedule {
    pub enabled: bool,
    /// Monday = 1 .. Sunday = 7, sorted ascending, unique.
    pub start_weekdays: Vec<u8>,
    /// Minutes since local midnight, 0..=1439.
    pub start_minute: u16,
    pub end_minute: u16,
}

impl DndSchedule {
    pub fn validate(&self) -> Result<(), String> {
        if self.start_minute >= 1440 || self.end_minute >= 1440 {
            return Err("时间超出当日范围".into());
        }
        if self.start_minute == self.end_minute {
            return Err("开始与结束时间不能相同".into());
        }
        if self.start_weekdays.iter().any(|day| !(1..=7).contains(day)) {
            return Err("星期超出范围".into());
        }
        if self.enabled && self.start_weekdays.is_empty() {
            return Err("至少选择一个星期".into());
        }
        Ok(())
    }

    pub fn normalized_weekdays(&self) -> Vec<u8> {
        let mut days = self.start_weekdays.clone();
        days.sort_unstable();
        days.dedup();
        days
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DndPreferences {
    pub manual: bool,
    pub schedule: Option<DndSchedule>,
    /// Revision of the effective login context this plan came from.
    pub confirmed_revision: Option<u64>,
    pub save_failure_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsEntryState {
    Available,
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationPreferencesView {
    /// Per verified application identity banner switches. Absence means allowed.
    pub banner_disabled: Vec<AppIdentity>,
    pub dnd: DndPreferences,
    pub privacy_entry: SettingsEntryState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationInput {
    pub replaces_id: u64,
    pub sender: AppIdentity,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub actions: Vec<NotificationAction>,
    pub expire_timeout_ms: i32,
    pub transient: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAction {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Expired,
    Dismissed,
    ClosedBySender,
    Replaced,
}

impl CloseReason {
    /// Wire value for `org.freedesktop.Notifications.NotificationClosed`.
    pub fn wire_reason(self) -> u32 {
        match self {
            CloseReason::Expired => 1,
            CloseReason::Dismissed => 2,
            CloseReason::ClosedBySender => 3,
            CloseReason::Replaced => 4,
        }
    }
}

// ---------------------------------------------------------------------------
// Quick settings read models (C-67 .. C-69, C-80 .. C-82)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioDirection {
    Output,
    Input,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioScope {
    Login,
    Shared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceView {
    pub id: AudioDeviceId,
    pub name: String,
    pub direction: AudioDirection,
    pub scope: AudioScope,
    pub revision: u64,
    pub writable: bool,
    pub disabled_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioRouteView {
    pub direction: AudioDirection,
    pub scope: AudioScope,
    pub current: Option<AudioDeviceId>,
    pub devices: Vec<AudioDeviceView>,
    pub read_authorized: bool,
    pub offline: bool,
    pub last_observed: Option<AudioDeviceId>,
    pub write_reason: Option<String>,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioView {
    pub routes: Vec<AudioRouteView>,
    /// Confirmed terminal revision for an accepted switch.
    pub terminal_revision: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrightnessWrite {
    Writable { min: u8, max: u8, step: u8 },
    ReadOnly,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrightnessView {
    pub output_id: OutputId,
    pub output_name: String,
    pub value_percent: u8,
    /// Whether the output change is shared with other logins/seats.
    pub shared_effect: bool,
    pub scope_label: String,
    pub read_authorized: bool,
    pub write: BrightnessWrite,
    pub write_reason: Option<String>,
    pub offline: bool,
    pub revision: u64,
    /// Present when a write was accepted: terminal revision confirmed it.
    pub terminal_revision: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPlayerView {
    pub id: MediaPlayerId,
    pub name: String,
    pub title: Option<String>,
    pub state: PlaybackState,
    pub allowed_actions: Vec<MediaAction>,
    pub revision: u64,
    pub controllable: bool,
    pub read_only_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaView {
    /// No verified Services MPRIS capability or no visible player: hide item.
    Hidden { reason: String },
    Visible {
        players: Vec<MediaPlayerView>,
        capability_reason: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureCapability {
    Available,
    Disabled(String),
}

impl CaptureCapability {
    pub fn is_available(&self) -> bool {
        matches!(self, CaptureCapability::Available)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotResult {
    pub file_name: String,
    pub location: String,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureAttempt {
    Idle,
    Selecting,
    Cancelled,
    Denied,
    Failed(String),
    Completed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingView {
    pub state: RecordingState,
    pub target: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordingState {
    Idle,
    Starting,
    Recording,
    Stopping,
    StopPending,
    Stopped,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureView {
    pub screenshot_capability: CaptureCapability,
    pub recording_capability: CaptureCapability,
    pub screenshot_attempt: CaptureAttempt,
    pub screenshot_result: Option<ScreenshotResult>,
    pub recording: RecordingView,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharingKind {
    ApplicationShare,
    RemoteAssist,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharingMode {
    CoControl,
    ViewOnly,
    PendingStop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharingView {
    pub id: SharingId,
    pub kind: SharingKind,
    pub source_name: String,
    pub mode: SharingMode,
    pub stop_revision: u64,
    pub stop_action_label: String,
    pub controllable: bool,
    pub stop_unavailable_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickSettingsView {
    pub network_label: String,
    pub network_offline: bool,
    pub battery_percent: Option<u8>,
    pub session_volume_percent: Option<u8>,
    pub audio: AudioView,
    pub brightness: Option<BrightnessView>,
    pub media: MediaView,
    pub capture: CaptureView,
    pub sharing: Vec<SharingView>,
    pub sound_settings_direct: CaptureCapability,
    pub revision: u64,
}

// ---------------------------------------------------------------------------
// Clock and display read models
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    Short,
    Medium,
    Long,
    Full,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimeStyle {
    Short,
    Medium,
    Long,
    Full,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormattingContext {
    pub language_preferences: Vec<String>,
    pub region: String,
    pub time_zone: String,
    pub hour_cycle: String,
    pub locale_data_version: Option<String>,
    pub tzdb_version: Option<String>,
    pub date_style: DateStyle,
    pub time_style: TimeStyle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Light,
    Dark,
    HighContrast,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayPreferences {
    pub theme: ThemeMode,
    pub reduce_transparency: bool,
    pub blur_available: bool,
}

impl Default for DisplayPreferences {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Light,
            reduce_transparency: false,
            blur_available: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Complete read snapshot and status
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct ShellSnapshot {
    pub login: LoginRef,
    pub seat: SeatRef,
    pub view: ViewRef,
    pub now: DateTime<Utc>,
    pub layout: LayoutView,
    pub panel_preferences: PanelPreferences,
    pub panel_placements: Vec<PanelPlacement>,
    pub desktop: DesktopView,
    pub launcher: LauncherView,
    pub notifications: NotificationPreferencesView,
    pub quick: QuickSettingsView,
    pub formatting: FormattingContext,
    pub display: DisplayPreferences,
    pub locked: bool,
    pub trusted_surface: bool,
    /// Whether the shell may still present normal surfaces for this login.
    pub presentation_authorized: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadStatus {
    Loading,
    Ready,
    Error(String),
}
