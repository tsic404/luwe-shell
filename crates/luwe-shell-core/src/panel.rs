//! Panel geometry, taskbar layout, collapse and overflow (C-64 .. C-66, C-84).

use crate::ids::{AppId, OutputId, WindowId};
use crate::model::{
    LayoutView, OutputView, PanelEdge, PanelPlacement, PanelPreferences, PanelScope,
    PanelThickness, Rect, Size,
};

/// Standard panel thickness fixed by C-84 (includes the 1 logical pixel border).
pub const STANDARD_PANEL_PX: f64 = 48.0;

/// Thin and wide panel thicknesses fixed by C-64
/// (`tsic/lume-design@1a1e677`): thin 44, standard 48 (from C-84) and wide 64
/// logical pixels, including the border.
pub const THIN_PANEL_PX: f64 = 44.0;
pub const WIDE_PANEL_PX: f64 = 64.0;

pub fn thickness_px(thickness: PanelThickness) -> f64 {
    match thickness {
        PanelThickness::Thin => THIN_PANEL_PX,
        PanelThickness::Standard => STANDARD_PANEL_PX,
        PanelThickness::Wide => WIDE_PANEL_PX,
    }
}

/// Logical rectangle occupied by a panel on an output.
pub fn panel_rect(output: Size, edge: PanelEdge, thickness_px: f64) -> Rect {
    match edge {
        PanelEdge::Top => Rect::new(0.0, 0.0, output.width, thickness_px),
        PanelEdge::Bottom => Rect::new(
            0.0,
            (output.height - thickness_px).max(0.0),
            output.width,
            thickness_px,
        ),
        PanelEdge::Left => Rect::new(0.0, 0.0, thickness_px, output.height),
        PanelEdge::Right => Rect::new(
            (output.width - thickness_px).max(0.0),
            0.0,
            thickness_px,
            output.height,
        ),
    }
}

/// Candidate panel strip inside a schematic preview screen box (C-64).
///
/// The represented output rectangle and its strip scale uniformly to the
/// preview box, so the strip thickness is `s × t` for the scale `s` between
/// the two rectangles. `preview_box` is the screen box representing `output`.
pub fn preview_strip_rect(
    output: Size,
    preview_box: Size,
    edge: PanelEdge,
    thickness: PanelThickness,
) -> Rect {
    if output.width <= 0.0 || output.height <= 0.0 {
        return Rect::new(0.0, 0.0, 0.0, 0.0);
    }
    let scale = (preview_box.width / output.width)
        .min(preview_box.height / output.height)
        .max(0.0);
    let strip = thickness_px(thickness) * scale;
    match edge {
        PanelEdge::Top => Rect::new(0.0, 0.0, preview_box.width, strip),
        PanelEdge::Bottom => Rect::new(
            0.0,
            (preview_box.height - strip).max(0.0),
            preview_box.width,
            strip,
        ),
        PanelEdge::Left => Rect::new(0.0, 0.0, strip, preview_box.height),
        PanelEdge::Right => Rect::new(
            (preview_box.width - strip).max(0.0),
            0.0,
            strip,
            preview_box.height,
        ),
    }
}

/// Fixed taskbar spacing from C-84 (logical pixels).
pub const EDGE_MARGIN: f64 = 8.0;
pub const GROUP_INWARD_GAP: f64 = 8.0;
pub const TASK_ITEM_WIDTH: f64 = 40.0;
pub const TASK_ITEM_GAP: f64 = 4.0;
pub const SHARED_STATUS_EXTRA: f64 = 48.0;
pub const LEFT_GROUP_MIN: f64 = 96.0;
pub const RIGHT_GROUP_MIN: f64 = 144.0;
pub const PANEL_AUTOHIDE_HOT_ZONE: f64 = 2.0;

/// Widths of the two panel entry groups at each collapse step.
///
/// Index 0: all labels visible. Index 1: workspace name collapsed. Index 2:
/// clock date collapsed too. Index 3: launch text collapsed too.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarMetrics {
    pub left: [f64; 4],
    pub right: [f64; 4],
}

