//! User intentions emitted by the shell towards authority owners.
//!
//! The shell never applies these changes locally. Each intent carries the
//! login/seat binding and the authoritative revision it was formed against so
//! the owner can reject stale or cross-seat requests.

use crate::ids::{
    AppId, AudioDeviceId, LoginRef, MediaPlayerId, OutputId, SeatRef, SettingsSubpanelId,
    SharingId, ViewRef, WindowRef, WorkspaceRef,
};
use crate::model::{
    AppIdentity, AudioDirection, AudioScope, CaptureCapability, MediaAction, SessionActionKind,
    SharingMode,
};

/// The login/seat scope the user interacted in. A locked or unauthorized seat
/// cannot produce a new intent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InteractionContext {
    pub login: LoginRef,
    pub seat: SeatRef,
    pub view: ViewRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKind {
    Screenshot,
    Recording,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopCreateKind {
    File,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelApplyScope {
    ThisLogin,
    DefaultForFutureLogins,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FocusTarget {
    Window(WindowRef),
    Output(OutputId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Intent {
    LaunchApp {
        context: InteractionContext,
        app_id: AppId,
        request_id: u64,
    },
    SetPinned {
        context: InteractionContext,
        app_id: AppId,
        pinned: bool,
    },
    ActivateWindow {
        context: InteractionContext,
        window: WindowRef,
    },
    SwitchWorkspace {
        context: InteractionContext,
        workspace: WorkspaceRef,
    },
    ReturnFocus {
        context: InteractionContext,
        target: FocusTarget,
    },
    SubmitAudioRoute {
        context: InteractionContext,
        direction: AudioDirection,
        scope: AudioScope,
        device: AudioDeviceId,
        expected_revision: u64,
        request_id: u64,
    },
    SubmitBrightness {
        context: InteractionContext,
        output: OutputId,
        target_percent: u8,
        expected_revision: u64,
        request_id: u64,
    },
    MediaAction {
        context: InteractionContext,
        player: MediaPlayerId,
        action: MediaAction,
        expected_revision: u64,
        request_id: u64,
    },
    StartCapture {
        context: InteractionContext,
        kind: CaptureKind,
        request_id: u64,
    },
    StopRecording {
        context: InteractionContext,
        expected_revision: u64,
        request_id: u64,
    },
    StopSharing {
        context: InteractionContext,
        sharing: SharingId,
        mode: SharingMode,
        expected_revision: u64,
        request_id: u64,
    },
    DesktopCreate {
        context: InteractionContext,
        kind: DesktopCreateKind,
        name: String,
    },
    DesktopPaste {
        context: InteractionContext,
        sources: Vec<String>,
    },
    EmptyTrash {
        context: InteractionContext,
        expected_revision: u64,
    },
    OpenFiles {
        context: InteractionContext,
        location: String,
    },
    OpenSettingsSubpanel {
        context: InteractionContext,
        subpanel: SettingsSubpanelId,
    },
    OpenSettings {
        context: InteractionContext,
    },
    OpenWallpaperSettings {
        context: InteractionContext,
    },
    OpenDisplaySettings {
        context: InteractionContext,
    },
    ApplyPanelPreferences {
        context: InteractionContext,
        edge: crate::model::PanelEdge,
        thickness: crate::model::PanelThickness,
        auto_hide: bool,
        scope: crate::model::PanelScope,
        apply: PanelApplyScope,
    },
    SessionAction {
        context: InteractionContext,
        action: SessionActionKind,
    },
    SetDndManual {
        context: InteractionContext,
        manual: bool,
    },
    SetBannerEnabled {
        context: InteractionContext,
        app: AppIdentity,
        enabled: bool,
    },
    ClearNotification {
        id: u64,
    },
    InvokeNotificationAction {
        id: u64,
        sender: AppIdentity,
        action_key: String,
    },
    OpenNotificationPrivacySettings {
        context: InteractionContext,
    },
    RequestScreenshotCapture {
        context: InteractionContext,
        request_id: u64,
    },
    OpenScreenshot {
        context: InteractionContext,
        location: String,
    },
    /// Kept for tests and diagnostics: the shell refuses to emit intents when
    /// the login is locked or the seat lost presentation authority.
    Refused {
        reason: String,
    },
}

impl Intent {
    pub fn label(&self) -> String {
        match self {
            Intent::LaunchApp { app_id, .. } => format!("启动应用 {app_id}"),
            Intent::SetPinned { app_id, pinned, .. } => {
                format!("{}固定 {app_id}", if *pinned { "" } else { "取消" })
            }
            Intent::ActivateWindow { window, .. } => format!("激活窗口 {}", window.window_id),
            Intent::SwitchWorkspace { workspace, .. } => {
                format!("切换工作区 {}", workspace.workspace_id)
            }
            Intent::ReturnFocus { .. } => "归还焦点".into(),
            Intent::SubmitAudioRoute { device, .. } => format!("切换音频设备 {device}"),
            Intent::SubmitBrightness { output, .. } => format!("调整亮度 {output}"),
            Intent::MediaAction { action, .. } => format!("媒体动作 {action:?}"),
            Intent::StartCapture { kind, .. } => format!("开始捕获 {kind:?}"),
            Intent::StopRecording { .. } => "停止录屏".into(),
            Intent::StopSharing { sharing, .. } => format!("停止共享 {sharing}"),
            Intent::DesktopCreate { name, .. } => format!("新建 {name}"),
            Intent::DesktopPaste { .. } => "粘贴文件".into(),
            Intent::EmptyTrash { .. } => "清空回收站".into(),
            Intent::OpenFiles { location, .. } => format!("打开文件位置 {location}"),
            Intent::OpenSettingsSubpanel { subpanel, .. } => format!("打开设置子面板 {subpanel}"),
            Intent::OpenSettings { .. } => "打开设置".into(),
            Intent::OpenWallpaperSettings { .. } => "打开壁纸设置".into(),
            Intent::OpenDisplaySettings { .. } => "打开显示设置".into(),
            Intent::ApplyPanelPreferences { .. } => "应用面板偏好".into(),
            Intent::SessionAction { action, .. } => format!("会话动作 {action:?}"),
            Intent::SetDndManual { manual, .. } => format!("手动勿扰 {manual}"),
            Intent::SetBannerEnabled { enabled, .. } => format!("应用横幅 {enabled}"),
            Intent::ClearNotification { id } => format!("清除通知 {id}"),
            Intent::InvokeNotificationAction { action_key, .. } => {
                format!("通知动作 {action_key}")
            }
            Intent::OpenNotificationPrivacySettings { .. } => "打开通知与隐私".into(),
            Intent::RequestScreenshotCapture { .. } => "请求截图".into(),
            Intent::OpenScreenshot { .. } => "打开截图".into(),
            Intent::Refused { reason } => format!("已拒绝：{reason}"),
        }
    }

    pub fn is_refused(&self) -> bool {
        matches!(self, Intent::Refused { .. })
    }
}

/// Capture capability helpers shared by the UI.
pub fn capture_reason(capability: &CaptureCapability) -> Option<&str> {
    match capability {
        CaptureCapability::Available => None,
        CaptureCapability::Disabled(reason) => Some(reason.as_str()),
    }
}
