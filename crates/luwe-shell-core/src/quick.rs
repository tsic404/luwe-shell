//! Quick settings state machines: audio routes, brightness, media, capture and
//! sharing (C-67 .. C-69, C-80 .. C-82, C-84).
//!
//! Each machine keeps only the user's pending wish. A wish is reported as
//! successful only when the matching authoritative readback and terminal
//! revision confirm it; stale, offline or cross-player receipts are ignored.

use crate::ids::{AudioDeviceId, MediaPlayerId, OutputId, SharingId};
use crate::model::{
    AudioDirection, AudioRouteView, AudioScope, AudioView, BrightnessView, BrightnessWrite,
    CaptureAttempt, CaptureCapability, CaptureView, MediaAction, MediaPlayerView, MediaView,
    PlaybackState, RecordingState, SharingKind, SharingMode, SharingView,
};

pub const SOUND_SETTINGS_UNAVAILABLE: &str = "声音设置直达不可用。请从设置打开声音。";

fn direction_label(direction: AudioDirection) -> &'static str {
    match direction {
        AudioDirection::Output => "输出",
        AudioDirection::Input => "输入",
    }
}

fn scope_label(scope: AudioScope) -> &'static str {
    match scope {
        AudioScope::Login => "本登录",
        AudioScope::Shared => "共享",
    }
}

