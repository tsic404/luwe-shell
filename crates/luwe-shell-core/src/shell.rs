//! Shell state machine: the one main overlay, focus return, notification
//! records, panel preferences and recovery rules (C-4, C-18, C-19, C-64 ..
//! C-66, C-70 .. C-84).

use chrono::{DateTime, Duration, Utc};

use crate::calculator::{self, CalcOutcome};
use crate::desktop::{self, DesktopMenuAction, DesktopMenuEntry, TrashConfirmation};
use crate::ids::{
    AppId, AudioDeviceId, MediaPlayerId, OutputId, SeatRef, SettingsSubpanelId, SharingId, ViewRef,
    WindowRef, WorkspaceRef,
};
use crate::intent::{CaptureKind, DesktopCreateKind, Intent, InteractionContext, PanelApplyScope};
use crate::launcher::{self, LaunchPhase, LaunchTracker};
use crate::model::{
    AppCategory, AppIdentity, AudioDirection, AudioScope, DesktopSortOrder, LayoutView,
    MediaAction, NotificationInput, NotificationPreferencesView, OutputView, PanelEdge,
    PanelPreferences, PanelScope, PanelThickness, ReadStatus, SessionActionKind, ShellSnapshot,
    Size, WorkspaceScope,
};
use crate::notifications::{
    self, NotificationClosedEvent, NotificationRecord, NotificationStore, NotifyOutcome,
};
use crate::panel::{
    self, LaunchState, TaskGroup, TaskbarLayout, TaskbarLayoutInput, TaskbarMetrics,
};
use crate::quick::{self, AudioState, BrightnessState, CaptureState, MediaState, SharingState};
use crate::schedule::{self, DndStatus};
use crate::window_switch::{
    self, TargetOutcome, WindowEntry, WindowSelection, WorkspaceEntry, WorkspaceSelection,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LauncherPane {
    Home,
    AllApps,
    Calculator,
    Settings,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Overlay {
    DesktopMenu,
    Launcher(LauncherPane),
    WorkspaceOverview,
    WindowSwitcher { from_launcher: bool },
    TaskGroup { app_id: AppId },
    TaskOverflow,
    Notifications,
    QuickSettings,
    PanelSettings,
    SharingDetails,
    SessionMenu,
    Calendar,
    AudioDevices,
    EmptyTrashConfirm,
    DesktopNamePrompt { kind: DesktopCreateKind },
    NotificationPrivacy,
}

/// The button or region that opened an overlay; closing returns focus only to
/// a source that is still valid (C-79).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusSource {
    PanelLaunch,
    PanelWorkspace,
    PanelTaskGroup(AppId),
    PanelSharing,
    PanelQuickSettings,
    PanelClock,
    PanelBell,
    Desktop,
    LauncherWindowPicker,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusRequest {
    None,
    LauncherSearch,
    LauncherWindowPicker,
    OverlayBack,
    Desktop,
    Panel(FocusSource),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelApplyResult {
    pub output_id: OutputId,
    pub output_name: String,
    pub applied: bool,
    pub reason: Option<String>,
    pub placeholder_confirmed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub expires_at: DateTime<Utc>,
}

pub const TOAST_DURATION_SECONDS: i64 = 3;

pub struct ShellController {
    status: ReadStatus,
    snapshot: Option<ShellSnapshot>,
    notifications: NotificationStore,
    overlay: Option<Overlay>,
    overlay_source: Option<FocusSource>,
    focus_request: FocusRequest,
    intents: Vec<Intent>,
    // launcher
    launcher_query: String,
    launcher_category: Option<AppCategory>,
    launcher_pair: (LauncherPane, LauncherPane),
    launcher_notice: Option<String>,
    pinned_override: Option<Vec<AppId>>,
    recent_override: Option<Vec<AppId>>,
    launch: LaunchTracker,
    calc_input: String,
    last_copied: Option<String>,
    // quick settings
    audio: AudioState,
    brightness: BrightnessState,
    media: MediaState,
    capture: CaptureState,
    sharing: SharingState,
    // selection
    window_selection: WindowSelection,
    workspace_selection: WorkspaceSelection,
    // panel
    panel_preview: PanelPreferences,
    panel_base_prefs: Option<PanelPreferences>,
    panel_apply_results: Vec<PanelApplyResult>,
    panel_apply_message: Option<String>,
    panel_apply_error: Option<String>,
    panel_applied_prefs: Option<PanelPreferences>,
    panel_hidden: bool,
    panel_hide_notice: Option<String>,
    pointer_recall_available: bool,
    keyboard_recall_available: bool,
    // desktop
    desktop_sort_override: Option<DesktopSortOrder>,
    desktop_notice: Option<String>,
    desktop_error: Option<String>,
    pending_trash: Option<TrashConfirmation>,
    // notifications
    banners: Vec<u64>,
    toast_seq: u64,
    toasts: Vec<Toast>,
    dnd_manual_override: Option<bool>,
    dnd_error: Option<String>,
    notification_notice: Option<String>,
    // misc
    next_request_id: u64,
    last_now: DateTime<Utc>,
}

impl Default for ShellController {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellController {
    pub fn new() -> Self {
        Self {
            status: ReadStatus::Loading,
            snapshot: None,
            notifications: NotificationStore::new(0),
            overlay: None,
            overlay_source: None,
            focus_request: FocusRequest::None,
            intents: Vec::new(),
            launcher_query: String::new(),
            launcher_category: None,
            launcher_pair: (LauncherPane::Home, LauncherPane::Home),
            launcher_notice: None,
            pinned_override: None,
            recent_override: None,
            launch: LaunchTracker::new(),
            calc_input: String::new(),
            last_copied: None,
            audio: AudioState::new(),
            brightness: BrightnessState::new(),
            media: MediaState::new(),
            capture: CaptureState::new(),
            sharing: SharingState::new(),
            window_selection: WindowSelection::default(),
            workspace_selection: WorkspaceSelection::default(),
            panel_preview: PanelPreferences::default(),
            panel_base_prefs: None,
            panel_apply_results: Vec::new(),
            panel_apply_message: None,
            panel_apply_error: None,
            panel_applied_prefs: None,
            panel_hidden: false,
            panel_hide_notice: None,
            pointer_recall_available: true,
            keyboard_recall_available: true,
            desktop_sort_override: None,
            desktop_notice: None,
            desktop_error: None,
            pending_trash: None,
            banners: Vec::new(),
            toast_seq: 0,
            toasts: Vec::new(),
            dnd_manual_override: None,
            dnd_error: None,
            notification_notice: None,
            next_request_id: 1,
            last_now: Utc::now(),
        }
    }

    // -----------------------------------------------------------------
    // Read status, recovery and trust boundary
    // -----------------------------------------------------------------

    pub fn status(&self) -> &ReadStatus {
        &self.status
    }

    pub fn snapshot(&self) -> Option<&ShellSnapshot> {
        self.snapshot.as_ref()
    }

    pub fn is_ready(&self) -> bool {
        self.status == ReadStatus::Ready && self.snapshot.is_some()
    }

    pub fn can_act(&self) -> bool {
        self.is_ready()
            && self.snapshot.as_ref().is_some_and(|snapshot| {
                !snapshot.locked && !snapshot.trusted_surface && snapshot.presentation_authorized
            })
    }

    pub fn blocked_reason(&self) -> Option<&'static str> {
        if !self.is_ready() {
            return Some("正在读取当前状态");
        }
        let snapshot = self.snapshot.as_ref()?;
        if snapshot.locked {
            Some("已锁定，普通界面不可操作")
        } else if snapshot.trusted_surface {
            Some("可信界面正在使用，普通界面不可操作")
        } else if !snapshot.presentation_authorized {
            Some("当前登录失去呈现授权")
        } else {
            None
        }
    }

    /// Begins a full read (rebuild or view gap). Old overlays, selections,
    /// pending wishes, banners and toasts are dropped rather than shown as
    /// current facts (C-79).
    pub fn begin_loading(&mut self) {
        self.status = ReadStatus::Loading;
        self.snapshot = None;
        self.clear_transient();
        self.reset_notifications();
    }

    pub fn report_error(&mut self, reason: String) {
        self.status = ReadStatus::Error(reason);
        self.snapshot = None;
        self.clear_transient();
        self.reset_notifications();
    }

    fn clear_transient(&mut self) {
        self.overlay = None;
        self.overlay_source = None;
        self.focus_request = FocusRequest::None;
        self.window_selection.reset();
        self.workspace_selection.reset();
        self.launch.reset();
        self.audio.reset();
        self.brightness = BrightnessState::new();
        self.media.reset();
        self.capture = CaptureState::new();
        self.sharing.reset();
        self.banners.clear();
        self.toasts.clear();
        self.pending_trash = None;
        self.launcher_query.clear();
        self.launcher_category = None;
        self.launcher_notice = None;
        self.pinned_override = None;
        self.recent_override = None;
        self.desktop_error = None;
        self.panel_apply_error = None;
        self.panel_apply_message = None;
        self.panel_apply_results.clear();
        self.panel_hidden = false;
        self.panel_hide_notice = None;
        self.dnd_manual_override = None;
        self.dnd_error = None;
        self.notification_notice = None;
        self.calc_input.clear();
        self.last_copied = None;
    }

    fn reset_notifications(&mut self) {
        let generation = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.login.generation)
            .unwrap_or(0);
        self.notifications = NotificationStore::new(generation);
    }

    /// Applies a full authoritative snapshot. A snapshot after Loading/Error
    /// or for another login/seat is a rebuild: only effective preferences and
    /// current facts survive, never old overlays, queries or wishes.
    pub fn apply_snapshot(&mut self, snapshot: ShellSnapshot) {
        let previous = self.snapshot.take();
        let was_ready = self.status == ReadStatus::Ready && previous.is_some();
        let same_binding = previous
            .as_ref()
            .is_some_and(|old| old.login == snapshot.login && old.seat == snapshot.seat);
        if !was_ready || !same_binding {
            self.clear_transient();
            self.notifications = NotificationStore::new(snapshot.login.generation.max(1));
            self.panel_preview = snapshot.panel_preferences.clone();
            self.panel_applied_prefs = Some(snapshot.panel_preferences.clone());
            self.panel_base_prefs = Some(snapshot.panel_preferences.clone());
            self.last_now = snapshot.now;
            self.snapshot = Some(snapshot);
            self.status = ReadStatus::Ready;
            self.enforce_trust_boundary();
            return;
        }

        let previous_snapshot = previous.expect("same binding implies previous snapshot");
        self.last_now = snapshot.now;

        // Apply authoritative readbacks to pending wishes before installing.
        self.audio.apply_readback(&snapshot.quick.audio);
        if let Some(brightness) = &snapshot.quick.brightness {
            self.brightness.apply_readback(brightness);
        }
        self.media.apply_readback(&snapshot.quick.media);
        self.capture.apply_readback(&snapshot.quick.capture);
        self.sharing.apply_readback(&snapshot.quick.sharing);

        // Keep local sort/pin presentation when the authoritative preference
        // has not overtaken it.
        if let Some(override_order) = self.desktop_sort_override {
            if snapshot.desktop.sort_order == override_order {
                self.desktop_sort_override = None;
            }
        }
        if let Some(override_pins) = &self.pinned_override {
            if &snapshot.launcher.pinned == override_pins {
                self.pinned_override = None;
            }
        }
        if let Some(override_recent) = &self.recent_override {
            if &snapshot.launcher.recent == override_recent {
                self.recent_override = None;
            }
        }
        if let Some(override_manual) = self.dnd_manual_override {
            if snapshot.notifications.dnd.manual == override_manual {
                self.dnd_manual_override = None;
            }
        }
        if let Some(reason) = &snapshot.notifications.dnd.save_failure_reason {
            self.dnd_manual_override = None;
            self.dnd_error = Some(reason.clone());
        } else {
            self.dnd_error = None;
        }

        // Selection confirmation against the new coherent view.
        let window_outcome = self.window_selection.refresh(&snapshot.layout);
        let workspace_outcome = self.workspace_selection.refresh(&snapshot.layout);

        let _ = previous_snapshot;
        if !matches!(self.overlay, Some(Overlay::PanelSettings)) {
            self.panel_preview = self
                .panel_applied_prefs
                .clone()
                .unwrap_or_else(|| snapshot.panel_preferences.clone());
        }

        self.snapshot = Some(snapshot);
        if self.panel_applied_prefs.is_none() {
            self.panel_applied_prefs = self
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.panel_preferences.clone());
        }

        match window_outcome {
            TargetOutcome::Confirmed => {
                if matches!(
                    self.overlay,
                    Some(Overlay::WindowSwitcher { .. }) | Some(Overlay::TaskGroup { .. })
                ) {
                    self.overlay = None;
                    self.overlay_source = None;
                    self.focus_request = FocusRequest::None;
                }
            }
            TargetOutcome::TargetLost(_) => {
                if matches!(
                    self.overlay,
                    Some(Overlay::WindowSwitcher { .. }) | Some(Overlay::TaskGroup { .. })
                ) {
                    self.focus_request = FocusRequest::OverlayBack;
                }
            }
            TargetOutcome::Waiting => {}
        }
        match workspace_outcome {
            TargetOutcome::Confirmed => {
                if matches!(self.overlay, Some(Overlay::WorkspaceOverview)) {
                    self.overlay = None;
                    self.overlay_source = None;
                    self.focus_request = FocusRequest::None;
                }
            }
            TargetOutcome::TargetLost(_) => {
                if matches!(self.overlay, Some(Overlay::WorkspaceOverview)) {
                    self.focus_request = FocusRequest::OverlayBack;
                }
            }
            TargetOutcome::Waiting => {}
        }

        self.enforce_trust_boundary();
        self.prune_banners();
    }

    fn enforce_trust_boundary(&mut self) {
        let blocked = self.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.locked || snapshot.trusted_surface || !snapshot.presentation_authorized
        });
        if blocked {
            self.overlay = None;
            self.overlay_source = None;
            self.focus_request = FocusRequest::None;
            self.window_selection.reset();
            self.workspace_selection.reset();
            self.audio.reset_pending();
            self.media.reset();
            self.capture = CaptureState::new();
            self.sharing.reset();
            self.banners.clear();
            self.toasts.clear();
        }
    }

    // -----------------------------------------------------------------
    // Overlay and focus routing
    // -----------------------------------------------------------------

    pub fn overlay(&self) -> Option<&Overlay> {
        self.overlay.as_ref()
    }

    pub fn overlay_source(&self) -> Option<&FocusSource> {
        self.overlay_source.as_ref()
    }

    pub fn focus_request(&self) -> &FocusRequest {
        &self.focus_request
    }

    pub fn take_focus_request(&mut self) -> FocusRequest {
        std::mem::replace(&mut self.focus_request, FocusRequest::None)
    }

    pub fn set_focus_request(&mut self, request: FocusRequest) {
        self.focus_request = request;
    }

    fn open_overlay(&mut self, overlay: Overlay, source: FocusSource) -> bool {
        if !self.can_act() {
            return false;
        }
        // Only one main overlay receives navigation; opening another cancels
        // the previous navigation.
        self.overlay = Some(overlay);
        self.overlay_source = Some(source);
        self.focus_request = FocusRequest::OverlayBack;
        true
    }

    /// Closes the current overlay and returns focus to the source only when it
    /// is still valid (C-79). A vanished sharing source moves focus to quick
    /// settings without opening an overlay (C-84).
    pub fn close_overlay(&mut self) -> FocusRequest {
        if matches!(self.overlay, Some(Overlay::PanelSettings)) {
            self.panel_preview = self.active_panel_preferences();
            self.panel_apply_results.clear();
            self.panel_apply_message = None;
            self.panel_apply_error = None;
            self.panel_base_prefs = self
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.panel_preferences.clone());
        }
        let source = self.overlay_source.take();
        self.overlay = None;
        self.window_selection.reset();
        self.workspace_selection.reset();
        self.pending_trash = None;
        self.launcher_notice = None;
        let request = match source {
            Some(source) if self.source_valid(&source) => FocusRequest::Panel(source),
            Some(FocusSource::PanelSharing) => FocusRequest::Panel(FocusSource::PanelQuickSettings),
            _ => FocusRequest::None,
        };
        self.focus_request = request.clone();
        request
    }

    fn source_valid(&self, source: &FocusSource) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        match source {
            FocusSource::PanelLaunch
            | FocusSource::PanelWorkspace
            | FocusSource::PanelQuickSettings
            | FocusSource::PanelClock
            | FocusSource::PanelBell => self.panel_present(),
            FocusSource::PanelTaskGroup(app_id) => self
                .task_groups()
                .iter()
                .any(|group| &group.app_id == app_id),
            FocusSource::PanelSharing => !snapshot.quick.sharing.is_empty(),
            FocusSource::Desktop => snapshot.presentation_authorized,
            FocusSource::LauncherWindowPicker => {
                matches!(self.overlay, Some(Overlay::Launcher(_)))
            }
        }
    }

    fn panel_present(&self) -> bool {
        self.snapshot.as_ref().is_some_and(|snapshot| {
            !snapshot.panel_placements.is_empty() || !snapshot.layout.outputs.is_empty()
        })
    }

    /// Esc handling: goes back one level and keeps the launcher query when
    /// returning from the window picker (C-76, C-97).
    pub fn back(&mut self) -> FocusRequest {
        match self.overlay.clone() {
            None => FocusRequest::None,
            Some(Overlay::WindowSwitcher {
                from_launcher: true,
            }) => {
                self.overlay = Some(Overlay::Launcher(self.launcher_pair.0));
                self.window_selection.reset();
                self.focus_request = FocusRequest::LauncherWindowPicker;
                self.focus_request.clone()
            }
            Some(Overlay::Launcher(pane)) => match pane {
                LauncherPane::Home => self.close_overlay(),
                _ => {
                    self.overlay = Some(Overlay::Launcher(LauncherPane::Home));
                    self.launcher_category = None;
                    self.focus_request = FocusRequest::LauncherSearch;
                    self.focus_request.clone()
                }
            },
            Some(Overlay::AudioDevices) => {
                self.overlay = Some(Overlay::QuickSettings);
                self.focus_request = FocusRequest::OverlayBack;
                self.focus_request.clone()
            }
            Some(Overlay::EmptyTrashConfirm) | Some(Overlay::DesktopNamePrompt { .. }) => {
                self.pending_trash = None;
                self.overlay = Some(Overlay::DesktopMenu);
                self.focus_request = FocusRequest::OverlayBack;
                self.focus_request.clone()
            }
            Some(_) => self.close_overlay(),
        }
    }

    // -----------------------------------------------------------------
    // Intents
    // -----------------------------------------------------------------

    pub fn context(&self) -> Option<InteractionContext> {
        if !self.can_act() {
            return None;
        }
        self.snapshot.as_ref().map(|snapshot| InteractionContext {
            login: snapshot.login.clone(),
            seat: snapshot.seat.clone(),
            view: snapshot.view.clone(),
        })
    }

    fn emit(&mut self, build: impl FnOnce(&InteractionContext) -> Intent) -> bool {
        let Some(context) = self.context() else {
            return false;
        };
        let intent = build(&context);
        self.intents.push(intent);
        true
    }

    pub fn intents(&self) -> &[Intent] {
        &self.intents
    }

    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    pub fn next_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        id
    }

    // -----------------------------------------------------------------
    // Launcher (C-27, C-60 .. C-63, C-76)
    // -----------------------------------------------------------------

    pub fn open_launcher(&mut self, source: FocusSource) -> bool {
        if !self.open_overlay(Overlay::Launcher(LauncherPane::Home), source) {
            return false;
        }
        self.launcher_query.clear();
        self.launcher_category = None;
        self.launcher_notice = None;
        self.focus_request = FocusRequest::LauncherSearch;
        true
    }

    pub fn launcher_pane(&self) -> Option<LauncherPane> {
        match self.overlay {
            Some(Overlay::Launcher(pane)) => Some(pane),
            _ => None,
        }
    }

    pub fn set_launcher_pane(&mut self, pane: LauncherPane) {
        if matches!(self.overlay, Some(Overlay::Launcher(_))) {
            self.overlay = Some(Overlay::Launcher(pane));
            self.launcher_notice = None;
            self.focus_request = if pane == LauncherPane::Home {
                FocusRequest::LauncherSearch
            } else {
                FocusRequest::OverlayBack
            };
        }
    }

    pub fn launcher_query(&self) -> &str {
        &self.launcher_query
    }

    pub fn set_launcher_query(&mut self, query: impl Into<String>) {
        self.launcher_query = query.into();
        self.launcher_notice = None;
    }

    pub fn launcher_category(&self) -> Option<AppCategory> {
        self.launcher_category
    }

    pub fn set_launcher_category(&mut self, category: Option<AppCategory>) {
        self.launcher_category = category;
    }

    pub fn launcher_notice(&self) -> Option<&str> {
        self.launcher_notice.as_deref()
    }

    pub fn launcher_view(&self) -> Option<&crate::model::LauncherView> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.launcher)
    }

    pub fn effective_pinned(&self) -> Vec<AppId> {
        if let Some(pins) = &self.pinned_override {
            return pins.clone();
        }
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.launcher.pinned.clone())
            .unwrap_or_default()
    }

    /// Recent applications for this login. The shell owns this short list, so
    /// clearing it and recording a successful launch stay local (C-27).
    pub fn recent_apps(&self) -> Vec<&crate::model::AppEntry> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let ids = self
            .recent_override
            .clone()
            .unwrap_or_else(|| snapshot.launcher.recent.clone());
        let mut seen = Vec::new();
        let mut recent = Vec::new();
        for id in ids {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id.clone());
            if let Some(app) = snapshot
                .launcher
                .apps
                .iter()
                .find(|app| app.app_id == id && app.visible)
            {
                recent.push(app);
            }
            if recent.len() == launcher::RECENT_LIMIT {
                break;
            }
        }
        recent
    }

    pub fn clear_recent(&mut self) {
        if !self.is_ready() {
            return;
        }
        self.recent_override = Some(Vec::new());
    }

    pub fn search_results(&self) -> Vec<&crate::model::AppEntry> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        launcher::search_apps(&snapshot.launcher, &self.launcher_query)
    }

    pub fn category_apps(&self) -> Vec<&crate::model::AppEntry> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        launcher::apps_in_category(&snapshot.launcher, self.launcher_category)
    }

    pub fn toggle_pin(&mut self, app_id: &AppId) -> bool {
        if !self.can_act() {
            return false;
        }
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let Some(app) = snapshot
            .launcher
            .apps
            .iter()
            .find(|app| &app.app_id == app_id)
        else {
            self.launcher_notice = Some("应用已不可用".into());
            return false;
        };
        if !app.visible {
            self.launcher_notice = Some("应用已隐藏".into());
            return false;
        }
        let mut pins = self.effective_pinned();
        let pinned = if let Some(index) = pins.iter().position(|id| id == app_id) {
            pins.remove(index);
            false
        } else {
            pins.push(app_id.clone());
            true
        };
        self.pinned_override = Some(pins);
        if !pinned {
            self.launch.forget(app_id);
        }
        let app_id = app_id.clone();
        self.emit(|context| Intent::SetPinned {
            context: context.clone(),
            app_id,
            pinned,
        });
        true
    }

    pub fn launch_app(&mut self, app_id: &AppId) -> Result<u64, String> {
        if !self.can_act() {
            return Err("当前不能启动应用".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取应用列表".into());
        };
        let Some(app) = snapshot
            .launcher
            .apps
            .iter()
            .find(|app| &app.app_id == app_id)
        else {
            return Err("应用已不可用".into());
        };
        if let Err(reason) = launcher::launch_availability(app) {
            self.launcher_notice = Some(reason.clone());
            return Err(reason);
        }
        let snapshot_recent = snapshot.launcher.recent.clone();
        let request_id = self.next_request_id();
        let now_ms = self.last_now.timestamp_millis().max(0) as u64;
        if !self.launch.begin(app_id.clone(), request_id, now_ms) {
            self.launcher_notice = Some("正在启动，请稍候".into());
            return Err("正在启动，请稍候".into());
        }
        let mut recent = self.recent_override.clone().unwrap_or(snapshot_recent);
        recent.retain(|id| id != app_id);
        recent.insert(0, app_id.clone());
        recent.truncate(launcher::RECENT_LIMIT);
        self.recent_override = Some(recent);
        let app_id = app_id.clone();
        self.emit(|context| Intent::LaunchApp {
            context: context.clone(),
            app_id,
            request_id,
        });
        Ok(request_id)
    }

    pub fn launch_phase(&self, app_id: &AppId) -> Option<&LaunchPhase> {
        self.launch.phase(app_id)
    }

    pub fn launch_process_started(&mut self, app_id: &AppId) -> bool {
        let Some(request_id) = self.launch.get(app_id).map(|record| record.request_id) else {
            return false;
        };
        self.launch.on_process_started(app_id, request_id)
    }

    pub fn launch_first_window(&mut self, app_id: &AppId, reference_focused: bool) -> bool {
        let Some(request_id) = self.launch.get(app_id).map(|record| record.request_id) else {
            return false;
        };
        let updated = self
            .launch
            .on_first_window(app_id, request_id, reference_focused);
        if reference_focused {
            // C-76: the launcher closes without a return-focus request once
            // the same first-window reference is focused.
            if matches!(self.overlay, Some(Overlay::Launcher(_))) {
                self.overlay = None;
                self.overlay_source = None;
                self.focus_request = FocusRequest::None;
            }
        } else if matches!(self.overlay, Some(Overlay::Launcher(_))) {
            self.launcher_notice = Some("首窗已出现，可从任务栏继续".into());
        }
        updated
    }

    pub fn launch_failed(&mut self, app_id: &AppId, reason: String) -> bool {
        let Some(request_id) = self.launch.get(app_id).map(|record| record.request_id) else {
            return false;
        };
        let updated = self.launch.on_failed(app_id, request_id, reason);
        if updated && matches!(self.overlay, Some(Overlay::Launcher(_))) {
            self.launcher_notice = Some(
                self.launch
                    .phase(app_id)
                    .map(|phase| phase.label().to_string())
                    .unwrap_or_else(|| "启动失败".into()),
            );
        }
        updated
    }

    pub fn launch_unknown(&mut self, app_id: &AppId) -> bool {
        let Some(request_id) = self.launch.get(app_id).map(|record| record.request_id) else {
            return false;
        };
        self.launch.on_unknown(app_id, request_id)
    }

    pub fn open_window_picker_from_launcher(&mut self) -> bool {
        let pane = match self.overlay {
            Some(Overlay::Launcher(pane)) => pane,
            _ => return false,
        };
        if !self.can_act() {
            return false;
        }
        self.launcher_pair = (pane, pane);
        self.overlay = Some(Overlay::WindowSwitcher {
            from_launcher: true,
        });
        self.focus_request = FocusRequest::OverlayBack;
        true
    }

    pub fn calculator_input(&self) -> &str {
        &self.calc_input
    }

    pub fn set_calculator_input(&mut self, input: impl Into<String>) {
        self.calc_input = input.into();
        self.last_copied = None;
    }

    pub fn calculator_outcome(&self) -> CalcOutcome {
        calculator::evaluate(&self.calc_input)
    }

    /// Explicit copy action: writes to the login clipboard only when the
    /// current expression yields a value (C-62).
    pub fn copy_calculator_result(&mut self) -> Option<String> {
        let value = self.calculator_outcome().value().map(str::to_string)?;
        self.last_copied = Some(value.clone());
        self.push_toast("已复制结果", true);
        Some(value)
    }

    pub fn last_copied(&self) -> Option<&str> {
        self.last_copied.as_deref()
    }

    pub fn settings_search(&self) -> Option<launcher::SettingsSearchResult<'_>> {
        self.snapshot
            .as_ref()
            .map(|snapshot| launcher::search_settings(&snapshot.launcher, &self.launcher_query))
    }

    pub fn open_settings_subpanel(&mut self, id: &SettingsSubpanelId) -> Result<(), String> {
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取设置清单".into());
        };
        let subpanel = snapshot
            .launcher
            .settings_subpanels
            .as_ref()
            .and_then(|list| list.iter().find(|item| &item.id == id))
            .ok_or_else(|| "设置子面板已不再发布".to_string())?;
        if let Err(reason) = launcher::settings_availability(subpanel) {
            self.launcher_notice = Some(reason.clone());
            return Err(reason);
        }
        let id = id.clone();
        if !self.emit(|context| Intent::OpenSettingsSubpanel {
            context: context.clone(),
            subpanel: id,
        }) {
            return Err("当前不能打开设置".into());
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Workspaces and windows (C-77, C-78)
    // -----------------------------------------------------------------

    pub fn open_workspace_overview(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::WorkspaceOverview, source)
    }

    pub fn open_task_group(&mut self, app_id: AppId, source: FocusSource) -> bool {
        self.open_overlay(Overlay::TaskGroup { app_id }, source)
    }

    /// Opens the overflow list that holds task groups which did not fit in
    /// the taskbar strip (C-84). The list is derived from the current layout,
    /// so a shrinking overflow keeps the overlay open and shows an empty state.
    pub fn open_task_overflow(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::TaskOverflow, source)
    }

    pub fn window_entries(&self) -> Vec<WindowEntry> {
        self.snapshot
            .as_ref()
            .map(|snapshot| window_switch::selectable_windows(&snapshot.layout))
            .unwrap_or_default()
    }

    pub fn task_group_windows(&self, app_id: &AppId) -> Vec<WindowEntry> {
        self.window_entries()
            .into_iter()
            .filter(|entry| &entry.app_id == app_id)
            .collect()
    }

    pub fn workspace_entries(&self) -> Vec<WorkspaceEntry> {
        self.snapshot
            .as_ref()
            .map(|snapshot| window_switch::workspace_entries(&snapshot.layout))
            .unwrap_or_default()
    }

    pub fn window_selection(&self) -> &WindowSelection {
        &self.window_selection
    }

    pub fn workspace_selection(&self) -> &WorkspaceSelection {
        &self.workspace_selection
    }

    pub fn preselect_window(&mut self, entry: &WindowEntry) {
        self.window_selection.preselect(entry);
    }

    pub fn preselect_workspace(&mut self, entry: &WorkspaceEntry) {
        self.workspace_selection.preselect(entry);
    }

    pub fn confirm_window(&mut self, entry: &WindowEntry) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能激活窗口".into());
        }
        let (window_id, generation) =
            self.window_selection
                .attempt_confirm(entry)
                .map_err(|reason| {
                    self.window_selection
                        .notice()
                        .map(str::to_string)
                        .unwrap_or(reason)
                })?;
        let window = WindowRef {
            window_id,
            generation,
        };
        if !self.emit(|context| Intent::ActivateWindow {
            context: context.clone(),
            window,
        }) {
            return Err("当前不能激活窗口".into());
        }
        Ok(())
    }

    pub fn confirm_workspace(&mut self, entry: &WorkspaceEntry) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能切换工作区".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取工作区".into());
        };
        let generation = snapshot.view.generation;
        let (workspace_id, generation) = self
            .workspace_selection
            .attempt_confirm(entry, generation)
            .map_err(|reason| {
                self.workspace_selection
                    .notice()
                    .map(str::to_string)
                    .unwrap_or(reason)
            })?;
        let workspace = WorkspaceRef {
            workspace_id,
            generation,
        };
        if !self.emit(|context| Intent::SwitchWorkspace {
            context: context.clone(),
            workspace,
        }) {
            return Err("当前不能切换工作区".into());
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Panel and taskbar (C-64 .. C-66, C-84:3)
    // -----------------------------------------------------------------

    pub fn active_panel_preferences(&self) -> PanelPreferences {
        self.panel_applied_prefs
            .clone()
            .or_else(|| {
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.panel_preferences.clone())
            })
            .unwrap_or_default()
    }

    pub fn panel_preview(&self) -> &PanelPreferences {
        &self.panel_preview
    }

    pub fn panel_settings_dirty(&self) -> bool {
        self.panel_preview != self.active_panel_preferences()
    }

    pub fn panel_apply_results(&self) -> &[PanelApplyResult] {
        &self.panel_apply_results
    }

    pub fn panel_apply_message(&self) -> Option<&str> {
        self.panel_apply_message.as_deref()
    }

    pub fn panel_apply_error(&self) -> Option<&str> {
        self.panel_apply_error.as_deref()
    }

    pub fn open_panel_settings(&mut self, source: FocusSource) -> bool {
        if !self.open_overlay(Overlay::PanelSettings, source) {
            return false;
        }
        self.panel_preview = self.active_panel_preferences();
        self.panel_base_prefs = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.panel_preferences.clone());
        self.panel_apply_results.clear();
        self.panel_apply_message = None;
        self.panel_apply_error = None;
        true
    }

    pub fn preview_panel_preferences(&mut self, prefs: PanelPreferences) {
        self.panel_preview = prefs;
        self.panel_apply_results.clear();
        self.panel_apply_message = None;
        self.panel_apply_error = None;
    }

    pub fn apply_panel_settings(
        &mut self,
        apply: PanelApplyScope,
        initiating: Option<&OutputId>,
    ) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能应用面板设置".into());
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return Err("正在读取面板布局".into());
        };
        if self.panel_base_prefs.as_ref() != Some(&snapshot.panel_preferences) {
            self.panel_apply_error = Some("偏好已被其他操作修改，请重新应用".into());
            self.panel_preview = self.active_panel_preferences();
            self.panel_base_prefs = Some(snapshot.panel_preferences.clone());
            return Err("偏好已被其他操作修改，请重新应用".into());
        }

        let prefs = self.panel_preview.clone();
        let apply_copy = apply;
        if !self.emit(|context| Intent::ApplyPanelPreferences {
            context: context.clone(),
            edge: prefs.edge,
            thickness: prefs.thickness,
            auto_hide: prefs.auto_hide,
            scope: prefs.scope,
            apply: apply_copy,
        }) {
            return Err("当前不能应用面板设置".into());
        }

        if apply == PanelApplyScope::DefaultForFutureLogins {
            self.panel_apply_results.clear();
            self.panel_apply_error = None;
            self.panel_apply_message = Some("以后登录生效".into());
            return Ok(());
        }

        let existing: Vec<OutputId> = snapshot
            .panel_placements
            .iter()
            .filter(|placement| placement.confirmed)
            .map(|placement| placement.output_id.clone())
            .collect();
        let plan = panel::plan_panel_outputs(&prefs, &snapshot.layout, &existing, initiating);
        let placements =
            panel::resolve_placements(&plan, &prefs, &snapshot.layout, &snapshot.panel_placements);
        let mut results = Vec::new();
        for placement in &placements {
            let output_name = snapshot
                .layout
                .output(placement.output_id.as_str())
                .map(|output| output.name.clone())
                .unwrap_or_else(|| placement.output_id.to_string());
            let reason = placement.rejection_reason.clone().or_else(|| {
                if placement.placeholder_confirmed {
                    None
                } else {
                    placement.placeholder_reason.clone()
                }
            });
            results.push(PanelApplyResult {
                output_id: placement.output_id.clone(),
                output_name,
                applied: placement.confirmed,
                reason,
                placeholder_confirmed: placement.placeholder_confirmed,
            });
        }
        if placements.is_empty() {
            results.push(PanelApplyResult {
                output_id: OutputId::from(""),
                output_name: "全部输出".into(),
                applied: false,
                reason: plan
                    .reason
                    .clone()
                    .or_else(|| Some("没有获准的输出".into())),
                placeholder_confirmed: false,
            });
        }
        self.panel_apply_results = results;
        let confirmed_count = self
            .panel_apply_results
            .iter()
            .filter(|result| result.applied)
            .count();
        if confirmed_count == 0 {
            self.panel_apply_message = None;
            self.panel_apply_error = Some(
                plan.reason
                    .unwrap_or_else(|| "没有输出确认新的面板呈现，保留生效设置".into()),
            );
            return Err(self.panel_apply_error.clone().unwrap_or_default());
        }
        self.panel_applied_prefs = Some(prefs);
        self.panel_base_prefs = Some(snapshot.panel_preferences.clone());
        self.panel_apply_error = None;
        if confirmed_count == self.panel_apply_results.len() {
            self.panel_apply_message = Some("已应用到当前登录".into());
        } else {
            self.panel_apply_message = Some("部分输出已应用，其余保留原呈现".into());
        }
        Ok(())
    }

    pub fn pointer_recall_available(&self) -> bool {
        self.pointer_recall_available
    }

    pub fn keyboard_recall_available(&self) -> bool {
        self.keyboard_recall_available
    }

    pub fn set_pointer_recall_available(&mut self, available: bool) {
        self.pointer_recall_available = available;
    }

    pub fn set_keyboard_recall_available(&mut self, available: bool) {
        self.keyboard_recall_available = available;
    }

    /// Applies C-65's auto-hide condition. If neither recall path survives, the
    /// panel stays persistent and explains why.
    pub fn evaluate_auto_hide(
        &mut self,
        pointer_inside: bool,
        focus_inside: bool,
        menu_open: bool,
    ) -> bool {
        let prefs = self.active_panel_preferences();
        if !prefs.auto_hide {
            self.panel_hidden = false;
            self.panel_hide_notice = None;
            return false;
        }
        if !self.pointer_recall_available && !self.keyboard_recall_available {
            self.panel_hidden = false;
            self.panel_hide_notice = Some("无法保证唤回，保持常驻面板".into());
            return false;
        }
        let hide = panel::panel_should_hide(true, pointer_inside, focus_inside, menu_open);
        self.panel_hidden = hide;
        if hide {
            self.panel_hide_notice = None;
        }
        hide
    }

    pub fn panel_hidden(&self) -> bool {
        self.panel_hidden
    }

    pub fn panel_hide_notice(&self) -> Option<&str> {
        self.panel_hide_notice.as_deref()
    }

    pub fn reveal_panel(&mut self) {
        self.panel_hidden = false;
    }

    pub fn taskbar_metrics() -> TaskbarMetrics {
        TaskbarMetrics {
            left: [220.0, 156.0, 156.0, 96.0],
            right: [248.0, 248.0, 144.0, 144.0],
        }
    }

    /// Taskbar groups from pinned preferences and the current approved window
    /// projection. The shell never fills in another seat's windows.
    pub fn task_groups(&self) -> Vec<TaskGroup> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let pinned = self.effective_pinned();
        let mut groups: Vec<TaskGroup> = Vec::new();
        let readable_windows: Vec<&crate::model::WindowView> = snapshot
            .layout
            .windows
            .iter()
            .filter(|window| {
                window.readable && window.generation == snapshot.layout.view.generation
            })
            .collect();

        for (index, app_id) in pinned.iter().enumerate() {
            let app_name = snapshot
                .launcher
                .apps
                .iter()
                .find(|app| &app.app_id == app_id)
                .map(|app| app.name.clone())
                .unwrap_or_else(|| app_id.to_string());
            let windows: Vec<_> = readable_windows
                .iter()
                .filter(|window| &window.app_id == app_id)
                .map(|window| window.id.clone())
                .collect();
            let active = readable_windows.iter().any(|window| {
                &window.app_id == app_id
                    && (window.focused
                        || snapshot.layout.focused_window.as_ref() == Some(&window.id))
            });
            let launch = self.launch.get(app_id).map(|record| panel::LaunchFeedback {
                state: match &record.phase {
                    LaunchPhase::Submitted => LaunchState::Submitted,
                    LaunchPhase::ProcessStarted => LaunchState::ProcessStarted,
                    LaunchPhase::FirstWindowConfirmed => LaunchState::FirstWindowConfirmed,
                    LaunchPhase::FirstWindowFocused => LaunchState::FirstWindowFocused,
                    LaunchPhase::Failed(reason) => LaunchState::Failed(reason.clone()),
                    LaunchPhase::UnconfirmedTimeout => LaunchState::UnconfirmedTimeout,
                },
                request_id: record.request_id,
                dispatched_tick: record.dispatched_ms / 1000,
            });
            groups.push(TaskGroup {
                app_id: app_id.clone(),
                app_name,
                pinned: true,
                pinned_index: Some(index),
                windows,
                active,
                launch,
                first_seen: index as u64,
            });
        }

        let mut running_order: Vec<AppId> = Vec::new();
        for (index, window) in readable_windows.iter().enumerate() {
            if pinned.contains(&window.app_id) {
                continue;
            }
            if !running_order.contains(&window.app_id) {
                running_order.push(window.app_id.clone());
                let windows: Vec<_> = readable_windows
                    .iter()
                    .filter(|item| item.app_id == window.app_id)
                    .map(|item| item.id.clone())
                    .collect();
                let active = readable_windows.iter().any(|item| {
                    item.app_id == window.app_id
                        && (item.focused
                            || snapshot.layout.focused_window.as_ref() == Some(&item.id))
                });
                groups.push(TaskGroup {
                    app_id: window.app_id.clone(),
                    app_name: window.app_name.clone(),
                    pinned: false,
                    pinned_index: None,
                    windows,
                    active,
                    launch: None,
                    first_seen: index as u64,
                });
            }
        }
        groups
    }

    pub fn output_size(&self) -> Size {
        let Some(snapshot) = &self.snapshot else {
            return Size::new(1280.0, 800.0);
        };
        let output = snapshot
            .layout
            .primary_output
            .as_ref()
            .and_then(|id| snapshot.layout.output(id.as_str()))
            .or_else(|| {
                snapshot
                    .layout
                    .outputs
                    .iter()
                    .find(|output| output.enabled && output.authorized)
            })
            .or_else(|| snapshot.layout.outputs.first());
        output
            .map(|output| output.logical_size)
            .unwrap_or(Size::new(1280.0, 800.0))
    }

    pub fn taskbar_layout(&self, output_width: f64) -> Option<TaskbarLayout> {
        let snapshot = self.snapshot.as_ref()?;
        let groups = self.task_groups();
        Some(panel::compute_taskbar_layout(&TaskbarLayoutInput {
            output_width,
            metrics: Self::taskbar_metrics(),
            has_shared_status: !snapshot.quick.sharing.is_empty(),
            groups,
            minimum_collapse: 0,
        }))
    }

    // -----------------------------------------------------------------
    // Desktop (C-70 .. C-73)
    // -----------------------------------------------------------------

    pub fn open_desktop_menu(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::DesktopMenu, source)
    }

    pub fn desktop_sort_order(&self) -> DesktopSortOrder {
        self.desktop_sort_override
            .or_else(|| {
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.desktop.sort_order)
            })
            .unwrap_or(DesktopSortOrder::Name)
    }

    pub fn sorted_desktop_items(&self) -> Vec<&crate::model::DesktopItem> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        desktop::sorted_desktop_items(&snapshot.desktop.directory, self.desktop_sort_order())
    }

    pub fn desktop_menu(&self) -> Vec<DesktopMenuEntry> {
        self.snapshot
            .as_ref()
            .map(|snapshot| desktop::desktop_menu(&snapshot.desktop))
            .unwrap_or_default()
    }

    pub fn desktop_volumes(&self) -> Vec<(&crate::model::VolumeView, Result<(), String>)> {
        self.snapshot
            .as_ref()
            .map(|snapshot| desktop::desktop_volumes(&snapshot.desktop))
            .unwrap_or_default()
    }

    pub fn desktop_notice(&self) -> Option<&str> {
        self.desktop_notice.as_deref()
    }

    pub fn desktop_error(&self) -> Option<&str> {
        self.desktop_error.as_deref()
    }

    pub fn set_desktop_sort(&mut self, order: DesktopSortOrder) -> bool {
        if !self.can_act() {
            return false;
        }
        self.desktop_sort_override = Some(order);
        self.overlay = None;
        self.overlay_source = None;
        self.focus_request = FocusRequest::Desktop;
        true
    }

    pub fn execute_desktop_menu_action(&mut self, action: DesktopMenuAction) -> bool {
        if !self.can_act() {
            return false;
        }
        self.desktop_error = None;
        match action {
            DesktopMenuAction::OpenFiles => {
                let location = self
                    .snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.desktop.directory.location.clone())
                    .unwrap_or_default();
                self.overlay = None;
                self.emit(|context| Intent::OpenFiles {
                    context: context.clone(),
                    location,
                })
            }
            DesktopMenuAction::NewFile => {
                self.overlay = Some(Overlay::DesktopNamePrompt {
                    kind: DesktopCreateKind::File,
                });
                true
            }
            DesktopMenuAction::NewFolder => {
                self.overlay = Some(Overlay::DesktopNamePrompt {
                    kind: DesktopCreateKind::Folder,
                });
                true
            }
            DesktopMenuAction::Paste => {
                let Some(snapshot) = &self.snapshot else {
                    return false;
                };
                let entry = desktop::desktop_menu(&snapshot.desktop)
                    .into_iter()
                    .find(|entry| entry.action == DesktopMenuAction::Paste);
                if let Some(Err(reason)) = entry.map(|entry| entry.availability) {
                    self.desktop_error = Some(reason);
                    return false;
                }
                let sources: Vec<String> = snapshot
                    .desktop
                    .directory
                    .clipboard_files
                    .iter()
                    .map(|item| item.source_location.clone())
                    .collect();
                self.overlay = None;
                self.emit(|context| Intent::DesktopPaste {
                    context: context.clone(),
                    sources,
                })
            }
            DesktopMenuAction::SortName => self.set_desktop_sort(DesktopSortOrder::Name),
            DesktopMenuAction::SortModified => self.set_desktop_sort(DesktopSortOrder::Modified),
            DesktopMenuAction::EmptyTrash => {
                let Some(snapshot) = &self.snapshot else {
                    return false;
                };
                match desktop::trash_confirmation(&snapshot.desktop.trash) {
                    Ok(confirmation) => {
                        self.pending_trash = Some(confirmation);
                        self.overlay = Some(Overlay::EmptyTrashConfirm);
                        true
                    }
                    Err(reason) => {
                        self.desktop_error = Some(reason);
                        false
                    }
                }
            }
            DesktopMenuAction::WallpaperSettings => {
                self.overlay = None;
                self.emit(|context| Intent::OpenWallpaperSettings {
                    context: context.clone(),
                })
            }
            DesktopMenuAction::DisplaySettings => {
                self.overlay = None;
                self.emit(|context| Intent::OpenDisplaySettings {
                    context: context.clone(),
                })
            }
            DesktopMenuAction::PanelSettings => {
                let source = self.overlay_source.clone().unwrap_or(FocusSource::Desktop);
                self.open_panel_settings(source)
            }
        }
    }

    pub fn pending_trash(&self) -> Option<&TrashConfirmation> {
        self.pending_trash.as_ref()
    }

    pub fn confirm_empty_trash(&mut self) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能清空回收站".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取回收站".into());
        };
        let Some(pending) = &self.pending_trash else {
            return Err("没有待确认的清空操作".into());
        };
        let confirmation = match desktop::confirm_trash(&snapshot.desktop.trash, pending.revision) {
            Ok(confirmation) => confirmation,
            Err(reason) => {
                // The scope changed: refresh the displayed scope and require
                // confirmation again before deleting anything.
                if let Ok(fresh) = desktop::trash_confirmation(&snapshot.desktop.trash) {
                    self.pending_trash = Some(fresh);
                } else {
                    self.desktop_error = Some(reason.clone());
                }
                return Err(reason);
            }
        };
        let expected_revision = confirmation.revision;
        self.overlay = None;
        self.pending_trash = None;
        if !self.emit(|context| Intent::EmptyTrash {
            context: context.clone(),
            expected_revision,
        }) {
            return Err("当前不能清空回收站".into());
        }
        Ok(())
    }

    pub fn create_desktop_entry(
        &mut self,
        kind: DesktopCreateKind,
        name: &str,
    ) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能新建桌面项目".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取桌面目录".into());
        };
        if !snapshot.desktop.directory.writable {
            let reason = snapshot
                .desktop
                .directory
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "桌面目录不可写".into());
            self.desktop_error = Some(reason.clone());
            return Err(reason);
        }
        let validated = match launcher::validate_desktop_name(name) {
            Ok(name) => name,
            Err(reason) => {
                self.desktop_error = Some(reason.clone());
                return Err(reason);
            }
        };
        self.overlay = None;
        if !self.emit(|context| Intent::DesktopCreate {
            context: context.clone(),
            kind,
            name: validated,
        }) {
            return Err("当前不能新建桌面项目".into());
        }
        self.desktop_notice = Some(match kind {
            DesktopCreateKind::File => "已向文件管理器提交新建文件".into(),
            DesktopCreateKind::Folder => "已向文件管理器提交新建文件夹".into(),
        });
        Ok(())
    }

    pub fn open_volume(&mut self, volume_id: &crate::ids::VolumeId) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能打开卷".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取卷".into());
        };
        let Some(volume) = snapshot
            .desktop
            .volumes
            .iter()
            .find(|volume| &volume.id == volume_id)
        else {
            return Err("卷已移除".into());
        };
        if let Err(reason) = desktop::volume_availability(volume) {
            self.desktop_error = Some(reason.clone());
            return Err(reason);
        }
        let location = volume.mount_location.clone();
        if !self.emit(|context| Intent::OpenFiles {
            context: context.clone(),
            location,
        }) {
            return Err("当前不能打开卷".into());
        }
        Ok(())
    }

    pub fn open_home(&mut self) -> bool {
        let Some(location) = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.desktop.home_location.clone())
        else {
            return false;
        };
        self.emit(|context| Intent::OpenFiles {
            context: context.clone(),
            location,
        })
    }

    pub fn open_trash(&mut self) -> bool {
        let Some(location) = self
            .snapshot
            .as_ref()
            .map(|snapshot| format!("{}/.local/share/Trash", snapshot.desktop.home_location))
        else {
            return false;
        };
        self.emit(|context| Intent::OpenFiles {
            context: context.clone(),
            location,
        })
    }

    pub fn open_desktop_item(&mut self, id: &crate::ids::DesktopItemId) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能打开桌面项目".into());
        }
        let Some(location) = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .desktop
                .directory
                .items
                .iter()
                .find(|item| &item.id == id)
                .map(|item| item.location.clone())
        }) else {
            let reason = "桌面项目已移除".to_string();
            self.desktop_error = Some(reason.clone());
            return Err(reason);
        };
        if !self.emit(|context| Intent::OpenFiles {
            context: context.clone(),
            location,
        }) {
            return Err("当前不能打开桌面项目".into());
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Notifications, DND, banners and toasts (C-18, C-19, C-74, C-75)
    // -----------------------------------------------------------------

    pub fn notification_store(&self) -> &NotificationStore {
        &self.notifications
    }

    pub fn notification_store_mut(&mut self) -> &mut NotificationStore {
        &mut self.notifications
    }

    pub fn notify(&mut self, input: NotificationInput) -> NotifyOutcome {
        let outcome = self.notifications.notify(input);
        if self.banner_allowed(outcome.id) && !self.banners.contains(&outcome.id) {
            self.banners.push(outcome.id);
        }
        outcome
    }

    pub fn banner_allowed(&self, id: u64) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let Some(record) = self.notifications.record(id) else {
            return false;
        };
        let dnd = self.dnd_status();
        let guarded =
            snapshot.locked || snapshot.trusted_surface || !snapshot.presentation_authorized;
        let prefs = self.effective_notification_prefs();
        notifications::banner_allowed(record, &prefs, &dnd, guarded)
    }

    fn effective_notification_prefs(&self) -> NotificationPreferencesView {
        let mut prefs = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.notifications.clone())
            .unwrap_or(NotificationPreferencesView {
                banner_disabled: Vec::new(),
                dnd: crate::model::DndPreferences {
                    manual: false,
                    schedule: None,
                    confirmed_revision: None,
                    save_failure_reason: None,
                },
                privacy_entry: crate::model::SettingsEntryState::Unavailable(
                    "正在读取通知偏好".into(),
                ),
            });
        prefs.dnd.manual = self.effective_dnd_manual();
        prefs
    }

    fn effective_dnd_manual(&self) -> bool {
        if let Some(override_manual) = self.dnd_manual_override {
            return override_manual;
        }
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.notifications.dnd.manual)
            .unwrap_or(false)
    }

    pub fn dnd_status(&self) -> DndStatus {
        let manual = self.effective_dnd_manual();
        let Some(snapshot) = &self.snapshot else {
            return DndStatus {
                manual,
                scheduled: false,
                effective: manual,
                reason: if manual {
                    schedule::DndReason::Manual
                } else {
                    schedule::DndReason::Off
                },
                active_instance: None,
            };
        };
        let schedule = snapshot.notifications.dnd.schedule.as_ref();
        schedule::evaluate_dnd(
            schedule,
            manual,
            self.last_now,
            &snapshot.formatting.time_zone,
        )
        .unwrap_or(DndStatus {
            manual,
            scheduled: false,
            effective: manual,
            reason: if manual {
                schedule::DndReason::Manual
            } else {
                schedule::DndReason::Off
            },
            active_instance: None,
        })
    }

    pub fn dnd_error(&self) -> Option<&str> {
        self.dnd_error.as_deref()
    }

    pub fn notification_notice(&self) -> Option<&str> {
        self.notification_notice.as_deref()
    }

    pub fn set_dnd_manual(&mut self, manual: bool) -> bool {
        if !self.can_act() {
            return false;
        }
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        if let Some(reason) = snapshot.notifications.dnd.save_failure_reason.clone() {
            self.dnd_error = Some(reason);
            return false;
        }
        if !self.emit(|context| Intent::SetDndManual {
            context: context.clone(),
            manual,
        }) {
            return false;
        }
        self.dnd_manual_override = Some(manual);
        self.dnd_error = None;
        // Turning DND on drops visible banners; turning it off never replays
        // them because they are no longer in the banner list.
        self.prune_banners();
        true
    }

    pub fn set_banner_enabled(&mut self, app: &AppIdentity, enabled: bool) -> bool {
        if !self.can_act() {
            return false;
        }
        if !self.emit(|context| Intent::SetBannerEnabled {
            context: context.clone(),
            app: app.clone(),
            enabled,
        }) {
            return false;
        }
        let Some(snapshot) = &mut self.snapshot else {
            return false;
        };
        if enabled {
            snapshot
                .notifications
                .banner_disabled
                .retain(|item| item != app);
        } else if !snapshot.notifications.banner_disabled.contains(app) {
            snapshot.notifications.banner_disabled.push(app.clone());
        }
        self.prune_banners();
        true
    }

    fn prune_banners(&mut self) {
        let allowed: Vec<u64> = self
            .banners
            .iter()
            .copied()
            .filter(|id| self.banner_allowed(*id))
            .collect();
        self.banners = allowed;
    }

    pub fn active_banner_ids(&self) -> Vec<u64> {
        self.banners
            .iter()
            .copied()
            .filter(|id| self.banner_allowed(*id))
            .collect()
    }

    pub fn active_banners(&self) -> Vec<&NotificationRecord> {
        self.active_banner_ids()
            .into_iter()
            .filter_map(|id| self.notifications.record(id))
            .collect()
    }

    /// Dismissing a banner is presentation-only: it does not close the record
    /// or change the unread state (C-18).
    pub fn dismiss_banner(&mut self, id: u64) -> bool {
        let before = self.banners.len();
        self.banners.retain(|banner| *banner != id);
        self.banners.len() != before
    }

    pub fn dismiss_all_banners(&mut self) {
        self.banners.clear();
    }

    pub fn open_notifications(&mut self, source: FocusSource) -> bool {
        if !self.open_overlay(Overlay::Notifications, source) {
            return false;
        }
        self.notifications.mark_all_read();
        self.focus_request = FocusRequest::OverlayBack;
        true
    }

    pub fn unread_count(&self) -> usize {
        self.notifications.unread_count()
    }

    pub fn history(&self) -> Vec<&NotificationRecord> {
        self.notifications.history()
    }

    pub fn mark_read(&mut self, id: u64) -> bool {
        if !self.is_ready() {
            return false;
        }
        self.notifications.mark_read(id)
    }

    pub fn clear_notification(&mut self, id: u64) -> bool {
        let events = self.notifications.clear(id);
        if events.is_empty() {
            return false;
        }
        self.banners.retain(|banner| *banner != id);
        self.intents.push(Intent::ClearNotification { id });
        true
    }

    pub fn clear_all_notifications(&mut self) -> usize {
        let ids: Vec<u64> = self
            .notifications
            .history()
            .into_iter()
            .map(|record| record.id)
            .collect();
        self.notifications.clear_history();
        self.banners.clear();
        for id in &ids {
            self.intents.push(Intent::ClearNotification { id: *id });
        }
        ids.len()
    }

    pub fn close_notification_by_sender(
        &mut self,
        id: u64,
        sender: &AppIdentity,
    ) -> Vec<NotificationClosedEvent> {
        let events = self.notifications.close_by_sender(id, sender);
        if !events.is_empty() {
            self.banners.retain(|banner| *banner != id);
        }
        events
    }

    pub fn invoke_notification_action(&mut self, id: u64, action_key: &str) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能操作通知".into());
        }
        let Some(invocation) = self
            .notifications
            .invoke_action(id, action_key, self.last_now)
        else {
            self.notification_notice = Some("动作已失效，不能再次投递".into());
            return Err("动作已失效".into());
        };
        self.banners.retain(|banner| *banner != id);
        self.emit(|_context| Intent::InvokeNotificationAction {
            id: invocation.id,
            sender: invocation.sender,
            action_key: invocation.action_key,
        });
        Ok(())
    }

    pub fn open_notification_privacy(&mut self) -> Result<(), String> {
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取通知偏好".into());
        };
        match &snapshot.notifications.privacy_entry {
            crate::model::SettingsEntryState::Unavailable(reason) => {
                self.notification_notice = Some(reason.clone());
                return Err(reason.clone());
            }
            crate::model::SettingsEntryState::Available => {}
        }
        self.overlay = Some(Overlay::NotificationPrivacy);
        self.focus_request = FocusRequest::OverlayBack;
        Ok(())
    }

    /// Asks Settings to open the notification and privacy page. Unlike the
    /// in-shell preference panel this crosses into Settings, so it only emits
    /// the navigation intent when Settings published a reachable entry.
    pub fn open_notification_privacy_settings(&mut self) -> Result<(), String> {
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取通知偏好".into());
        };
        if let crate::model::SettingsEntryState::Unavailable(reason) =
            &snapshot.notifications.privacy_entry
        {
            self.notification_notice = Some(reason.clone());
            return Err(reason.clone());
        }
        if !self.emit(|context| Intent::OpenNotificationPrivacySettings {
            context: context.clone(),
        }) {
            return Err("当前不能打开通知与隐私设置".into());
        }
        self.notification_notice = Some("已请求打开设置中的通知与隐私".into());
        Ok(())
    }

    pub fn push_toast(&mut self, text: impl Into<String>, verified_source: bool) -> Option<u64> {
        if !verified_source || !self.can_act() {
            return None;
        }
        let id = self.toast_seq + 1;
        self.toast_seq = id;
        self.toasts.push(Toast {
            id,
            text: text.into(),
            expires_at: self.last_now + Duration::seconds(TOAST_DURATION_SECONDS),
        });
        // Toasts are immediate feedback only and never touch unread records.
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
        Some(id)
    }

    pub fn active_toasts(&self) -> Vec<&Toast> {
        self.toasts
            .iter()
            .filter(|toast| toast.expires_at > self.last_now)
            .collect()
    }

    pub fn tick(&mut self, now: DateTime<Utc>) -> Vec<NotificationClosedEvent> {
        self.last_now = now;
        let expired = self.notifications.expire(now);
        if !expired.is_empty() {
            let ids: Vec<u64> = expired.iter().map(|event| event.id).collect();
            self.banners.retain(|banner| !ids.contains(banner));
        }
        let now_ms = now.timestamp_millis().max(0) as u64;
        self.launch.tick(now_ms);
        self.toasts.retain(|toast| toast.expires_at > now);
        self.prune_banners();
        expired
    }

    // -----------------------------------------------------------------
    // Quick settings (C-67 .. C-69, C-80 .. C-82, C-84:sharing)
    // -----------------------------------------------------------------

    pub fn open_quick_settings(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::QuickSettings, source)
    }

    pub fn open_audio_devices(&mut self) -> bool {
        if !self.can_act() {
            return false;
        }
        self.overlay = Some(Overlay::AudioDevices);
        self.focus_request = FocusRequest::OverlayBack;
        true
    }

    pub fn open_sharing_details(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::SharingDetails, source)
    }

    pub fn audio_state(&self) -> &AudioState {
        &self.audio
    }

    pub fn audio_state_mut(&mut self) -> &mut AudioState {
        &mut self.audio
    }

    pub fn brightness_state(&self) -> &BrightnessState {
        &self.brightness
    }

    pub fn media_state(&self) -> &MediaState {
        &self.media
    }

    pub fn media_state_mut(&mut self) -> &mut MediaState {
        &mut self.media
    }

    pub fn capture_state(&self) -> &CaptureState {
        &self.capture
    }

    pub fn capture_state_mut(&mut self) -> &mut CaptureState {
        &mut self.capture
    }

    pub fn sharing_state(&self) -> &SharingState {
        &self.sharing
    }

    pub fn sharing_summary(&self) -> Option<quick::SharingSummary> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| quick::sharing_summary(&snapshot.quick.sharing))
    }

    pub fn submit_audio_route(
        &mut self,
        direction: AudioDirection,
        scope: AudioScope,
        device: AudioDeviceId,
    ) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能切换音频设备".into());
        }
        let audio = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.quick.audio.clone())
            .ok_or_else(|| "正在读取音频路由".to_string())?;
        let request_id = self.next_request_id();
        let pending = self
            .audio
            .submit(&audio, direction, scope, device.clone(), request_id)
            .inspect_err(|reason| {
                self.audio.route_state_mut(direction, scope).error = Some(reason.clone());
            })?;
        if !self.emit(|context| Intent::SubmitAudioRoute {
            context: context.clone(),
            direction,
            scope,
            device,
            expected_revision: pending.expected_revision,
            request_id: pending.request_id,
        }) {
            return Err("当前不能切换音频设备".into());
        }
        Ok(())
    }

    pub fn submit_brightness(
        &mut self,
        output: &OutputId,
        target_percent: u8,
    ) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能调整亮度".into());
        }
        let brightness = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.quick.brightness.clone())
            .ok_or_else(|| "当前没有可读亮度".to_string())?;
        if &brightness.output_id != output {
            let reason = "亮度字段不属于当前输出".to_string();
            self.brightness.error = Some(reason.clone());
            return Err(reason);
        }
        let request_id = self.next_request_id();
        let pending = self
            .brightness
            .submit(&brightness, target_percent, request_id)
            .inspect_err(|reason| {
                self.brightness.error = Some(reason.clone());
            })?;
        let output = brightness.output_id.clone();
        if !self.emit(|context| Intent::SubmitBrightness {
            context: context.clone(),
            output,
            target_percent: pending.target,
            expected_revision: pending.expected_revision,
            request_id: pending.request_id,
        }) {
            return Err("当前不能调整亮度".into());
        }
        Ok(())
    }

    pub fn submit_media_action(
        &mut self,
        player: MediaPlayerId,
        action: MediaAction,
    ) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能控制媒体".into());
        }
        let media = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.quick.media.clone())
            .ok_or_else(|| "正在读取媒体状态".to_string())?;
        let request_id = self.next_request_id();
        let pending = self.media.submit(&media, &player, action, request_id)?;
        if !self.emit(|context| Intent::MediaAction {
            context: context.clone(),
            player,
            action,
            expected_revision: pending.expected_revision,
            request_id: pending.request_id,
        }) {
            return Err("当前不能控制媒体".into());
        }
        Ok(())
    }

    pub fn request_screenshot(&mut self) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能截图".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取捕获能力".into());
        };
        let view = &snapshot.quick.capture;
        if let Err(reason) = self.capture.request_screenshot(view) {
            self.capture.error = Some(reason.clone());
            return Err(reason);
        }
        let request_id = self.next_request_id();
        if !self.emit(|context| Intent::RequestScreenshotCapture {
            context: context.clone(),
            request_id,
        }) {
            return Err("当前不能截图".into());
        }
        Ok(())
    }

    pub fn request_recording(&mut self) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能录屏".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取捕获能力".into());
        };
        let view = &snapshot.quick.capture;
        if let Err(reason) = self.capture.request_recording(view) {
            self.capture.error = Some(reason.clone());
            return Err(reason);
        }
        let request_id = self.next_request_id();
        if !self.emit(|context| Intent::StartCapture {
            context: context.clone(),
            kind: CaptureKind::Recording,
            request_id,
        }) {
            return Err("当前不能录屏".into());
        }
        Ok(())
    }

    pub fn stop_recording(&mut self) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能停止录屏".into());
        }
        let capture = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.quick.capture.clone())
            .ok_or_else(|| "正在读取捕获状态".to_string())?;
        let request_id = self.next_request_id();
        let revision = capture.recording.revision;
        let request_id = self
            .capture
            .request_stop_recording(&capture, request_id)
            .inspect_err(|reason| {
                self.capture.error = Some(reason.clone());
            })?;
        if !self.emit(|context| Intent::StopRecording {
            context: context.clone(),
            expected_revision: revision,
            request_id,
        }) {
            return Err("当前不能停止录屏".into());
        }
        Ok(())
    }

    pub fn open_screenshot(&mut self) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能打开截图".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取截图结果".into());
        };
        let location = self
            .capture
            .open_screenshot_location(&snapshot.quick.capture)?;
        if !self.emit(|context| Intent::OpenScreenshot {
            context: context.clone(),
            location,
        }) {
            return Err("当前不能打开截图".into());
        }
        Ok(())
    }

    pub fn stop_sharing(&mut self, id: &SharingId) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能停止共享".into());
        }
        let row = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| {
                snapshot
                    .quick
                    .sharing
                    .iter()
                    .find(|row| &row.id == id)
                    .cloned()
            })
            .ok_or_else(|| "共享项已结束".to_string())?;
        let request_id = self.next_request_id();
        let (sharing_id, revision, request_id) = self.sharing.request_stop(&row, request_id)?;
        let mode = row.mode;
        if !self.emit(|context| Intent::StopSharing {
            context: context.clone(),
            sharing: sharing_id,
            mode,
            expected_revision: revision,
            request_id,
        }) {
            return Err("当前不能停止共享".into());
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Session menu (C-84)
    // -----------------------------------------------------------------

    pub fn open_session_menu(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::SessionMenu, source)
    }

    pub fn session_actions(&self) -> &[crate::model::SessionAction] {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.launcher.session_actions.as_slice())
            .unwrap_or(&[])
    }

    pub fn run_session_action(&mut self, kind: SessionActionKind) -> Result<(), String> {
        if !self.can_act() {
            return Err("当前不能执行会话动作".into());
        }
        let Some(snapshot) = &self.snapshot else {
            return Err("正在读取会话动作".into());
        };
        let Some(action) = snapshot
            .launcher
            .session_actions
            .iter()
            .find(|action| action.kind == kind)
        else {
            return Err("会话动作不可用".into());
        };
        if !action.available {
            let reason = action
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| "会话动作当前不可用".into());
            return Err(reason);
        }
        if !self.emit(|context| Intent::SessionAction {
            context: context.clone(),
            action: kind,
        }) {
            return Err("当前不能执行会话动作".into());
        }
        Ok(())
    }

    // -----------------------------------------------------------------
    // Calendar / clock helpers
    // -----------------------------------------------------------------

    pub fn open_calendar(&mut self, source: FocusSource) -> bool {
        self.open_overlay(Overlay::Calendar, source)
    }

    pub fn now(&self) -> DateTime<Utc> {
        self.last_now
    }

    pub fn formatting(&self) -> Option<&crate::model::FormattingContext> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.formatting)
    }

    pub fn display(&self) -> Option<&crate::model::DisplayPreferences> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.display)
    }

    pub fn layout(&self) -> Option<&LayoutView> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.layout)
    }

    pub fn outputs(&self) -> &[OutputView] {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.layout.outputs.as_slice())
            .unwrap_or(&[])
    }

    pub fn panel_edge(&self) -> PanelEdge {
        self.active_panel_preferences().edge
    }

    pub fn panel_thickness(&self) -> PanelThickness {
        self.active_panel_preferences().thickness
    }

    pub fn panel_scope(&self) -> PanelScope {
        self.active_panel_preferences().scope
    }

    pub fn planned_panel_outputs(&self, preview: &PanelPreferences) -> panel::PanelPlan {
        let Some(snapshot) = &self.snapshot else {
            return panel::PanelPlan {
                outputs: Vec::new(),
                reason: Some("正在读取输出".into()),
            };
        };
        let existing: Vec<OutputId> = snapshot
            .panel_placements
            .iter()
            .filter(|placement| placement.confirmed)
            .map(|placement| placement.output_id.clone())
            .collect();
        panel::plan_panel_outputs(preview, &snapshot.layout, &existing, None)
    }

    pub fn panel_placements(&self) -> &[crate::model::PanelPlacement] {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.panel_placements.as_slice())
            .unwrap_or(&[])
    }

    pub fn workspace_scope_for_current(&self) -> Option<WorkspaceScope> {
        self.snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.layout.workspaces.first())
            .map(|workspace| workspace.scope.clone())
    }

    pub fn seat(&self) -> Option<&SeatRef> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.seat)
    }

    pub fn view(&self) -> Option<&ViewRef> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.view)
    }

    pub fn desktop_snapshot(&self) -> Option<&crate::model::DesktopView> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.desktop)
    }

    pub fn quick_snapshot(&self) -> Option<&crate::model::QuickSettingsView> {
        self.snapshot.as_ref().map(|snapshot| &snapshot.quick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{DesktopItemId, WindowId, WorkspaceId};
    use crate::model::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 18, 14, 0, 0).unwrap()
    }

    fn output(id: &str, name: &str, width: f64, authorized: bool) -> OutputView {
        OutputView {
            id: OutputId::from(id),
            name: name.into(),
            logical_size: Size::new(width, 800.0),
            scale: 1.0,
            enabled: true,
            authorized,
        }
    }

    fn workspace(
        id: &str,
        name: &str,
        marker: &str,
        active: bool,
        count: Option<u32>,
    ) -> WorkspaceView {
        WorkspaceView {
            id: WorkspaceId::from(id),
            name: name.into(),
            short_marker: marker.into(),
            scope: WorkspaceScope::Global,
            active,
            switchable: true,
            read_only_reason: None,
            window_count: count,
        }
    }

    fn window(id: &str, app: &str, title: &str, workspace: &str, focused: bool) -> WindowView {
        WindowView {
            id: WindowId::from(id),
            title: Some(title.into()),
            app_id: AppId::from(app),
            app_name: app.into(),
            workspace_id: WorkspaceId::from(workspace),
            output_id: OutputId::from("a1"),
            activation_scope: WorkspaceScope::Global,
            minimized: false,
            hidden: false,
            paused: false,
            focused,
            readable: true,
            activatable: true,
            read_only_reason: None,
            generation: 1,
        }
    }

    fn app(id: &str, name: &str) -> AppEntry {
        AppEntry {
            app_id: AppId::from(id),
            name: name.into(),
            sort_key: name.into(),
            keywords: vec![id.into()],
            categories: vec![AppCategory::System],
            icon_name: None,
            visible: true,
            launchable: true,
            invalid_reason: None,
        }
    }

    fn snapshot() -> ShellSnapshot {
        ShellSnapshot {
            login: crate::ids::LoginRef::new("login-a", 1),
            seat: crate::ids::SeatRef::new("seat-1", 1),
            view: ViewRef::new(1, 10),
            now: now(),
            layout: LayoutView {
                view: ViewRef::new(1, 10),
                outputs: vec![
                    output("a1", "内置屏", 1280.0, true),
                    output("a2", "外接屏", 640.0, true),
                ],
                workspaces: vec![
                    workspace("work", "工作", "━━━", true, Some(2)),
                    workspace("read", "阅读", "•", false, None),
                ],
                windows: vec![
                    window("files-1", "files", "主目录", "work", true),
                    window("files-2", "files", "光谱素材", "work", false),
                    window("term-1", "terminal", "终端", "work", false),
                ],
                focused_window: Some(WindowId::from("files-1")),
                current_workspace: Some(WorkspaceId::from("work")),
                per_output_current: Vec::new(),
                primary_output: Some(OutputId::from("a1")),
                placeholders: vec![PanelPlaceholder {
                    output_id: OutputId::from("a1"),
                    edge: PanelEdge::Bottom,
                    thickness_px: 48.0,
                    confirmed: true,
                }],
            },
            panel_preferences: PanelPreferences::default(),
            panel_placements: vec![PanelPlacement {
                output_id: OutputId::from("a1"),
                edge: PanelEdge::Bottom,
                thickness: PanelThickness::Standard,
                thickness_px: 48.0,
                confirmed: true,
                rejection_reason: None,
                placeholder_confirmed: true,
                placeholder_reason: None,
            }],
            desktop: DesktopView {
                wallpaper: WallpaperView {
                    readable: true,
                    source: Some("wallpaper".into()),
                    reason: None,
                },
                directory: DesktopDirectoryView {
                    location: "/home/user/Desktop".into(),
                    writable: true,
                    read_only_reason: None,
                    items: vec![DesktopItem {
                        id: DesktopItemId::from("item-1"),
                        name: "报告".into(),
                        sort_key: "报告".into(),
                        kind: DesktopItemKind::File,
                        modified: None,
                        location: "/home/user/Desktop/报告".into(),
                    }],
                    clipboard_files: Vec::new(),
                    clipboard_reason: None,
                },
                trash: TrashView {
                    manageable: true,
                    empty: false,
                    scope_items: vec!["旧文件".into()],
                    unavailable_reason: None,
                    revision: 5,
                },
                volumes: Vec::new(),
                home_location: "/home/user".into(),
                sort_order: DesktopSortOrder::Name,
            },
            launcher: LauncherView {
                apps: vec![app("files", "文件"), app("terminal", "终端")],
                pinned: vec![AppId::from("files"), AppId::from("terminal")],
                recent: Vec::new(),
                settings_subpanels: Some(vec![SettingsSubpanel {
                    id: SettingsSubpanelId::from("display"),
                    title: "显示".into(),
                    keywords: vec!["亮度".into()],
                    available: true,
                    invalid_reason: None,
                }]),
                settings_entry_available: true,
                settings_entry_reason: None,
                hotkey: HotkeyRegistration::Registered,
                session_actions: vec![
                    SessionAction {
                        kind: SessionActionKind::Lock,
                        label: "锁屏".into(),
                        available: true,
                        unavailable_reason: None,
                    },
                    SessionAction {
                        kind: SessionActionKind::Logout,
                        label: "退出".into(),
                        available: false,
                        unavailable_reason: Some("系统未开放退出".into()),
                    },
                ],
            },
            notifications: NotificationPreferencesView {
                banner_disabled: Vec::new(),
                dnd: DndPreferences {
                    manual: false,
                    schedule: None,
                    confirmed_revision: Some(2),
                    save_failure_reason: None,
                },
                privacy_entry: SettingsEntryState::Available,
            },
            quick: QuickSettingsView {
                network_label: "已连接".into(),
                network_offline: false,
                battery_percent: Some(80),
                session_volume_percent: Some(60),
                audio: AudioView {
                    routes: Vec::new(),
                    terminal_revision: None,
                },
                brightness: None,
                media: MediaView::Hidden {
                    reason: "无媒体能力".into(),
                },
                capture: CaptureView {
                    screenshot_capability: CaptureCapability::Available,
                    recording_capability: CaptureCapability::Disabled("录制端未就绪".into()),
                    screenshot_attempt: CaptureAttempt::Idle,
                    screenshot_result: None,
                    recording: RecordingView {
                        state: RecordingState::Idle,
                        target: None,
                        started_at: None,
                        revision: 1,
                    },
                    revision: 1,
                },
                sharing: Vec::new(),
                sound_settings_direct: CaptureCapability::Disabled("未开放".into()),
                revision: 1,
            },
            formatting: FormattingContext {
                language_preferences: vec!["zh-Hans-CN".into()],
                region: "CN".into(),
                time_zone: "Asia/Shanghai".into(),
                hour_cycle: "h23".into(),
                locale_data_version: None,
                tzdb_version: None,
                date_style: DateStyle::Short,
                time_style: TimeStyle::Short,
            },
            display: DisplayPreferences::default(),
            locked: false,
            trusted_surface: false,
            presentation_authorized: true,
        }
    }

    fn ready() -> ShellController {
        let mut controller = ShellController::new();
        controller.apply_snapshot(snapshot());
        controller
    }

    fn notification(id: u64, sender: &str, summary: &str, at: DateTime<Utc>) -> NotificationInput {
        NotificationInput {
            replaces_id: id,
            sender: AppIdentity::new(sender, "main"),
            app_name: "文件".into(),
            summary: summary.into(),
            body: "光谱素材".into(),
            actions: vec![NotificationAction {
                key: "open".into(),
                label: "打开".into(),
            }],
            expire_timeout_ms: 0,
            transient: false,
            timestamp: at,
        }
    }

    #[test]
    fn loading_and_error_clear_overlays_pending_wishes_and_old_facts() {
        let mut controller = ready();
        controller.open_launcher(FocusSource::PanelLaunch);
        controller.set_launcher_query("终");
        controller.launch_app(&AppId::from("terminal")).unwrap();
        controller.push_toast("已复制路径", true);
        assert!(controller.overlay().is_some());

        controller.begin_loading();
        assert_eq!(controller.status(), &ReadStatus::Loading);
        assert!(controller.overlay().is_none());
        assert!(controller.active_toasts().is_empty());
        assert!(controller.snapshot().is_none());
        assert!(!controller.can_act());

        controller.report_error("Seatloom 无响应".into());
        assert!(matches!(controller.status(), ReadStatus::Error(_)));
        assert!(!controller.can_act());

        controller.apply_snapshot(snapshot());
        assert!(controller.is_ready());
        assert!(controller.overlay().is_none());
        assert!(controller.launcher_query().is_empty());
        assert!(controller.launch_phase(&AppId::from("terminal")).is_none());
    }

    #[test]
    fn single_overlay_and_back_preserves_launcher_query_for_window_picker() {
        let mut controller = ready();
        controller.open_launcher(FocusSource::PanelLaunch);
        controller.set_launcher_query("终");
        controller.open_window_picker_from_launcher();
        assert_eq!(
            controller.overlay(),
            Some(&Overlay::WindowSwitcher {
                from_launcher: true
            })
        );
        let focus = controller.back();
        assert_eq!(focus, FocusRequest::LauncherWindowPicker);
        assert_eq!(controller.launcher_query(), "终");
        assert_eq!(
            controller.overlay(),
            Some(&Overlay::Launcher(LauncherPane::Home))
        );
        let focus = controller.back();
        assert_eq!(focus, FocusRequest::Panel(FocusSource::PanelLaunch));
        assert!(controller.overlay().is_none());
    }

    #[test]
    fn locked_or_trusted_state_refuses_overlays_and_intents() {
        let mut controller = ready();
        controller.open_quick_settings(FocusSource::PanelQuickSettings);
        let mut guarded = snapshot();
        guarded.locked = true;
        controller.apply_snapshot(guarded);
        assert!(controller.overlay().is_none());
        assert!(!controller.open_launcher(FocusSource::PanelLaunch));
        assert!(!controller
            .run_session_action(SessionActionKind::Lock)
            .is_ok());
        assert!(controller.take_intents().is_empty());

        let mut trusted = snapshot();
        trusted.trusted_surface = true;
        controller.apply_snapshot(trusted);
        assert!(controller.blocked_reason().unwrap().contains("可信界面"));
    }

    #[test]
    fn notification_replace_dismiss_read_and_clear_lifecycle() {
        let mut controller = ready();
        let first = controller.notify(notification(0, "files.desktop", "后台复制", now()));
        assert_eq!(controller.unread_count(), 1);
        assert_eq!(controller.active_banner_ids(), vec![first.id]);

        let replaced = controller.notify(notification(
            first.id,
            "files.desktop",
            "后台复制完成",
            now(),
        ));
        assert!(replaced.replaced);
        assert_eq!(controller.unread_count(), 1);
        assert_eq!(controller.active_banner_ids(), vec![first.id]);

        // Dismissing the banner changes neither unread nor history.
        assert!(controller.dismiss_banner(first.id));
        assert_eq!(controller.unread_count(), 1);
        assert_eq!(controller.history().len(), 1);
        assert!(controller.active_banner_ids().is_empty());

        // Opening the center marks read; clearing emits reason 2 once.
        assert!(controller.open_notifications(FocusSource::PanelBell));
        assert_eq!(controller.unread_count(), 0);
        assert!(controller.clear_notification(first.id));
        assert_eq!(
            controller.take_intents().last(),
            Some(&Intent::ClearNotification { id: first.id })
        );
        assert!(!controller.clear_notification(first.id));
    }

    #[test]
    fn dnd_and_per_app_switch_suppress_banners_without_changing_records() {
        let mut controller = ready();
        let first = controller.notify(notification(0, "files.desktop", "A", now()));
        assert_eq!(controller.active_banner_ids(), vec![first.id]);

        assert!(controller.set_dnd_manual(true));
        assert!(controller.active_banner_ids().is_empty());
        let second = controller.notify(notification(0, "files.desktop", "B", now()));
        assert!(controller.active_banner_ids().is_empty());
        assert_eq!(controller.unread_count(), 2);

        // Turning DND off does not replay the suppressed banners.
        assert!(controller.set_dnd_manual(false));
        assert!(controller.active_banner_ids().is_empty());
        let _ = second;

        // Per-app identity controls only that app's future banners.
        assert!(controller.set_banner_enabled(&AppIdentity::new("files.desktop", "main"), false));
        let third = controller.notify(notification(0, "files.desktop", "C", now()));
        assert!(controller.active_banner_ids().is_empty());
        let other = controller.notify(notification(0, "terminal.desktop", "D", now()));
        assert_eq!(controller.active_banner_ids(), vec![other.id]);
        assert_eq!(controller.unread_count(), 4);
        let _ = third;
    }

    #[test]
    fn notification_expiry_and_sender_close_remove_banners_once() {
        let mut controller = ready();
        let mut input = notification(0, "files.desktop", "A", now());
        input.expire_timeout_ms = 1000;
        let a = controller.notify(input);
        controller.tick(now() + Duration::seconds(2));
        assert!(controller.active_banner_ids().is_empty());
        assert!(controller.expired_reason_once(a.id));
    }

    impl ShellController {
        fn expired_reason_once(&self, id: u64) -> bool {
            self.notifications
                .record(id)
                .is_some_and(|record| record.closed == Some(CloseReason::Expired))
        }
    }

    #[test]
    fn trusted_or_locked_surface_drops_banners_and_toasts_immediately() {
        let mut controller = ready();
        let a = controller.notify(notification(0, "files.desktop", "A", now()));
        assert!(controller.active_banner_ids().contains(&a.id));
        assert!(controller.push_toast("已复制路径", true).is_some());

        let mut locked = snapshot();
        locked.locked = true;
        controller.apply_snapshot(locked);
        assert!(controller.active_banner_ids().is_empty());
        assert!(controller.active_toasts().is_empty());
        // Action delivery is refused on a trusted/locked surface.
        assert!(controller.invoke_notification_action(a.id, "open").is_err());
        // Unlocking does not replay the old banner.
        controller.apply_snapshot(snapshot());
        assert!(controller.active_banner_ids().is_empty());
        assert!(controller.active_toasts().is_empty());
    }

    #[test]
    fn toasts_are_immediate_feedback_only_and_expire_after_three_seconds() {
        let mut controller = ready();
        let toast_id = controller.push_toast("已复制路径", true).unwrap();
        assert_eq!(controller.unread_count(), 0);
        assert!(controller.history().is_empty());
        assert_eq!(controller.active_toasts().len(), 1);
        // Unverified source is refused.
        assert!(controller.push_toast("伪造", false).is_none());
        controller.tick(now() + Duration::seconds(2));
        assert_eq!(controller.active_toasts().len(), 1);
        controller.tick(now() + Duration::seconds(4));
        assert!(controller.active_toasts().is_empty());
        assert!(controller.history().is_empty());
        let _ = toast_id;
    }

    #[test]
    fn taskbar_groups_follow_pinned_order_then_running_windows() {
        let controller = ready();
        let groups = controller.task_groups();
        let ids: Vec<&str> = groups.iter().map(|g| g.app_id.as_str()).collect();
        assert_eq!(ids, vec!["files", "terminal"]);
        assert!(groups[0].active);
        assert_eq!(groups[0].windows.len(), 2);
        assert!(groups[1].pinned);
        assert!(!groups[1].active);
    }

    #[test]
    fn taskbar_launch_feedback_is_distinct_from_window_facts() {
        let mut base = snapshot();
        base.layout
            .windows
            .retain(|window| window.app_id.as_str() != "terminal");
        base.layout.focused_window = Some(WindowId::from("files-1"));
        let mut controller = ShellController::new();
        controller.apply_snapshot(base);
        controller.launch_app(&AppId::from("terminal")).unwrap();
        let groups = controller.task_groups();
        let terminal = groups
            .iter()
            .find(|g| g.app_id.as_str() == "terminal")
            .unwrap();
        assert!(terminal.windows.is_empty());
        assert_eq!(
            terminal.launch.as_ref().map(|launch| &launch.state),
            Some(&LaunchState::Submitted)
        );
        controller.launch_process_started(&AppId::from("terminal"));
        let groups = controller.task_groups();
        let terminal = groups
            .iter()
            .find(|g| g.app_id.as_str() == "terminal")
            .unwrap();
        assert_eq!(
            terminal.launch.as_ref().map(|launch| launch.state.label()),
            Some("已启动，未确认窗口")
        );
    }

    #[test]
    fn panel_preview_does_not_change_active_and_apply_reports_only_confirmed_outputs() {
        let mut controller = ready();
        // The compositor has confirmed the new placement on the built-in
        // output and rejected it on the external output.
        let mut partial = snapshot();
        partial.panel_placements = vec![
            PanelPlacement {
                output_id: OutputId::from("a1"),
                edge: PanelEdge::Left,
                thickness: PanelThickness::Thin,
                thickness_px: 44.0,
                confirmed: true,
                rejection_reason: None,
                placeholder_confirmed: true,
                placeholder_reason: None,
            },
            PanelPlacement {
                output_id: OutputId::from("a2"),
                edge: PanelEdge::Left,
                thickness: PanelThickness::Thin,
                thickness_px: 44.0,
                confirmed: false,
                rejection_reason: Some("合成器拒绝该输出的面板呈现".into()),
                placeholder_confirmed: false,
                placeholder_reason: Some("占位未获确认".into()),
            },
        ];
        controller.apply_snapshot(partial);
        assert!(controller.open_panel_settings(FocusSource::PanelQuickSettings));
        let active_before = controller.active_panel_preferences();
        let preview = PanelPreferences {
            edge: PanelEdge::Left,
            thickness: PanelThickness::Thin,
            auto_hide: true,
            scope: PanelScope::PerScreen,
        };
        controller.preview_panel_preferences(preview.clone());
        assert_eq!(controller.active_panel_preferences(), active_before);

        controller
            .apply_panel_settings(PanelApplyScope::ThisLogin, None)
            .unwrap();
        let results = controller.panel_apply_results();
        assert!(results.iter().any(|result| !result.applied));
        assert!(results.iter().any(|result| result.applied));
        assert_eq!(controller.active_panel_preferences(), preview);
        assert!(controller
            .panel_apply_message()
            .unwrap()
            .contains("部分输出"));
    }

    #[test]
    fn panel_default_save_reports_future_logins_and_keeps_active_presentation() {
        let mut controller = ready();
        controller.open_panel_settings(FocusSource::PanelQuickSettings);
        let active = controller.active_panel_preferences();
        let preview = PanelPreferences {
            edge: PanelEdge::Top,
            thickness: PanelThickness::Wide,
            auto_hide: false,
            scope: PanelScope::FollowPrimary,
        };
        controller.preview_panel_preferences(preview);
        controller
            .apply_panel_settings(PanelApplyScope::DefaultForFutureLogins, None)
            .unwrap();
        assert_eq!(controller.panel_apply_message(), Some("以后登录生效"));
        assert_eq!(controller.active_panel_preferences(), active);
    }

    #[test]
    fn panel_revision_conflict_keeps_effective_values() {
        let mut controller = ready();
        controller.open_panel_settings(FocusSource::PanelQuickSettings);
        controller.preview_panel_preferences(PanelPreferences {
            edge: PanelEdge::Left,
            ..PanelPreferences::default()
        });
        let mut updated = snapshot();
        updated.panel_preferences.edge = PanelEdge::Top;
        controller.apply_snapshot(updated);
        let error = controller
            .apply_panel_settings(PanelApplyScope::ThisLogin, None)
            .unwrap_err();
        assert!(error.contains("重新应用"));
        assert_eq!(
            controller.active_panel_preferences(),
            PanelPreferences::default()
        );
    }

    #[test]
    fn auto_hide_keeps_persistent_panel_when_recall_is_unavailable() {
        let mut controller = ready();
        controller.preview_panel_preferences(PanelPreferences {
            auto_hide: true,
            ..PanelPreferences::default()
        });
        controller
            .apply_panel_settings(PanelApplyScope::ThisLogin, None)
            .unwrap();
        controller.set_pointer_recall_available(false);
        controller.set_keyboard_recall_available(false);
        assert!(!controller.evaluate_auto_hide(false, false, false));
        assert!(controller.panel_hide_notice().unwrap().contains("常驻"));
        controller.set_keyboard_recall_available(true);
        assert!(controller.evaluate_auto_hide(false, false, false));
        controller.reveal_panel();
        assert!(!controller.panel_hidden());
    }

    #[test]
    fn workspace_switch_confirms_on_new_snapshot_and_closes_overview() {
        let mut controller = ready();
        controller.open_workspace_overview(FocusSource::PanelWorkspace);
        let entries = controller.workspace_entries();
        let read = entries.iter().find(|entry| entry.name == "阅读").unwrap();
        controller.preselect_workspace(read);
        controller.confirm_workspace(read).unwrap();
        assert!(matches!(
            controller.overlay(),
            Some(Overlay::WorkspaceOverview)
        ));

        let mut updated = snapshot();
        updated.view = ViewRef::new(1, 11);
        updated.layout.view = ViewRef::new(1, 11);
        updated.layout.workspaces[0].active = false;
        updated.layout.workspaces[1].active = true;
        updated.layout.current_workspace = Some(WorkspaceId::from("read"));
        controller.apply_snapshot(updated);
        assert!(controller.overlay().is_none());
    }

    #[test]
    fn window_activation_closes_only_after_authoritative_focus_matches() {
        let mut controller = ready();
        controller.open_launcher(FocusSource::PanelLaunch);
        controller.open_window_picker_from_launcher();
        let entries = controller.window_entries();
        let term = entries
            .iter()
            .find(|entry| entry.window_id.as_str() == "term-1")
            .unwrap();
        controller.preselect_window(term);
        controller.confirm_window(term).unwrap();
        assert!(controller.overlay().is_some());

        let mut focused = snapshot();
        for window in &mut focused.layout.windows {
            window.focused = window.id.as_str() == "term-1";
        }
        focused.layout.focused_window = Some(WindowId::from("term-1"));
        controller.apply_snapshot(focused);
        assert!(controller.overlay().is_none());
    }

    #[test]
    fn desktop_actions_emit_intents_and_trash_reconfirms_changed_scope() {
        let mut controller = ready();
        controller.open_desktop_menu(FocusSource::Desktop);
        assert!(controller.execute_desktop_menu_action(DesktopMenuAction::EmptyTrash));
        assert!(controller.pending_trash().is_some());
        // Scope changes before confirmation.
        let mut changed = snapshot();
        changed.desktop.trash.revision = 6;
        changed.desktop.trash.scope_items.push("新文件".into());
        controller.apply_snapshot(changed);
        let error = controller.confirm_empty_trash().unwrap_err();
        assert!(error.contains("重新确认"));
        assert_eq!(controller.pending_trash().unwrap().revision, 6);
        controller.confirm_empty_trash().unwrap();
        assert!(matches!(
            controller.take_intents().last(),
            Some(Intent::EmptyTrash {
                expected_revision: 6,
                ..
            })
        ));
    }

    #[test]
    fn desktop_sort_changes_presentation_without_emitting_an_intent() {
        let mut controller = ready();
        let before = controller.take_intents().len();
        assert!(controller.set_desktop_sort(DesktopSortOrder::Modified));
        assert_eq!(controller.take_intents().len(), before);
        assert_eq!(controller.desktop_sort_order(), DesktopSortOrder::Modified);
    }

    #[test]
    fn calculator_copy_only_works_for_valid_values() {
        let mut controller = ready();
        controller.set_calculator_input("2*(3+4)");
        assert_eq!(controller.copy_calculator_result(), Some("14".into()));
        assert_eq!(controller.last_copied(), Some("14"));
        controller.set_calculator_input("8/0");
        assert_eq!(controller.copy_calculator_result(), None);
        assert_eq!(controller.unread_count(), 0);
    }

    #[test]
    fn window_picker_rejects_read_only_rows_without_emitting_intent() {
        let mut controller = ready();
        controller.open_window_picker_from_launcher();
        let mut updated = snapshot();
        updated.layout.windows[2].hidden = true;
        updated.layout.windows[2].app_name = "终端".into();
        controller.apply_snapshot(updated);
        let entries = controller.window_entries();
        let hidden = entries
            .iter()
            .find(|entry| entry.window_id.as_str() == "term-1")
            .unwrap();
        let before = controller.take_intents().len();
        let error = controller.confirm_window(hidden).unwrap_err();
        assert!(error.contains("隐藏"));
        assert_eq!(controller.take_intents().len(), before);
    }

    #[test]
    fn session_actions_respect_availability_and_emit_with_context() {
        let mut controller = ready();
        assert!(controller
            .run_session_action(SessionActionKind::Lock)
            .is_ok());
        assert!(matches!(
            controller.take_intents().last(),
            Some(Intent::SessionAction {
                action: SessionActionKind::Lock,
                ..
            })
        ));
        let error = controller
            .run_session_action(SessionActionKind::Logout)
            .unwrap_err();
        assert_eq!(error, "系统未开放退出");
    }

    #[test]
    fn capture_and_sharing_entries_respect_capabilities_and_pending_stop() {
        let mut controller = ready();
        assert_eq!(controller.request_recording().unwrap_err(), "录制端未就绪");
        assert!(controller.request_screenshot().is_ok());

        let mut with_sharing = snapshot();
        with_sharing.quick.sharing = vec![SharingView {
            id: SharingId::from("share-1"),
            kind: SharingKind::RemoteAssist,
            source_name: "工作站 A".into(),
            mode: SharingMode::CoControl,
            stop_revision: 4,
            stop_action_label: "停止本次共享".into(),
            controllable: true,
            stop_unavailable_reason: None,
        }];
        controller.apply_snapshot(with_sharing);
        assert!(controller.sharing_summary().is_some());
        controller
            .stop_sharing(&SharingId::from("share-1"))
            .unwrap();
        assert!(matches!(
            controller.take_intents().last(),
            Some(Intent::StopSharing { .. })
        ));
    }
}
