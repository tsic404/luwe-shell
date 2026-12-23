//! Window activation and workspace switching eligibility (C-77, C-78, C-79).

use crate::ids::{AppId, OutputId, WindowId, WorkspaceId};
use crate::model::{LayoutView, WindowView, WorkspaceScope, WorkspaceView};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WindowEligibility {
    Executable,
    ReadOnly { reason: String },
}

impl WindowEligibility {
    pub fn is_executable(&self) -> bool {
        matches!(self, WindowEligibility::Executable)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            WindowEligibility::Executable => None,
            WindowEligibility::ReadOnly { reason } => Some(reason.as_str()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub window_id: WindowId,
    pub generation: u64,
    pub app_id: AppId,
    pub title: String,
    pub app_name: String,
    pub workspace_id: WorkspaceId,
    pub workspace_name: String,
    pub output_id: OutputId,
    pub output_name: String,
    pub minimized: bool,
    pub hidden: bool,
    pub paused: bool,
    pub focused: bool,
    pub eligibility: WindowEligibility,
}

impl WindowEntry {
    pub fn accessible_label(&self) -> String {
        format!(
            "{}，{}，{}，{}",
            self.title, self.app_name, self.workspace_name, self.output_name
        )
    }
}

fn output_authorized(layout: &LayoutView, output_id: &OutputId) -> bool {
    layout
        .outputs
        .iter()
        .find(|output| &output.id == output_id)
        .is_some_and(|output| output.enabled && output.authorized)
}

/// Evaluates whether activating a specific window may be submitted (C-77).
///
/// Global scope compares the global current workspace; per-output scope
/// compares the target output's current workspace, never the initiating
/// output's. Minimized, occluded and paused windows remain executable; hidden
/// windows and unknown eligibility are read-only.
pub fn evaluate_window(window: &WindowView, layout: &LayoutView) -> WindowEligibility {
    if window.generation != layout.view.generation {
        return WindowEligibility::ReadOnly {
            reason: "窗口引用已过期，请重新读取".into(),
        };
    }
    if !output_authorized(layout, &window.output_id) {
        return WindowEligibility::ReadOnly {
            reason: "目标输出未获本席授权".into(),
        };
    }
    let Some(workspace) = layout.workspace(window.workspace_id.as_str()) else {
        return WindowEligibility::ReadOnly {
            reason: "窗口所属工作区已不存在".into(),
        };
    };
    let current = layout.current_workspace_for(&window.activation_scope);
    if current != Some(&window.workspace_id) {
        return WindowEligibility::ReadOnly {
            reason: if workspace.switchable {
                "请先切换到对应工作区再选择窗口".into()
            } else {
                "目标工作区不可切换".into()
            },
        };
    }
    if window.hidden {
        return WindowEligibility::ReadOnly {
            reason: "窗口已隐藏".into(),
        };
    }
    if !window.activatable {
        return WindowEligibility::ReadOnly {
            reason: window
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "无法确认激活资格".into()),
        };
    }
    WindowEligibility::Executable
}

/// Windows the current login/seat may read, in projection order. Windows
/// without read permission never appear, not even as read-only rows.
pub fn selectable_windows(layout: &LayoutView) -> Vec<WindowEntry> {
    layout
        .windows
        .iter()
        .filter(|window| window.readable)
        .map(|window| {
            let workspace_name = layout
                .workspace(window.workspace_id.as_str())
                .map(|workspace| workspace.name.clone())
                .unwrap_or_else(|| "未知工作区".into());
            let output_name = layout
                .output(window.output_id.as_str())
                .map(|output| output.name.clone())
                .unwrap_or_else(|| "未知输出".into());
            WindowEntry {
                window_id: window.id.clone(),
                generation: window.generation,
                app_id: window.app_id.clone(),
                title: window
                    .title
                    .clone()
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| "未命名窗口".into()),
                app_name: window.app_name.clone(),
                workspace_id: window.workspace_id.clone(),
                workspace_name,
                output_id: window.output_id.clone(),
                output_name,
                minimized: window.minimized,
                hidden: window.hidden,
                paused: window.paused,
                focused: window.focused || layout.focused_window.as_ref() == Some(&window.id),
                eligibility: evaluate_window(window, layout),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceEligibility {
    Current,
    Switchable,
    ReadOnly { reason: String },
}

impl WorkspaceEligibility {
    pub fn can_switch(&self) -> bool {
        matches!(self, WorkspaceEligibility::Switchable)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            WorkspaceEligibility::ReadOnly { reason } => Some(reason.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub workspace_id: WorkspaceId,
    pub name: String,
    pub short_marker: String,
    pub scope_label: String,
    pub active: bool,
    /// `None` means the count is unknown and must be omitted, never shown as 0.
    pub window_count: Option<u32>,
    pub eligibility: WorkspaceEligibility,
}

pub fn workspace_scope_label(layout: &LayoutView, scope: &WorkspaceScope) -> String {
    match scope {
        WorkspaceScope::Global => "全局".into(),
        WorkspaceScope::PerOutput(output_id) => layout
            .output(output_id.as_str())
            .map(|output| output.name.clone())
            .unwrap_or_else(|| "未知输出".into()),
    }
}

pub fn evaluate_workspace(workspace: &WorkspaceView, layout: &LayoutView) -> WorkspaceEligibility {
    let current = layout.current_workspace_for(&workspace.scope);
    if workspace.active || current == Some(&workspace.id) {
        return WorkspaceEligibility::Current;
    }
    if !workspace.switchable {
        return WorkspaceEligibility::ReadOnly {
            reason: workspace
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "该工作区不可切换".into()),
        };
    }
    WorkspaceEligibility::Switchable
}

/// Workspace list from one coherent projection (C-78). Names, order, current
/// state, scope and counts all come from the same view.
pub fn workspace_entries(layout: &LayoutView) -> Vec<WorkspaceEntry> {
    layout
        .workspaces
        .iter()
        .map(|workspace| WorkspaceEntry {
            workspace_id: workspace.id.clone(),
            name: workspace.name.clone(),
            short_marker: workspace.short_marker.clone(),
            scope_label: workspace_scope_label(layout, &workspace.scope),
            active: workspace.active,
            window_count: workspace.window_count,
            eligibility: evaluate_workspace(workspace, layout),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetOutcome {
    /// Still waiting for the authoritative view to confirm the target.
    Waiting,
    /// The authoritative view confirmed the target.
    Confirmed,
    /// The target disappeared, lost permission or the view generation moved.
    TargetLost(String),
}

/// Tracks the shell's preselected window until a coherent view confirms it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowSelection {
    selected: Option<(WindowId, u64)>,
    awaiting: Option<(WindowId, u64)>,
    notice: Option<String>,
}

impl WindowSelection {
    pub fn selected(&self) -> Option<&WindowId> {
        self.selected.as_ref().map(|(id, _)| id)
    }

    pub fn awaiting(&self) -> Option<&WindowId> {
        self.awaiting.as_ref().map(|(id, _)| id)
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Moves the keyboard selection without submitting anything.
    pub fn preselect(&mut self, entry: &WindowEntry) {
        if self.awaiting.is_some() {
            return;
        }
        self.selected = Some((entry.window_id.clone(), entry.generation));
        self.notice = None;
    }

    /// Attempts confirmation of the focused row. Read-only rows return their
    /// reason and never submit the previously preselected row.
    pub fn attempt_confirm(&mut self, entry: &WindowEntry) -> Result<(WindowId, u64), String> {
        if let Some(reason) = entry.eligibility.reason() {
            self.notice = Some(reason.to_string());
            return Err(reason.to_string());
        }
        if self.awaiting.is_some() {
            return Err("正在等待窗口确认".into());
        }
        let target = (entry.window_id.clone(), entry.generation);
        self.selected = Some(target.clone());
        self.awaiting = Some(target.clone());
        self.notice = None;
        Ok(target)
    }

    /// Applies a new authoritative layout. A vanished target clears both the
    /// selection and the pending request; no neighbour is chosen.
    pub fn refresh(&mut self, layout: &LayoutView) -> TargetOutcome {
        if let Some((id, generation)) = self.awaiting.clone() {
            let exists = layout.windows.iter().any(|window| {
                window.id == id && window.generation == generation && window.readable
            });
            if !exists || generation != layout.view.generation {
                self.awaiting = None;
                if self.selected.as_ref().map(|(id, _)| id) == Some(&id) {
                    self.selected = None;
                }
                let reason = "目标窗口已失效，请重新选择".to_string();
                self.notice = Some(reason.clone());
                return TargetOutcome::TargetLost(reason);
            }
            if layout.focused_window.as_ref() == Some(&id) {
                self.awaiting = None;
                self.selected = None;
                self.notice = None;
                return TargetOutcome::Confirmed;
            }
            return TargetOutcome::Waiting;
        }
        if let Some((id, generation)) = self.selected.clone() {
            let exists = layout.windows.iter().any(|window| {
                window.id == id && window.generation == generation && window.readable
            });
            if !exists || generation != layout.view.generation {
                self.selected = None;
                let reason = "目标窗口已失效，请重新选择".to_string();
                self.notice = Some(reason.clone());
                return TargetOutcome::TargetLost(reason);
            }
        }
        TargetOutcome::Waiting
    }

    pub fn reset(&mut self) {
        self.selected = None;
        self.awaiting = None;
        self.notice = None;
    }
}

/// Tracks a workspace switch wish until the same view confirms it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceSelection {
    selected: Option<(WorkspaceId, u64)>,
    awaiting: Option<(WorkspaceId, u64)>,
    notice: Option<String>,
}

impl WorkspaceSelection {
    pub fn selected(&self) -> Option<&WorkspaceId> {
        self.selected.as_ref().map(|(id, _)| id)
    }

    pub fn awaiting(&self) -> Option<&WorkspaceId> {
        self.awaiting.as_ref().map(|(id, _)| id)
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn preselect(&mut self, entry: &WorkspaceEntry) {
        if self.awaiting.is_some() {
            return;
        }
        self.selected = Some((entry.workspace_id.clone(), 0));
        self.notice = None;
    }

    pub fn attempt_confirm(
        &mut self,
        entry: &WorkspaceEntry,
        generation: u64,
    ) -> Result<(WorkspaceId, u64), String> {
        match &entry.eligibility {
            WorkspaceEligibility::Switchable => {
                if self.awaiting.is_some() {
                    return Err("正在等待工作区切换确认".into());
                }
                let target = (entry.workspace_id.clone(), generation);
                self.selected = Some(target.clone());
                self.awaiting = Some(target.clone());
                self.notice = None;
                Ok(target)
            }
            WorkspaceEligibility::Current => Err("已经是当前工作区".into()),
            WorkspaceEligibility::ReadOnly { reason } => {
                self.notice = Some(reason.clone());
                Err(reason.clone())
            }
        }
    }

    pub fn refresh(&mut self, layout: &LayoutView) -> TargetOutcome {
        if let Some((id, generation)) = self.awaiting.clone() {
            let workspace = layout.workspace(id.as_str());
            let valid = generation == layout.view.generation
                && workspace.is_some_and(|workspace| workspace.active);
            if workspace.is_none() || generation != layout.view.generation {
                self.awaiting = None;
                if self.selected.as_ref().map(|(id, _)| id) == Some(&id) {
                    self.selected = None;
                }
                let reason = "目标工作区已失效，请重新读取".to_string();
                self.notice = Some(reason.clone());
                return TargetOutcome::TargetLost(reason);
            }
            if valid {
                self.awaiting = None;
                self.selected = None;
                self.notice = None;
                return TargetOutcome::Confirmed;
            }
            return TargetOutcome::Waiting;
        }
        if let Some((id, generation)) = self.selected.clone() {
            let exists = layout.workspace(id.as_str()).is_some();
            if !exists || generation != layout.view.generation {
                self.selected = None;
                let reason = "目标工作区已失效，请重新读取".to_string();
                self.notice = Some(reason.clone());
                return TargetOutcome::TargetLost(reason);
            }
        }
        TargetOutcome::Waiting
    }

    pub fn reset(&mut self) {
        self.selected = None;
        self.awaiting = None;
        self.notice = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{AppId, ViewRef};
    use crate::model::{OutputView, Size, WindowView, WorkspaceView};

    fn output(id: &str, authorized: bool) -> OutputView {
        OutputView {
            id: OutputId::from(id),
            name: format!("屏幕 {id}"),
            logical_size: Size::new(1280.0, 800.0),
            scale: 1.0,
            enabled: true,
            authorized,
        }
    }

    fn workspace(id: &str, name: &str, scope: WorkspaceScope, active: bool) -> WorkspaceView {
        WorkspaceView {
            id: WorkspaceId::from(id),
            name: name.into(),
            short_marker: "•".into(),
            scope,
            active,
            switchable: true,
            read_only_reason: None,
            window_count: Some(1),
        }
    }

    fn window(
        id: &str,
        title: &str,
        workspace: &str,
        output: &str,
        scope: WorkspaceScope,
    ) -> WindowView {
        WindowView {
            id: WindowId::from(id),
            title: Some(title.into()),
            app_id: AppId::from("terminal"),
            app_name: "终端".into(),
            workspace_id: WorkspaceId::from(workspace),
            output_id: OutputId::from(output),
            activation_scope: scope,
            minimized: false,
            hidden: false,
            paused: false,
            focused: false,
            readable: true,
            activatable: true,
            read_only_reason: None,
            generation: 1,
        }
    }

    fn layout(scope: WorkspaceScope) -> LayoutView {
        let workspaces = match &scope {
            WorkspaceScope::Global => vec![
                workspace("work", "工作", WorkspaceScope::Global, true),
                workspace("read", "阅读", WorkspaceScope::Global, false),
            ],
            WorkspaceScope::PerOutput(_) => vec![
                workspace("work", "工作", scope.clone(), true),
                workspace("read", "阅读", scope.clone(), false),
                workspace(
                    "a2-read",
                    "阅读",
                    WorkspaceScope::PerOutput(OutputId::from("a2")),
                    true,
                ),
            ],
        };
        LayoutView {
            view: ViewRef::new(1, 10),
            outputs: vec![output("a1", true), output("a2", true)],
            workspaces,
            windows: Vec::new(),
            focused_window: None,
            current_workspace: Some(WorkspaceId::from("work")),
            per_output_current: match &scope {
                WorkspaceScope::Global => Vec::new(),
                WorkspaceScope::PerOutput(_) => vec![
                    (OutputId::from("a1"), WorkspaceId::from("work")),
                    (OutputId::from("a2"), WorkspaceId::from("a2-read")),
                ],
            },
            primary_output: Some(OutputId::from("a1")),
            placeholders: Vec::new(),
        }
    }

    #[test]
    fn current_workspace_and_unhidden_windows_are_executable() {
        let mut layout = layout(WorkspaceScope::Global);
        let mut w = window("w1", "终端", "work", "a1", WorkspaceScope::Global);
        w.minimized = true;
        w.paused = true;
        layout.windows.push(w.clone());
        assert_eq!(evaluate_window(&w, &layout), WindowEligibility::Executable);

        // A window on another authorized output in the same global workspace is
        // executable without switching workspaces.
        let on_a2 = window("w2", "文件", "work", "a2", WorkspaceScope::Global);
        assert_eq!(
            evaluate_window(&on_a2, &layout),
            WindowEligibility::Executable
        );
    }

    #[test]
    fn split_scope_uses_target_output_current_workspace() {
        let layout = layout(WorkspaceScope::PerOutput(OutputId::from("a2")));
        // A2 currently shows 阅读; a window there in 阅读 is executable even
        // though A1 shows 工作.
        let in_a2_read = window(
            "w1",
            "终端",
            "a2-read",
            "a2",
            WorkspaceScope::PerOutput(OutputId::from("a2")),
        );
        assert_eq!(
            evaluate_window(&in_a2_read, &layout),
            WindowEligibility::Executable
        );

        // A window on A2 in 工作 is not current there, even though it shares
        // the name with A1's current workspace.
        let in_a2_work = window(
            "w2",
            "终端",
            "work",
            "a2",
            WorkspaceScope::PerOutput(OutputId::from("a2")),
        );
        let eligibility = evaluate_window(&in_a2_work, &layout);
        assert!(!eligibility.is_executable());
        assert!(eligibility.reason().unwrap().contains("工作区"));
    }

    #[test]
    fn hidden_unauthorized_stale_and_unknown_are_read_only() {
        let mut layout = layout(WorkspaceScope::Global);
        let mut hidden = window("w1", "终端", "work", "a1", WorkspaceScope::Global);
        hidden.hidden = true;
        assert!(!evaluate_window(&hidden, &layout).is_executable());

        let mut unknown = window("w2", "终端", "work", "a1", WorkspaceScope::Global);
        unknown.activatable = false;
        assert!(!evaluate_window(&unknown, &layout).is_executable());

        let mut stale = window("w3", "终端", "work", "a1", WorkspaceScope::Global);
        stale.generation = 0;
        assert!(!evaluate_window(&stale, &layout).is_executable());

        layout.outputs[1].authorized = false;
        let on_unauthorized = window("w4", "终端", "work", "a2", WorkspaceScope::Global);
        assert!(!evaluate_window(&on_unauthorized, &layout).is_executable());
    }

    #[test]
    fn unreadable_windows_are_not_listed_and_read_only_rows_keep_reason() {
        let mut layout = layout(WorkspaceScope::Global);
        let mut readable = window("w1", "", "work", "a1", WorkspaceScope::Global);
        readable.activatable = false;
        readable.read_only_reason = Some("合成器未确认激活资格".into());
        let unreadable = WindowView {
            readable: false,
            ..window("w2", "秘密", "work", "a1", WorkspaceScope::Global)
        };
        layout.windows = vec![readable, unreadable];
        let entries = selectable_windows(&layout);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].title, "未命名窗口");
        assert_eq!(
            entries[0].eligibility.reason(),
            Some("合成器未确认激活资格")
        );
    }

    #[test]
    fn window_confirmation_waits_for_focus_and_clears_when_target_vanishes() {
        let mut layout = layout(WorkspaceScope::Global);
        layout
            .windows
            .push(window("w1", "W1", "work", "a1", WorkspaceScope::Global));
        layout
            .windows
            .push(window("w2", "W2", "work", "a1", WorkspaceScope::Global));
        let entries = selectable_windows(&layout);
        let mut selection = WindowSelection::default();
        selection.preselect(&entries[0]);
        assert_eq!(selection.selected().map(|id| id.as_str()), Some("w1"));
        let target = selection.attempt_confirm(&entries[0]).unwrap();
        assert_eq!(target.0.as_str(), "w1");

        // Accepted but not yet focused: still waiting.
        assert_eq!(selection.refresh(&layout), TargetOutcome::Waiting);

        // Target removed, W1 takes the old position: selection clears and does
        // not jump to the neighbour.
        layout.windows.retain(|w| w.id.as_str() != "w1");
        layout
            .windows
            .push(window("w3", "W3", "work", "a1", WorkspaceScope::Global));
        let outcome = selection.refresh(&layout);
        assert!(matches!(outcome, TargetOutcome::TargetLost(_)));
        assert!(selection.selected().is_none());
        assert!(selection.awaiting().is_none());
    }

    #[test]
    fn read_only_row_confirmation_does_not_submit_previous_selection() {
        let mut layout = layout(WorkspaceScope::Global);
        layout
            .windows
            .push(window("w1", "W1", "work", "a1", WorkspaceScope::Global));
        let mut other_workspace = window("w2", "W2", "read", "a1", WorkspaceScope::Global);
        other_workspace.readable = true;
        layout.windows.push(other_workspace);
        let entries = selectable_windows(&layout);
        let mut selection = WindowSelection::default();
        selection.preselect(&entries[0]);
        let error = selection.attempt_confirm(&entries[1]).unwrap_err();
        assert!(error.contains("工作区"));
        assert!(selection.awaiting().is_none());
    }

    #[test]
    fn same_title_windows_never_guess_neighbour_after_target_closes_or_stale_receipt() {
        let mut layout = layout(WorkspaceScope::Global);
        layout.view.generation = 4;
        let mut first = window(
            "w-doc-1",
            "未命名文档",
            "work",
            "a1",
            WorkspaceScope::Global,
        );
        first.generation = 4;
        let mut second = window(
            "w-doc-2",
            "未命名文档",
            "work",
            "a1",
            WorkspaceScope::Global,
        );
        second.generation = 4;
        layout.windows.push(first);
        layout.windows.push(second);

        let entries = selectable_windows(&layout);
        let mut selection = WindowSelection::default();
        selection.preselect(&entries[1]);
        assert_eq!(selection.selected().map(|id| id.as_str()), Some("w-doc-2"));
        assert_eq!(layout.focused_window, None);

        // Target window closes before confirmation, then a stale receipt arrives.
        layout.windows.retain(|w| w.id.as_str() != "w-doc-2");
        let lost = selection.refresh(&layout);
        assert!(matches!(lost, TargetOutcome::TargetLost(_)));
        assert!(selection.selected().is_none());

        // A stale-generation entry for the surviving same-title window is read-only.
        let mut stale_first = entries[0].clone();
        stale_first.generation = 3;
        let mut stale_view = layout.windows[0].clone();
        stale_view.generation = 3;
        assert!(!evaluate_window(&stale_view, &layout).is_executable());

        // Re-selecting the first window and confirming with contemporary focus succeeds.
        let fresh_entries = selectable_windows(&layout);
        assert_eq!(fresh_entries.len(), 1);
        selection.preselect(&fresh_entries[0]);
        let target = selection
            .attempt_confirm(&fresh_entries[0])
            .expect("confirm first");
        assert_eq!(target.0.as_str(), "w-doc-1");
        assert_eq!(selection.refresh(&layout), TargetOutcome::Waiting);
        layout.focused_window = Some(WindowId::from("w-doc-1"));
        assert_eq!(selection.refresh(&layout), TargetOutcome::Confirmed);
    }

    #[test]
    fn workspace_switch_confirms_only_after_active_changes() {
        let mut layout = layout(WorkspaceScope::Global);
        let entries = workspace_entries(&layout);
        assert_eq!(entries[0].eligibility, WorkspaceEligibility::Current);
        assert_eq!(entries[1].eligibility, WorkspaceEligibility::Switchable);

        let mut selection = WorkspaceSelection::default();
        selection.preselect(&entries[1]);
        selection
            .attempt_confirm(&entries[1], layout.view.generation)
            .unwrap();
        // Accepted, active marker still points at 工作.
        assert_eq!(selection.refresh(&layout), TargetOutcome::Waiting);

        layout.workspaces[0].active = false;
        layout.workspaces[1].active = true;
        assert_eq!(selection.refresh(&layout), TargetOutcome::Confirmed);
        assert!(selection.awaiting().is_none());
    }

    #[test]
    fn unknown_window_count_stays_absent() {
        let mut layout = layout(WorkspaceScope::Global);
        layout.workspaces[0].window_count = None;
        let entries = workspace_entries(&layout);
        assert_eq!(entries[0].window_count, None);
    }
}