fn device_name<'a>(route: &'a AudioRouteView, id: &AudioDeviceId) -> Option<&'a str> {
    route
        .devices
        .iter()
        .find(|device| &device.id == id)
        .map(|device| device.name.as_str())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPending {
    pub device: AudioDeviceId,
    pub request_id: u64,
    pub expected_revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioRouteState {
    pub candidate: Option<AudioDeviceId>,
    pub pending: Option<AudioPending>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub confirmed: Option<AudioDeviceId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioState {
    routes: Vec<(AudioDirection, AudioScope, AudioRouteState)>,
}

impl AudioState {
    pub fn new() -> Self {
        Self::default()
    }

    fn state_mut(&mut self, direction: AudioDirection, scope: AudioScope) -> &mut AudioRouteState {
        if let Some(index) = self
            .routes
            .iter()
            .position(|(d, s, _)| *d == direction && *s == scope)
        {
            return &mut self.routes[index].2;
        }
        self.routes
            .push((direction, scope, AudioRouteState::default()));
        &mut self.routes.last_mut().expect("route pushed").2
    }

    pub fn route_state(
        &self,
        direction: AudioDirection,
        scope: AudioScope,
    ) -> Option<&AudioRouteState> {
        self.routes
            .iter()
            .find(|(d, s, _)| *d == direction && *s == scope)
            .map(|(_, _, state)| state)
    }

    pub fn route_state_mut(
        &mut self,
        direction: AudioDirection,
        scope: AudioScope,
    ) -> &mut AudioRouteState {
        self.state_mut(direction, scope)
    }

    /// Preselects a device without writing anything.
    pub fn preselect(
        &mut self,
        direction: AudioDirection,
        scope: AudioScope,
        device: Option<AudioDeviceId>,
    ) {
        let state = self.state_mut(direction, scope);
        if state.pending.is_none() {
            state.candidate = device;
            state.error = None;
        }
    }

    pub fn submit(
        &mut self,
        audio: &AudioView,
        direction: AudioDirection,
        scope: AudioScope,
        device: AudioDeviceId,
        request_id: u64,
    ) -> Result<AudioPending, String> {
        let Some(route) = audio
            .routes
            .iter()
            .find(|route| route.direction == direction && route.scope == scope)
        else {
            return Err("当前没有可用的音频路由".into());
        };
        if route.offline {
            return Err("音频后端离线，无法切换设备".into());
        }
        if !route.read_authorized {
            return Err("当前登录无权读取音频路由".into());
        }
        let state = self.state_mut(direction, scope);
        if state.pending.is_some() {
            return Err("已有待确认的设备切换".into());
        }
        if route.current.as_ref() == Some(&device) {
            return Err("已是当前设备".into());
        }
        let Some(option) = route.devices.iter().find(|item| item.id == device) else {
            return Err("所选设备已不可用".into());
        };
        if !option.writable {
            return Err(option
                .disabled_reason
                .clone()
                .unwrap_or_else(|| "当前登录无权切换此设备".into()));
        }
        if let Some(reason) = &route.write_reason {
            return Err(reason.clone());
        }
        let pending = AudioPending {
            device: device.clone(),
            request_id,
            expected_revision: route.revision,
        };
        state.candidate = Some(device);
        state.pending = Some(pending.clone());
        state.error = None;
        state.notice = None;
        state.confirmed = None;
        Ok(pending)
    }

    /// Applies a coherent audio readback. A pending switch completes only
    /// when the same direction/scope reports the target as current, the
    /// terminal revision matches and the readback is newer.
    pub fn apply_readback(&mut self, audio: &AudioView) {
        for (direction, scope, state) in &mut self.routes {
            let Some(route) = audio
                .routes
                .iter()
                .find(|route| route.direction == *direction && route.scope == *scope)
            else {
                state.error = Some("音频路由已不可用".into());
                state.pending = None;
                continue;
            };
            if !route.read_authorized {
                if state.pending.is_some() {
                    state.error = Some("读取权限已撤销，结果不明".into());
                }
                state.pending = None;
                state.notice = None;
                continue;
            }
            if route.offline {
                if state.pending.is_some() {
                    state.error = Some("音频后端离线，结果不明".into());
                }
                state.pending = None;
                state.notice = Some("上次观测".into());
                continue;
            }
            if let Some(pending) = state.pending.clone() {
                let device_present = route.devices.iter().any(|item| item.id == pending.device);
                if !device_present {
                    state.pending = None;
                    state.error = Some(format!(
                        "设备已移除（{}），结果不明",
                        device_name(route, &pending.device).unwrap_or("目标设备")
                    ));
                    state.candidate = None;
                    continue;
                }
                if route.revision <= pending.expected_revision {
                    // Stale readback: keep waiting.
                    continue;
                }
                let terminal_confirmed = audio
                    .terminal_revision
                    .is_some_and(|revision| revision > pending.expected_revision);
                let current_matches = route.current.as_ref() == Some(&pending.device);
                if terminal_confirmed && current_matches {
                    state.pending = None;
                    state.confirmed = Some(pending.device.clone());
                    state.error = None;
                    state.notice = Some("已切换".into());
                    state.candidate = None;
                } else if terminal_confirmed && !current_matches {
                    state.pending = None;
                    state.error = Some("设备切换未生效，已保留当前路由".into());
                }
                // Without a terminal revision, an ordinary readback does not
                // confirm the request.
                continue;
            }
            // No pending request: reflect device removal and offline state.
            if let Some(candidate) = state.candidate.clone() {
                if !route.devices.iter().any(|item| item.id == candidate) {
                    state.candidate = None;
                    state.notice = Some("设备已移除".into());
                }
            }
            if route.current.is_none() {
                state.notice = Some("未确认当前设备".into());
            }
            if state.confirmed.is_some() && route.current != state.confirmed {
                state.confirmed = None;
            }
        }
    }

    pub fn reset_pending(&mut self) {
        for (_, _, state) in &mut self.routes {
            state.pending = None;
            state.candidate = None;
            state.notice = None;
        }
    }

    pub fn reset(&mut self) {
        self.routes.clear();
    }
}

pub fn audio_route_label(route: &AudioRouteView) -> String {
    format!(
        "{}设备（{}）",
        direction_label(route.direction),
        scope_label(route.scope)
    )
}

pub fn audio_current_label(route: &AudioRouteView) -> String {
    if !route.read_authorized {
        return "无读取权限".into();
    }
    match &route.current {
        Some(id) => match device_name(route, id) {
            Some(name) => format!("当前：{name}"),
            None => "未确认当前设备".into(),
        },
        None => "未确认当前设备".into(),
    }
}

pub fn audio_last_observed_label(route: &AudioRouteView) -> Option<String> {
    if !route.offline || !route.read_authorized {
        return None;
    }
    route
        .last_observed
        .as_ref()
        .map(|id| format!("上次观测：{}", device_name(route, id).unwrap_or("未知设备")))
}

pub fn audio_switch_reason(route: &AudioRouteView, device: &AudioDeviceId) -> Option<String> {
    if route.offline {
        return Some("音频后端离线".into());
    }
    if !route.read_authorized {
        return Some("无音频读取权限".into());
    }
    if route.current.as_ref() == Some(device) {
        return Some("已是当前设备".into());
    }
    let option = route.devices.iter().find(|item| &item.id == device)?;
    if !option.writable {
        return Some(
            option
                .disabled_reason
                .clone()
                .unwrap_or_else(|| "当前登录无权切换此设备".into()),
        );
    }
    route.write_reason.clone()
}

// ---------------------------------------------------------------------------
// Brightness
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrightnessPending {
    pub output: OutputId,
    pub target: u8,
    pub request_id: u64,
    pub expected_revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrightnessState {
    pub pending: Option<BrightnessPending>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl BrightnessState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn submit(
        &mut self,
        view: &BrightnessView,
        target_percent: u8,
        request_id: u64,
    ) -> Result<BrightnessPending, String> {
        if !view.read_authorized {
            return Err("无亮度读取权限".into());
        }
        if view.offline {
            return Err("输出离线，无法调整亮度".into());
        }
        if self.pending.is_some() {
            return Err("已有待确认的亮度调整".into());
        }
        let target = match view.write {
            BrightnessWrite::Writable { min, max, step } => {
                let clamped = target_percent.clamp(min, max);
                if step > 1 {
                    let steps = ((clamped - min) as f32 / step as f32).round() as u8;
                    (min + steps.saturating_mul(step)).min(max)
                } else {
                    clamped
                }
            }
            BrightnessWrite::ReadOnly => {
                return Err(view
                    .write_reason
                    .clone()
                    .unwrap_or_else(|| "当前登录无权调整亮度".into()));
            }
            BrightnessWrite::Unavailable => {
                return Err(view
                    .write_reason
                    .clone()
                    .unwrap_or_else(|| "此输出不支持亮度调整".into()));
            }
        };
        if target == view.value_percent {
            return Err("亮度未改变".into());
        }
        let pending = BrightnessPending {
            output: view.output_id.clone(),
            target,
            request_id,
            expected_revision: view.revision,
        };
        self.pending = Some(pending.clone());
        self.error = None;
        self.notice = None;
        Ok(pending)
    }

    pub fn apply_readback(&mut self, view: &BrightnessView) {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.output != view.output_id)
        {
            return;
        }
        if !view.read_authorized {
            if self.pending.is_some() {
                self.error = Some("读取权限已撤销，结果不明".into());
            }
            self.pending = None;
            return;
        }
        if view.offline {
            if self.pending.is_some() {
                self.error = Some("输出离线，结果不明".into());
            }
            self.pending = None;
            self.notice = Some("上次观测".into());
            return;
        }
        if let Some(pending) = self.pending.clone() {
            if view.revision <= pending.expected_revision {
                return;
            }
            if let Some(terminal) = view.terminal_revision {
                if terminal > pending.expected_revision {
                    if view.value_percent == pending.target {
                        self.pending = None;
                        self.notice = Some(format!("已调整到 {}%", pending.target));
                        self.error = None;
                    } else {
                        self.pending = None;
                        self.error = Some("亮度未按请求生效".into());
                    }
                }
            }
        }
    }

    pub fn display_value(view: &BrightnessView, state: &BrightnessState) -> Option<String> {
        if !view.read_authorized {
            return None;
        }
        if let Some(pending) = &state.pending {
            Some(format!(
                "请求 {}%，实际 {}%",
                pending.target, view.value_percent
            ))
        } else if view.offline {
            Some(format!("上次观测 {}%", view.value_percent))
        } else {
            Some(format!("{}%", view.value_percent))
        }
    }
}

pub fn brightness_write_reason(view: &BrightnessView) -> Option<String> {
    if !view.read_authorized {
        return Some("无亮度读取权限".into());
    }
    if view.offline {
        return Some("输出离线，当前为上次观测".into());
    }
    match view.write {
        BrightnessWrite::Writable { .. } => None,
        BrightnessWrite::ReadOnly => Some(
            view.write_reason
                .clone()
                .unwrap_or_else(|| "当前登录无权调整亮度".into()),
        ),
        BrightnessWrite::Unavailable => Some(
            view.write_reason
                .clone()
                .unwrap_or_else(|| "此输出不支持亮度调整".into()),
        ),
    }
}

// ---------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaPending {
    pub player: MediaPlayerId,
    pub action: MediaAction,
    pub request_id: u64,
    pub expected_revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MediaState {
    pub selected: Option<MediaPlayerId>,
    pub pending: Option<MediaPending>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl MediaState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn select(&mut self, player: Option<MediaPlayerId>) {
        if self.pending.is_none() {
            self.selected = player;
            self.error = None;
        }
    }

    pub fn submit(
        &mut self,
        media: &MediaView,
        player_id: &MediaPlayerId,
        action: MediaAction,
        request_id: u64,
    ) -> Result<MediaPending, String> {
        let MediaView::Visible { players, .. } = media else {
            return Err("当前没有可核实的媒体播放器".into());
        };
        if self.pending.is_some() {
            return Err("已有待确认的媒体操作".into());
        }
        let Some(player) = players.iter().find(|player| &player.id == player_id) else {
            return Err("播放器已退出".into());
        };
        if !player.controllable {
            return Err(player
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "当前播放器只读".into()));
        }
        if !player.allowed_actions.contains(&action) {
            return Err("播放器不支持该操作".into());
        }
        let pending = MediaPending {
            player: player_id.clone(),
            action,
            request_id,
            expected_revision: player.revision,
        };
        self.selected = Some(player_id.clone());
        self.pending = Some(pending.clone());
        self.error = None;
        self.notice = None;
        Ok(pending)
    }

    /// Applies a media readback. A receipt for another player or a stale
    /// revision never confirms the pending action.
    pub fn apply_readback(&mut self, media: &MediaView) {
        let MediaView::Visible { players, .. } = media else {
            if self.pending.is_some() {
                self.error = Some("媒体能力已不可用，结果不明".into());
            }
            self.pending = None;
            self.selected = None;
            return;
        };
        if let Some(pending) = self.pending.clone() {
            let Some(player) = players.iter().find(|player| player.id == pending.player) else {
                self.pending = None;
                if self.selected.as_ref() == Some(&pending.player) {
                    self.selected = None;
                }
                self.error = Some("播放器已退出，操作未确认".into());
                return;
            };
            if player.revision <= pending.expected_revision {
                return;
            }
            if !player.controllable {
                self.pending = None;
                self.error = Some("播放器已变为只读，操作未确认".into());
                return;
            }
            let confirmed = match pending.action {
                MediaAction::Play => player.state == PlaybackState::Playing,
                MediaAction::Pause => player.state == PlaybackState::Paused,
                MediaAction::Next | MediaAction::Previous => {
                    player.allowed_actions.contains(&pending.action)
                }
            };
            if confirmed {
                self.pending = None;
                self.error = None;
                self.notice = Some("播放器已确认".into());
            } else if player.revision > pending.expected_revision {
                self.pending = None;
                self.error = Some("播放器状态与请求不一致".into());
            }
            return;
        }
        if let Some(selected) = &self.selected {
            if !players.iter().any(|player| &player.id == selected) {
                self.selected = None;
                self.error = Some("所选播放器已退出".into());
            }
        }
    }

    pub fn selected_player<'a>(&self, media: &'a MediaView) -> Option<&'a MediaPlayerView> {
        let MediaView::Visible { players, .. } = media else {
            return None;
        };
        if let Some(selected) = &self.selected {
            if let Some(player) = players.iter().find(|player| &player.id == selected) {
                return Some(player);
            }
        }
        players.first()
    }

    pub fn reset(&mut self) {
        self.selected = None;
        self.pending = None;
        self.error = None;
        self.notice = None;
    }
}