impl TaskbarMetrics {
    /// Metrics after every collapsible label is hidden, as fixed by
    /// TC-tech-107: left 96, right 144 (plus 48 when the shared entry exists).
    pub fn collapsed() -> Self {
        Self {
            left: [LEFT_GROUP_MIN; 4],
            right: [RIGHT_GROUP_MIN; 4],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchState {
    Submitted,
    ProcessStarted,
    FirstWindowConfirmed,
    FirstWindowFocused,
    Failed(String),
    UnconfirmedTimeout,
}

impl LaunchState {
    pub fn label(&self) -> &'static str {
        match self {
            LaunchState::Submitted => "启动中",
            LaunchState::ProcessStarted => "已启动，未确认窗口",
            LaunchState::FirstWindowConfirmed => "首窗已出现",
            LaunchState::FirstWindowFocused => "首窗已获焦",
            LaunchState::Failed(_) => "启动失败",
            LaunchState::UnconfirmedTimeout => "启动结果未确认",
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self, LaunchState::Submitted | LaunchState::ProcessStarted)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchFeedback {
    pub state: LaunchState,
    pub request_id: u64,
    /// Tick at which the launch was first dispatched, for the 15 second rule.
    pub dispatched_tick: u64,
}

/// One taskbar application group. Pinned entries exist without windows;
/// running entries exist only while the approved view confirms windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskGroup {
    pub app_id: AppId,
    pub app_name: String,
    pub pinned: bool,
    pub pinned_index: Option<usize>,
    pub windows: Vec<WindowId>,
    pub active: bool,
    pub launch: Option<LaunchFeedback>,
    pub first_seen: u64,
}

impl TaskGroup {
    pub fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }
}

/// Order taskbar groups: pinned preference order first, then other running
/// groups by first appearance (ties keep projection order).
pub fn order_task_groups(groups: &[TaskGroup]) -> Vec<TaskGroup> {
    let mut ordered = groups.to_vec();
    ordered.sort_by_key(|group| {
        if group.pinned {
            (
                0u8,
                group.pinned_index.unwrap_or(usize::MAX),
                group.first_seen,
            )
        } else {
            (1u8, usize::MAX, group.first_seen)
        }
    });
    ordered
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarLayoutInput {
    pub output_width: f64,
    pub metrics: TaskbarMetrics,
    pub has_shared_status: bool,
    pub groups: Vec<TaskGroup>,
    /// Collapse level already forced by the host (0 = none forced).
    pub minimum_collapse: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarLayout {
    pub collapse_level: u8,
    pub workspace_name_visible: bool,
    pub clock_date_visible: bool,
    pub launch_text_visible: bool,
    pub left_width: f64,
    pub right_width: f64,
    pub task_area: Rect,
    pub in_bar: Vec<TaskGroup>,
    pub overflow: Vec<TaskGroup>,
    pub show_more: bool,
    pub task_rects: Vec<Rect>,
    pub more_rect: Option<Rect>,
    pub scroll_required: bool,
}

impl TaskbarLayout {
    pub fn total_task_slots(&self) -> usize {
        self.in_bar.len() + usize::from(self.show_more)
    }
}

fn slots_for(region: f64, group_count: usize) -> usize {
    if group_count == 0 {
        return 0;
    }
    if region < TASK_ITEM_WIDTH {
        // One "more apps" slot that needs single-row horizontal scrolling.
        return 1;
    }
    let slots = ((region + TASK_ITEM_GAP) / (TASK_ITEM_WIDTH + TASK_ITEM_GAP)).floor();
    (slots.max(1.0)) as usize
}

fn select_in_bar(ordered: &[TaskGroup], capacity: usize) -> (Vec<TaskGroup>, Vec<TaskGroup>) {
    if capacity >= ordered.len() {
        return (ordered.to_vec(), Vec::new());
    }
    let mut priority: Vec<usize> = Vec::with_capacity(ordered.len());
    // Active group first.
    for (index, group) in ordered.iter().enumerate() {
        if group.active {
            priority.push(index);
        }
    }
    // Pinned original preference order (including launching pinned entries).
    let mut pinned: Vec<usize> = ordered
        .iter()
        .enumerate()
        .filter(|(_, group)| group.pinned)
        .map(|(index, _)| index)
        .collect();
    pinned.sort_by_key(|&index| ordered[index].pinned_index.unwrap_or(usize::MAX));
    priority.extend(pinned);
    // Remaining running groups in first-seen order.
    let mut running: Vec<usize> = ordered
        .iter()
        .enumerate()
        .filter(|(_, group)| !group.pinned)
        .map(|(index, _)| index)
        .collect();
    running.sort_by_key(|&index| (ordered[index].first_seen, index));
    priority.extend(running);

    let mut chosen = vec![false; ordered.len()];
    let mut taken = 0usize;
    for index in priority {
        if taken >= capacity {
            break;
        }
        if !chosen[index] {
            chosen[index] = true;
            taken += 1;
        }
    }
    let in_bar = ordered
        .iter()
        .enumerate()
        .filter(|(index, _)| chosen[*index])
        .map(|(_, group)| group.clone())
        .collect();
    let overflow = ordered
        .iter()
        .enumerate()
        .filter(|(index, _)| !chosen[*index])
        .map(|(_, group)| group.clone())
        .collect();
    (in_bar, overflow)
}

/// Computes the taskbar layout for the default horizontal (bottom/top) panel
/// following C-84: collapse workspace name, clock date and launch text before
/// overflowing tasks; reserve one "more apps" slot; centre the task group on
/// the output midpoint while keeping it inside the task region.
pub fn compute_taskbar_layout(input: &TaskbarLayoutInput) -> TaskbarLayout {
    let ordered = order_task_groups(&input.groups);
    let share_extra = if input.has_shared_status {
        SHARED_STATUS_EXTRA
    } else {
        0.0
    };
    let start_level = input.minimum_collapse.min(3) as usize;
    let mut chosen_level = 3usize;
    let mut chosen_in_bar = Vec::new();
    let mut chosen_overflow = Vec::new();
    let mut chosen_show_more = false;
    let mut chosen_scroll = false;

    for level in start_level..=3 {
        let left = input.metrics.left[level];
        let right = input.metrics.right[level] + share_extra;
        let task_start = EDGE_MARGIN + left + GROUP_INWARD_GAP;
        let task_end = (input.output_width - EDGE_MARGIN - right - GROUP_INWARD_GAP).max(0.0);
        let region = (task_end - task_start).max(0.0);
        let slots = slots_for(region, ordered.len());
        let scroll = region < TASK_ITEM_WIDTH && !ordered.is_empty();
        if ordered.len() <= slots && !scroll {
            chosen_level = level;
            chosen_in_bar = ordered.clone();
            chosen_overflow = Vec::new();
            chosen_show_more = false;
            chosen_scroll = false;
            break;
        }
        chosen_level = level;
        chosen_scroll = scroll;
        chosen_show_more = slots >= 1;
        let capacity = slots.saturating_sub(1);
        let (in_bar, overflow) = select_in_bar(&ordered, capacity);
        chosen_in_bar = in_bar;
        chosen_overflow = overflow;
        if level == 3 {
            break;
        }
    }

    let left = input.metrics.left[chosen_level];
    let right = input.metrics.right[chosen_level] + share_extra;
    let task_start = EDGE_MARGIN + left + GROUP_INWARD_GAP;
    let task_end = (input.output_width - EDGE_MARGIN - right - GROUP_INWARD_GAP).max(0.0);
    let region = (task_end - task_start).max(0.0);
    let task_area = Rect::new(task_start, 0.0, region, STANDARD_PANEL_PX);

    let slot_count = chosen_in_bar.len() + usize::from(chosen_show_more);
    let group_width = if slot_count == 0 {
        0.0
    } else {
        slot_count as f64 * (TASK_ITEM_WIDTH + TASK_ITEM_GAP) - TASK_ITEM_GAP
    };
    let ideal_start = input.output_width / 2.0 - group_width / 2.0;
    let max_start = (task_end - group_width).max(task_start);
    let group_start = ideal_start.clamp(task_start, max_start);
    let mut task_rects = Vec::with_capacity(chosen_in_bar.len());
    for index in 0..chosen_in_bar.len() {
        let x = group_start + index as f64 * (TASK_ITEM_WIDTH + TASK_ITEM_GAP);
        task_rects.push(Rect::new(x, 0.0, TASK_ITEM_WIDTH, STANDARD_PANEL_PX));
    }
    let more_rect = if chosen_show_more {
        let x = group_start + chosen_in_bar.len() as f64 * (TASK_ITEM_WIDTH + TASK_ITEM_GAP);
        Some(Rect::new(x, 0.0, TASK_ITEM_WIDTH, STANDARD_PANEL_PX))
    } else {
        None
    };

    TaskbarLayout {
        collapse_level: chosen_level as u8,
        workspace_name_visible: chosen_level < 1,
        clock_date_visible: chosen_level < 2,
        launch_text_visible: chosen_level < 3,
        left_width: left,
        right_width: right,
        task_area,
        in_bar: chosen_in_bar,
        overflow: chosen_overflow,
        show_more: chosen_show_more,
        task_rects,
        more_rect,
        scroll_required: chosen_scroll,
    }
}

// ---------------------------------------------------------------------------
// Panel placement planning (C-64, C-66)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelPlan {
    pub outputs: Vec<OutputId>,
    /// Present when no panel can be presented on any output.
    pub reason: Option<String>,
}

fn eligible(output: &OutputView) -> bool {
    output.enabled && output.authorized
}

/// Plans which approved outputs should present a panel (C-66).
///
/// `existing` is the list of outputs that currently have a confirmed panel;
/// `initiating` is the output that opened the settings when switching from
/// per-screen to follow-primary.
pub fn plan_panel_outputs(
    prefs: &PanelPreferences,
    layout: &LayoutView,
    existing: &[OutputId],
    initiating: Option<&OutputId>,
) -> PanelPlan {
    let eligible_outputs: Vec<&OutputView> = layout
        .outputs
        .iter()
        .filter(|output| eligible(output))
        .collect();
    match prefs.scope {
        PanelScope::PerScreen => PanelPlan {
            outputs: eligible_outputs
                .iter()
                .map(|output| output.id.clone())
                .collect(),
            reason: if eligible_outputs.is_empty() {
                Some("没有获准的输出".into())
            } else {
                None
            },
        },
        PanelScope::FollowPrimary => {
            if let Some(primary) = &layout.primary_output {
                if let Some(output) = eligible_outputs.iter().find(|output| &output.id == primary) {
                    return PanelPlan {
                        outputs: vec![output.id.clone()],
                        reason: None,
                    };
                }
            }
            // Primary not confirmed: keep the still-approved original panel.
            let kept = existing
                .iter()
                .find(|id| eligible_outputs.iter().any(|output| &output.id == *id))
                .cloned();
            if let Some(id) = kept {
                return PanelPlan {
                    outputs: vec![id],
                    reason: Some("主屏未确认，保留原面板".into()),
                };
            }
            if let Some(initiating) = initiating {
                if eligible_outputs
                    .iter()
                    .any(|output| &output.id == initiating)
                {
                    return PanelPlan {
                        outputs: vec![initiating.clone()],
                        reason: Some("主屏未确认，暂用发起操作的屏".into()),
                    };
                }
            }
            if eligible_outputs.len() == 1 {
                return PanelPlan {
                    outputs: vec![eligible_outputs[0].id.clone()],
                    reason: Some("主屏未确认，暂用唯一获准输出".into()),
                };
            }
            PanelPlan {
                outputs: Vec::new(),
                reason: Some("主屏未确认，请从桌面菜单调整显示范围".into()),
            }
        }
    }
}

/// Resolves desired placements against confirmed authority facts.
pub fn resolve_placements(
    plan: &PanelPlan,
    prefs: &PanelPreferences,
    layout: &LayoutView,
    snapshot_placements: &[PanelPlacement],
) -> Vec<PanelPlacement> {
    let px = thickness_px(prefs.thickness);
    plan.outputs
        .iter()
        .map(|output_id| {
            let placeholder = layout.placeholders.iter().find(|placeholder| {
                &placeholder.output_id == output_id
                    && placeholder.edge == prefs.edge
                    && (placeholder.thickness_px - px).abs() < 0.5
                    && placeholder.confirmed
            });
            if let Some(existing) = snapshot_placements.iter().find(|placement| {
                &placement.output_id == output_id
                    && placement.edge == prefs.edge
                    && placement.thickness == prefs.thickness
            }) {
                let mut resolved = existing.clone();
                if placeholder.is_some() {
                    resolved.placeholder_confirmed = true;
                    resolved.placeholder_reason = None;
                }
                resolved
            } else {
                PanelPlacement {
                    output_id: output_id.clone(),
                    edge: prefs.edge,
                    thickness: prefs.thickness,
                    thickness_px: px,
                    confirmed: false,
                    rejection_reason: Some("等待呈现确认".into()),
                    placeholder_confirmed: placeholder.is_some(),
                    placeholder_reason: if placeholder.is_some() {
                        None
                    } else {
                        Some("占位未获确认".into())
                    },
                }
            }
        })
        .collect()
}

/// Auto-hide collapse condition from C-65: pointer left the panel, no focus
/// inside the panel or its popovers, and no open menu.
pub fn panel_should_hide(
    auto_hide: bool,
    pointer_inside: bool,
    focus_inside: bool,
    menu_open: bool,
) -> bool {
    auto_hide && !pointer_inside && !focus_inside && !menu_open
}

/// Edge recall zone: at least 2 logical pixels along the panel's edge.
pub fn recall_hot_zone(output: Size, edge: PanelEdge) -> Rect {
    match edge {
        PanelEdge::Top => Rect::new(0.0, 0.0, output.width, PANEL_AUTOHIDE_HOT_ZONE),
        PanelEdge::Bottom => Rect::new(
            0.0,
            output.height - PANEL_AUTOHIDE_HOT_ZONE,
            output.width,
            PANEL_AUTOHIDE_HOT_ZONE,
        ),
        PanelEdge::Left => Rect::new(0.0, 0.0, PANEL_AUTOHIDE_HOT_ZONE, output.height),
        PanelEdge::Right => Rect::new(
            output.width - PANEL_AUTOHIDE_HOT_ZONE,
            0.0,
            PANEL_AUTOHIDE_HOT_ZONE,
            output.height,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_groups() -> Vec<TaskGroup> {
        vec![
            TaskGroup {
                app_id: AppId::from("settings"),
                app_name: "设置".into(),
                pinned: true,
                pinned_index: Some(0),
                windows: Vec::new(),
                active: false,
                launch: None,
                first_seen: 0,
            },
            TaskGroup {
                app_id: AppId::from("browser"),
                app_name: "浏览器".into(),
                pinned: true,
                pinned_index: Some(1),
                windows: Vec::new(),
                active: false,
                launch: Some(LaunchFeedback {
                    state: LaunchState::Submitted,
                    request_id: 7,
                    dispatched_tick: 10,
                }),
                first_seen: 1,
            },
            TaskGroup {
                app_id: AppId::from("terminal"),
                app_name: "终端".into(),
                pinned: false,
                pinned_index: None,
                windows: vec![WindowId::from("term-1")],
                active: false,
                launch: None,
                first_seen: 2,
            },
            TaskGroup {
                app_id: AppId::from("editor"),
                app_name: "编辑器".into(),
                pinned: false,
                pinned_index: None,
                windows: vec![WindowId::from("edit-1")],
                active: false,
                launch: None,
                first_seen: 3,
            },
            TaskGroup {
                app_id: AppId::from("files"),
                app_name: "文件".into(),
                pinned: false,
                pinned_index: None,
                windows: vec![WindowId::from("files-1"), WindowId::from("files-2")],
                active: true,
                launch: None,
                first_seen: 4,
            },
        ]
    }

    fn layout_for(width: f64, share: bool) -> TaskbarLayout {
        compute_taskbar_layout(&TaskbarLayoutInput {
            output_width: width,
            metrics: TaskbarMetrics::collapsed(),
            has_shared_status: share,
            groups: sample_groups(),
            minimum_collapse: 0,
        })
    }

    fn names(groups: &[TaskGroup]) -> Vec<&str> {
        groups.iter().map(|group| group.app_id.as_str()).collect()
    }

    #[test]
    fn five_groups_fit_at_exact_width_without_overflow() {
        let layout = layout_for(488.0, false);
        assert_eq!(layout.task_area.width, 216.0);
        assert!(!layout.show_more);
        assert!(layout.overflow.is_empty());
        assert_eq!(
            names(&layout.in_bar),
            vec!["settings", "browser", "terminal", "editor", "files"]
        );
        assert_eq!(layout.collapse_level, 0);
    }

    #[test]
    fn one_pixel_less_keeps_active_group_and_pinned_order() {
        let layout = layout_for(487.0, false);
        assert_eq!(layout.task_area.width, 215.0);
        assert!(layout.show_more);
        assert_eq!(names(&layout.in_bar), vec!["settings", "browser", "files"]);
        assert_eq!(names(&layout.overflow), vec!["terminal", "editor"]);
        let more = layout.more_rect.expect("more slot");
        assert!((more.x + more.width - 327.0).abs() < 0.01);
    }

    #[test]
    fn narrow_width_keeps_only_active_group_and_more() {
        let layout = layout_for(356.0, false);
        assert_eq!(layout.task_area.width, 84.0);
        assert_eq!(names(&layout.in_bar), vec!["files"]);
        assert!(layout.show_more);
        assert_eq!(
            names(&layout.overflow),
            vec!["settings", "browser", "terminal", "editor"]
        );
        assert!(!layout.scroll_required);
    }

    #[test]
    fn single_slot_holds_only_more_until_region_drops_below_one_target() {
        let exact = layout_for(312.0, false);
        assert_eq!(exact.task_area.width, 40.0);
        assert!(exact.in_bar.is_empty());
        assert!(exact.show_more);
        assert!(!exact.scroll_required);

        let scrolled = layout_for(311.0, false);
        assert_eq!(scrolled.task_area.width, 39.0);
        assert!(scrolled.in_bar.is_empty());
        assert!(scrolled.show_more);
        assert!(scrolled.scroll_required);
    }

    #[test]
    fn shared_status_shifts_right_group_and_overflow_boundary() {
        let no_share = layout_for(488.0, false);
        let share = layout_for(488.0, true);
        assert_eq!(no_share.right_width, 144.0);
        assert_eq!(share.right_width, 192.0);
        assert_eq!(no_share.task_area.width, 216.0);
        assert_eq!(share.task_area.width, 168.0);
        assert_eq!(names(&share.in_bar), vec!["settings", "files"]);
        assert_eq!(
            names(&share.overflow),
            vec!["browser", "terminal", "editor"]
        );

        let exact_share = layout_for(536.0, true);
        assert_eq!(exact_share.task_area.width, 216.0);
        assert!(!exact_share.show_more);

        let one_less_share = layout_for(535.0, true);
        assert_eq!(one_less_share.task_area.width, 215.0);
        assert!(one_less_share.show_more);
        assert_eq!(
            names(&one_less_share.in_bar),
            vec!["settings", "browser", "files"]
        );
    }

    #[test]
    fn shared_compact_boundaries_match_design_table() {
        let exact = layout_for(360.0, true);
        assert_eq!(exact.task_area.width, 40.0);
        assert!(!exact.scroll_required);
        let scrolled = layout_for(359.0, true);
        assert_eq!(scrolled.task_area.width, 39.0);
        assert!(scrolled.scroll_required);
        let medium = layout_for(404.0, true);
        assert_eq!(medium.task_area.width, 84.0);
        assert_eq!(names(&medium.in_bar), vec!["files"]);
    }

    #[test]
    fn collapse_order_drops_workspace_then_date_then_launch_text() {
        let mut metrics = TaskbarMetrics {
            left: [220.0, 140.0, 140.0, 96.0],
            right: [320.0, 320.0, 220.0, 144.0],
        };
        let input = TaskbarLayoutInput {
            output_width: 700.0,
            metrics: metrics.clone(),
            has_shared_status: false,
            groups: sample_groups(),
            minimum_collapse: 0,
        };
        let layout = compute_taskbar_layout(&input);
        assert!(layout.collapse_level > 0);
        // With all labels visible the task region is too small; the first
        // collapse step must hide only the workspace name.
        assert!(layout.workspace_name_visible == (layout.collapse_level == 0));
        assert_eq!(layout.clock_date_visible, layout.collapse_level < 2);
        assert_eq!(layout.launch_text_visible, layout.collapse_level < 3);
        // Collapsed metrics must always fit five groups at 488.
        metrics.left = [LEFT_GROUP_MIN; 4];
        metrics.right = [RIGHT_GROUP_MIN; 4];
        let fit = compute_taskbar_layout(&TaskbarLayoutInput {
            output_width: 488.0,
            metrics,
            has_shared_status: false,
            groups: sample_groups(),
            minimum_collapse: 0,
        });
        assert!(!fit.show_more);
    }

    #[test]
    fn no_groups_leaves_task_area_empty() {
        let layout = compute_taskbar_layout(&TaskbarLayoutInput {
            output_width: 311.0,
            metrics: TaskbarMetrics::collapsed(),
            has_shared_status: false,
            groups: Vec::new(),
            minimum_collapse: 0,
        });
        assert!(!layout.show_more);
        assert!(layout.task_rects.is_empty());
        assert!(!layout.scroll_required);
    }

    #[test]
    fn panel_rect_matches_each_edge() {
        let size = Size::new(1280.0, 800.0);
        assert_eq!(
            panel_rect(size, PanelEdge::Bottom, 48.0),
            Rect::new(0.0, 752.0, 1280.0, 48.0)
        );
        assert_eq!(
            panel_rect(size, PanelEdge::Top, 48.0),
            Rect::new(0.0, 0.0, 1280.0, 48.0)
        );
        assert_eq!(
            panel_rect(size, PanelEdge::Left, 48.0),
            Rect::new(0.0, 0.0, 48.0, 800.0)
        );
        assert_eq!(
            panel_rect(size, PanelEdge::Right, 48.0),
            Rect::new(1232.0, 0.0, 48.0, 800.0)
        );
        assert_eq!(
            panel_rect(size, PanelEdge::Bottom, THIN_PANEL_PX),
            Rect::new(0.0, 756.0, 1280.0, 44.0)
        );
        assert_eq!(
            panel_rect(size, PanelEdge::Right, WIDE_PANEL_PX),
            Rect::new(1216.0, 0.0, 64.0, 800.0)
        );
    }

    #[test]
    fn thin_standard_and_wide_thicknesses_match_the_frozen_values() {
        assert_eq!(thickness_px(PanelThickness::Thin), 44.0);
        assert_eq!(thickness_px(PanelThickness::Standard), 48.0);
        assert_eq!(thickness_px(PanelThickness::Wide), 64.0);
    }

    #[test]
    fn preview_strip_scales_with_its_screen_box() {
        let output = Size::new(1280.0, 800.0);
        let preview = Size::new(320.0, 200.0);
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Top, PanelThickness::Thin),
            Rect::new(0.0, 0.0, 320.0, 11.0)
        );
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Top, PanelThickness::Standard),
            Rect::new(0.0, 0.0, 320.0, 12.0)
        );
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Top, PanelThickness::Wide),
            Rect::new(0.0, 0.0, 320.0, 16.0)
        );
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Bottom, PanelThickness::Thin),
            Rect::new(0.0, 189.0, 320.0, 11.0)
        );
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Left, PanelThickness::Wide),
            Rect::new(0.0, 0.0, 16.0, 200.0)
        );
        assert_eq!(
            preview_strip_rect(output, preview, PanelEdge::Right, PanelThickness::Wide),
            Rect::new(304.0, 0.0, 16.0, 200.0)
        );
        assert_eq!(
            preview_strip_rect(
                Size::new(640.0, 480.0),
                Size::new(160.0, 120.0),
                PanelEdge::Left,
                PanelThickness::Standard
            ),
            Rect::new(0.0, 0.0, 12.0, 120.0)
        );
    }
}