pub fn media_action_label(action: MediaAction) -> &'static str {
    match action {
        MediaAction::Play => "播放",
        MediaAction::Pause => "暂停",
        MediaAction::Next => "下一曲",
        MediaAction::Previous => "上一曲",
    }
}

pub fn playback_label(state: PlaybackState) -> &'static str {
    match state {
        PlaybackState::Playing => "播放中",
        PlaybackState::Paused => "已暂停",
        PlaybackState::Stopped => "已停止",
    }
}

// ---------------------------------------------------------------------------
// Capture
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaptureState {
    pub stop_pending: Option<u64>,
    pub error: Option<String>,
    pub notice: Option<String>,
}

impl CaptureState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_screenshot(&mut self, view: &CaptureView) -> Result<(), String> {
        match &view.screenshot_capability {
            CaptureCapability::Disabled(reason) => Err(reason.clone()),
            CaptureCapability::Available => {
                if view.screenshot_attempt == CaptureAttempt::Selecting {
                    Err("正在选择截图目标".into())
                } else {
                    self.error = None;
                    Ok(())
                }
            }
        }
    }

    pub fn request_recording(&mut self, view: &CaptureView) -> Result<(), String> {
        match &view.recording_capability {
            CaptureCapability::Disabled(reason) => Err(reason.clone()),
            CaptureCapability::Available => match view.recording.state {
                RecordingState::Idle | RecordingState::Stopped | RecordingState::Failed(_) => {
                    self.error = None;
                    Ok(())
                }
                RecordingState::Recording => Err("已在录制中".into()),
                RecordingState::Starting
                | RecordingState::Stopping
                | RecordingState::StopPending => Err("录制状态正在变化".into()),
            },
        }
    }

    pub fn request_stop_recording(
        &mut self,
        view: &CaptureView,
        request_id: u64,
    ) -> Result<u64, String> {
        if self.stop_pending.is_some() {
            return Err("正在等待停止确认".into());
        }
        match view.recording.state {
            RecordingState::Recording => {
                self.stop_pending = Some(request_id);
                self.error = None;
                Ok(request_id)
            }
            RecordingState::StopPending | RecordingState::Stopping => {
                Err("正在等待停止确认".into())
            }
            RecordingState::Idle | RecordingState::Stopped => Err("当前没有进行中的录屏".into()),
            RecordingState::Starting => Err("录屏尚未开始".into()),
            RecordingState::Failed(ref reason) => Err(reason.clone()),
        }
    }

    pub fn apply_readback(&mut self, view: &CaptureView) {
        if let Some(_request) = self.stop_pending {
            match &view.recording.state {
                RecordingState::Stopped => {
                    self.stop_pending = None;
                    self.notice = Some("已停止".into());
                    self.error = None;
                }
                RecordingState::StopPending => {
                    self.notice = Some("停止待核对".into());
                }
                RecordingState::Failed(reason) => {
                    self.stop_pending = None;
                    self.error = Some(reason.clone());
                }
                RecordingState::Idle => {
                    // Idle without a recorded stop transition is not proof of
                    // the requested stop; keep waiting for a terminal state.
                    self.notice = Some("停止待核对".into());
                }
                _ => {}
            }
        }
    }

    pub fn open_screenshot_location(&self, view: &CaptureView) -> Result<String, String> {
        if view.screenshot_attempt != CaptureAttempt::Completed {
            return Err("尚未取得截图结果".into());
        }
        view.screenshot_result
            .as_ref()
            .map(|result| result.location.clone())
            .ok_or_else(|| "截图结果不可用".into())
    }
}

pub fn screenshot_status(view: &CaptureView) -> String {
    if let CaptureCapability::Disabled(reason) = &view.screenshot_capability {
        return format!("不可用：{reason}");
    }
    match &view.screenshot_attempt {
        CaptureAttempt::Idle => "可用".into(),
        CaptureAttempt::Selecting => "正在选择截图目标".into(),
        CaptureAttempt::Cancelled => "已取消截图".into(),
        CaptureAttempt::Denied => "截图未获授权".into(),
        CaptureAttempt::Failed(reason) => format!("截图失败：{reason}"),
        CaptureAttempt::Completed => match &view.screenshot_result {
            Some(result) => format!("截图已保存：{}", result.file_name),
            None => "截图完成但结果不可用".into(),
        },
    }
}

pub fn recording_status(view: &CaptureView) -> String {
    if let CaptureCapability::Disabled(reason) = &view.recording_capability {
        return format!("不可用：{reason}");
    }
    match &view.recording.state {
        RecordingState::Idle => "可用".into(),
        RecordingState::Starting => "正在开始录屏".into(),
        RecordingState::Recording => "录制中".into(),
        RecordingState::Stopping => "正在停止录屏".into(),
        RecordingState::StopPending => "停止待核对".into(),
        RecordingState::Stopped => "已停止".into(),
        RecordingState::Failed(reason) => format!("录屏失败：{reason}"),
    }
}

pub fn recording_can_stop(view: &CaptureView) -> bool {
    matches!(view.recording.state, RecordingState::Recording)
}

// ---------------------------------------------------------------------------
// Sharing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharingIcon {
    CoControl,
    ViewOnly,
    PendingStop,
    Multiple,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharingSummary {
    pub icon: SharingIcon,
    pub states: Vec<&'static str>,
    pub multiple: bool,
}

impl SharingSummary {
    /// Accessible description without seat names or counts.
    pub fn description(&self) -> String {
        if self.multiple {
            format!("多种共享状态：{}", self.states.join("、"))
        } else {
            self.states.join("、")
        }
    }
}

pub fn sharing_mode_label(mode: SharingMode) -> &'static str {
    match mode {
        SharingMode::CoControl => "共同控制中",
        SharingMode::ViewOnly => "仅观看",
        SharingMode::PendingStop => "待核对",
    }
}

pub fn sharing_kind_label(kind: SharingKind) -> &'static str {
    match kind {
        SharingKind::ApplicationShare => "应用共享",
        SharingKind::RemoteAssist => "远程协助",
    }
}

/// One taskbar slot summarizes every active sharing state (C-84).
pub fn sharing_summary(sharing: &[SharingView]) -> Option<SharingSummary> {
    if sharing.is_empty() {
        return None;
    }
    let mut states: Vec<&'static str> = Vec::new();
    for item in sharing {
        let label = sharing_mode_label(item.mode);
        if !states.contains(&label) {
            states.push(label);
        }
    }
    let multiple = states.len() > 1 || sharing.len() > 1;
    let icon = if states.len() > 1 {
        SharingIcon::Multiple
    } else {
        match sharing[0].mode {
            SharingMode::CoControl => SharingIcon::CoControl,
            SharingMode::ViewOnly => SharingIcon::ViewOnly,
            SharingMode::PendingStop => SharingIcon::PendingStop,
        }
    };
    Some(SharingSummary {
        icon,
        states,
        multiple,
    })
}

/// Accessible stop label for one row. It carries the readable source name and
/// never a seat name.
pub fn sharing_stop_label(view: &SharingView) -> String {
    format!(
        "{}，{}，{}",
        view.stop_action_label,
        sharing_kind_label(view.kind),
        view.source_name
    )
}

pub fn sharing_stop_reason(view: &SharingView) -> Option<String> {
    if view.controllable {
        None
    } else {
        Some(
            view.stop_unavailable_reason
                .clone()
                .unwrap_or_else(|| "无法停止本次共享".into()),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SharingState {
    pub pending: Option<(SharingId, u64, u64)>,
    pub stopped: Vec<SharingId>,
    pub error: Option<String>,
}

impl SharingState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn request_stop(
        &mut self,
        view: &SharingView,
        request_id: u64,
    ) -> Result<(SharingId, u64, u64), String> {
        if let Some(reason) = sharing_stop_reason(view) {
            self.error = Some(reason.clone());
            return Err(reason);
        }
        if let Some((id, _, _)) = &self.pending {
            if id == &view.id {
                return Err("正在等待停止确认".into());
            }
            return Err("已有待确认的停止操作".into());
        }
        let pending = (view.id.clone(), view.stop_revision, request_id);
        self.pending = Some(pending.clone());
        self.error = None;
        Ok(pending)
    }

    /// Applies a new sharing list. A row is reported stopped only after it
    /// disappears from the authoritative view.
    pub fn apply_readback(&mut self, sharing: &[SharingView]) {
        if let Some((id, _, _)) = self.pending.clone() {
            if !sharing.iter().any(|item| item.id == id) {
                self.pending = None;
                if !self.stopped.contains(&id) {
                    self.stopped.push(id);
                }
            }
        }
        self.stopped
            .retain(|id| !sharing.iter().any(|item| &item.id == id));
    }

    pub fn reset(&mut self) {
        self.pending = None;
        self.stopped.clear();
        self.error = None;
    }
}

pub fn sharing_row_label(view: &SharingView) -> String {
    format!(
        "{}，{}，{}",
        sharing_kind_label(view.kind),
        view.source_name,
        sharing_mode_label(view.mode)
    )
}

pub fn output_scope_label(output_id: &OutputId, output_name: &str) -> String {
    format!("{output_name}（{}）", output_id.as_str())
}

pub fn sound_settings_entry(_view: &CaptureView) -> Result<(), String> {
    Err(SOUND_SETTINGS_UNAVAILABLE.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{AudioDeviceId, MediaPlayerId, OutputId, SharingId};
    use crate::model::{
        AudioDeviceView, AudioRouteView, AudioView, BrightnessView, BrightnessWrite,
        CaptureAttempt, CaptureCapability, CaptureView, MediaPlayerView, MediaView, RecordingState,
        RecordingView, SharingKind, SharingMode, SharingView,
    };

    fn audio_route(current: Option<&str>, revision: u64) -> AudioRouteView {
        AudioRouteView {
            direction: AudioDirection::Output,
            scope: AudioScope::Login,
            current: current.map(AudioDeviceId::from),
            devices: vec![
                AudioDeviceView {
                    id: AudioDeviceId::from("speaker"),
                    name: "扬声器".into(),
                    direction: AudioDirection::Output,
                    scope: AudioScope::Login,
                    revision,
                    writable: true,
                    disabled_reason: None,
                },
                AudioDeviceView {
                    id: AudioDeviceId::from("usb"),
                    name: "USB 耳机".into(),
                    direction: AudioDirection::Output,
                    scope: AudioScope::Login,
                    revision,
                    writable: true,
                    disabled_reason: None,
                },
                AudioDeviceView {
                    id: AudioDeviceId::from("readonly"),
                    name: "只读设备".into(),
                    direction: AudioDirection::Output,
                    scope: AudioScope::Login,
                    revision,
                    writable: false,
                    disabled_reason: Some("无写权限".into()),
                },
            ],
            read_authorized: true,
            offline: false,
            last_observed: current.map(AudioDeviceId::from),
            write_reason: None,
            revision,
        }
    }

    fn audio_view(current: Option<&str>, revision: u64, terminal: Option<u64>) -> AudioView {
        AudioView {
            routes: vec![audio_route(current, revision)],
            terminal_revision: terminal,
        }
    }

    #[test]
    fn audio_switch_waits_for_terminal_and_matching_readback() {
        let mut state = AudioState::new();
        let mut view = audio_view(Some("speaker"), 1, None);
        state
            .submit(
                &view,
                AudioDirection::Output,
                AudioScope::Login,
                AudioDeviceId::from("usb"),
                10,
            )
            .unwrap();
        // Duplicate request while pending is refused.
        assert!(state
            .submit(
                &view,
                AudioDirection::Output,
                AudioScope::Login,
                AudioDeviceId::from("usb"),
                11
            )
            .is_err());

        // Readback changes current without terminal revision: still waiting.
        view = audio_view(Some("usb"), 2, None);
        state.apply_readback(&view);
        assert!(state
            .route_state(AudioDirection::Output, AudioScope::Login)
            .unwrap()
            .pending
            .is_some());

        // Stale terminal revision ignored.
        view = audio_view(Some("usb"), 2, Some(1));
        state.apply_readback(&view);
        assert!(state
            .route_state(AudioDirection::Output, AudioScope::Login)
            .unwrap()
            .pending
            .is_some());

        // Matching terminal and current confirms.
        view = audio_view(Some("usb"), 3, Some(3));
        state.apply_readback(&view);
        let route = state
            .route_state(AudioDirection::Output, AudioScope::Login)
            .unwrap();
        assert!(route.pending.is_none());
        assert_eq!(route.notice.as_deref(), Some("已切换"));
    }

    #[test]
    fn audio_read_only_device_and_removed_target_are_distinguished() {
        let mut state = AudioState::new();
        let view = audio_view(Some("speaker"), 1, None);
        let error = state
            .submit(
                &view,
                AudioDirection::Output,
                AudioScope::Login,
                AudioDeviceId::from("readonly"),
                1,
            )
            .unwrap_err();
        assert_eq!(error, "无写权限");

        state
            .submit(
                &view,
                AudioDirection::Output,
                AudioScope::Login,
                AudioDeviceId::from("usb"),
                2,
            )
            .unwrap();
        let mut removed = audio_view(Some("speaker"), 2, None);
        removed.routes[0]
            .devices
            .retain(|device| device.id.as_str() != "usb");
        state.apply_readback(&removed);
        let route = state
            .route_state(AudioDirection::Output, AudioScope::Login)
            .unwrap();
        assert!(route.pending.is_none());
        assert!(route.error.as_deref().unwrap().contains("结果不明"));
    }

    #[test]
    fn audio_offline_keeps_last_observation_and_never_reports_success() {
        let mut state = AudioState::new();
        let view = audio_view(Some("speaker"), 1, None);
        state
            .submit(
                &view,
                AudioDirection::Output,
                AudioScope::Login,
                AudioDeviceId::from("usb"),
                1,
            )
            .unwrap();
        let mut offline = audio_view(Some("speaker"), 2, None);
        offline.routes[0].offline = true;
        state.apply_readback(&offline);
        let route = state
            .route_state(AudioDirection::Output, AudioScope::Login)
            .unwrap();
        assert!(route.error.as_deref().unwrap().contains("离线"));
        assert_eq!(route.notice.as_deref(), Some("上次观测"));
        assert_eq!(
            audio_last_observed_label(&offline.routes[0]).as_deref(),
            Some("上次观测：扬声器")
        );
    }

    fn brightness(
        value: u8,
        write: BrightnessWrite,
        revision: u64,
        terminal: Option<u64>,
    ) -> BrightnessView {
        BrightnessView {
            output_id: OutputId::from("builtin"),
            output_name: "内置屏".into(),
            value_percent: value,
            shared_effect: false,
            scope_label: "本登录".into(),
            read_authorized: true,
            write,
            write_reason: None,
            offline: false,
            revision,
            terminal_revision: terminal,
        }
    }

    #[test]
    fn brightness_requires_write_capability_and_terminal_readback() {
        let mut state = BrightnessState::new();
        let readonly = brightness(50, BrightnessWrite::ReadOnly, 1, None);
        assert!(state.submit(&readonly, 70, 1).is_err());

        let writable = brightness(
            50,
            BrightnessWrite::Writable {
                min: 10,
                max: 90,
                step: 10,
            },
            1,
            None,
        );
        let pending = state.submit(&writable, 73, 2).unwrap();
        assert_eq!(pending.target, 70);

        // Readback alone without terminal does not confirm.
        state.apply_readback(&brightness(
            70,
            BrightnessWrite::Writable {
                min: 10,
                max: 90,
                step: 10,
            },
            2,
            None,
        ));
        assert!(state.pending.is_some());

        // Terminal + matching value confirms.
        state.apply_readback(&brightness(
            70,
            BrightnessWrite::Writable {
                min: 10,
                max: 90,
                step: 10,
            },
            3,
            Some(3),
        ));
        assert!(state.pending.is_none());
        assert_eq!(state.notice.as_deref(), Some("已调整到 70%"));
    }

    #[test]
    fn brightness_revoked_or_offline_pending_reports_unknown_and_does_not_replay() {
        let mut state = BrightnessState::new();
        let writable = brightness(
            50,
            BrightnessWrite::Writable {
                min: 0,
                max: 100,
                step: 1,
            },
            1,
            None,
        );
        state.submit(&writable, 70, 1).unwrap();
        let mut offline = writable.clone();
        offline.revision = 2;
        offline.offline = true;
        state.apply_readback(&offline);
        assert!(state.pending.is_none());
        assert!(state.error.as_deref().unwrap().contains("结果不明"));
    }

    fn player(
        id: &str,
        state: PlaybackState,
        revision: u64,
        controllable: bool,
    ) -> MediaPlayerView {
        MediaPlayerView {
            id: MediaPlayerId::from(id),
            name: format!("播放器 {id}"),
            title: Some("曲目".into()),
            state,
            allowed_actions: vec![MediaAction::Play, MediaAction::Pause, MediaAction::Next],
            revision,
            controllable,
            read_only_reason: if controllable {
                None
            } else {
                Some("只读播放器".into())
            },
        }
    }

    fn media(players: Vec<MediaPlayerView>) -> MediaView {
        MediaView::Visible {
            players,
            capability_reason: None,
        }
    }

    #[test]
    fn media_action_only_confirms_on_same_player_and_ignores_other_players() {
        let mut state = MediaState::new();
        let view = media(vec![
            player("a", PlaybackState::Playing, 1, true),
            player("b", PlaybackState::Playing, 1, true),
        ]);
        state
            .submit(&view, &MediaPlayerId::from("a"), MediaAction::Pause, 1)
            .unwrap();

        // Player B changes state: must not confirm A.
        let other_changed = media(vec![
            player("a", PlaybackState::Playing, 1, true),
            player("b", PlaybackState::Paused, 2, true),
        ]);
        state.apply_readback(&other_changed);
        assert!(state.pending.is_some());

        // Player A exits: pending is cleared with a reason and nothing is
        // retried on B.
        let a_exited = media(vec![player("b", PlaybackState::Playing, 3, true)]);
        state.apply_readback(&a_exited);
        assert!(state.pending.is_none());
        assert!(state.error.as_deref().unwrap().contains("已退出"));
    }

    #[test]
    fn media_read_only_player_and_hidden_capability_are_refused() {
        let mut state = MediaState::new();
        let readonly = media(vec![player("a", PlaybackState::Playing, 1, false)]);
        let error = state
            .submit(&readonly, &MediaPlayerId::from("a"), MediaAction::Pause, 1)
            .unwrap_err();
        assert_eq!(error, "只读播放器");

        let hidden = MediaView::Hidden {
            reason: "无媒体能力".into(),
        };
        assert!(state
            .submit(&hidden, &MediaPlayerId::from("a"), MediaAction::Play, 2)
            .is_err());
    }

    fn capture(recording: RecordingState, attempt: CaptureAttempt) -> CaptureView {
        CaptureView {
            screenshot_capability: CaptureCapability::Available,
            recording_capability: CaptureCapability::Available,
            screenshot_attempt: attempt,
            screenshot_result: None,
            recording: RecordingView {
                state: recording,
                target: Some("内置屏".into()),
                started_at: None,
                revision: 1,
            },
            revision: 1,
        }
    }

    #[test]
    fn capture_stop_waits_for_stopped_state_and_does_not_claim_success_early() {
        let mut state = CaptureState::new();
        let recording = capture(RecordingState::Recording, CaptureAttempt::Idle);
        state.request_stop_recording(&recording, 5).unwrap();

        let pending = capture(RecordingState::StopPending, CaptureAttempt::Idle);
        state.apply_readback(&pending);
        assert_eq!(state.notice.as_deref(), Some("停止待核对"));
        assert!(state.stop_pending.is_some());

        let stopped = capture(RecordingState::Stopped, CaptureAttempt::Idle);
        state.apply_readback(&stopped);
        assert_eq!(state.notice.as_deref(), Some("已停止"));
        assert!(state.stop_pending.is_none());
    }

    #[test]
    fn capture_unavailable_keeps_reason_and_other_entry_available() {
        let mut view = capture(RecordingState::Idle, CaptureAttempt::Idle);
        view.recording_capability = CaptureCapability::Disabled("录制端未就绪".into());
        let mut state = CaptureState::new();
        assert_eq!(state.request_recording(&view).unwrap_err(), "录制端未就绪");
        assert!(state.request_screenshot(&view).is_ok());
        assert_eq!(recording_status(&view), "不可用：录制端未就绪");
    }

    fn sharing(id: &str, mode: SharingMode, controllable: bool) -> SharingView {
        SharingView {
            id: SharingId::from(id),
            kind: SharingKind::RemoteAssist,
            source_name: "工作站 A".into(),
            mode,
            stop_revision: 4,
            stop_action_label: "停止本次共享".into(),
            controllable,
            stop_unavailable_reason: if controllable {
                None
            } else {
                Some("无停止权限".into())
            },
        }
    }

    #[test]
    fn sharing_summary_collapses_multiple_modes_without_seat_names() {
        assert!(sharing_summary(&[]).is_none());
        let single = sharing_summary(&[sharing("a", SharingMode::CoControl, true)]).unwrap();
        assert_eq!(single.description(), "共同控制中");
        assert_eq!(single.icon, SharingIcon::CoControl);

        let mixed = sharing_summary(&[
            sharing("a", SharingMode::CoControl, true),
            sharing("b", SharingMode::ViewOnly, true),
        ])
        .unwrap();
        assert!(mixed.multiple);
        assert_eq!(mixed.icon, SharingIcon::Multiple);
        assert_eq!(mixed.description(), "多种共享状态：共同控制中、仅观看");
    }

    #[test]
    fn sharing_stop_waits_until_row_disappears_from_authoritative_list() {
        let mut state = SharingState::new();
        let row = sharing("remote", SharingMode::CoControl, true);
        state.request_stop(&row, 1).unwrap();
        // Still listed after accepted: not stopped yet.
        state.apply_readback(std::slice::from_ref(&row));
        assert!(state.stopped.is_empty());
        // Disappears: confirmed stopped.
        state.apply_readback(&[]);
        assert!(state.stopped.contains(&row.id));
        assert!(state.pending.is_none());
    }

    #[test]
    fn sound_settings_entry_is_always_disabled_in_this_version() {
        let view = capture(RecordingState::Idle, CaptureAttempt::Idle);
        assert_eq!(
            sound_settings_entry(&view),
            Err(SOUND_SETTINGS_UNAVAILABLE.into())
        );
    }
}
