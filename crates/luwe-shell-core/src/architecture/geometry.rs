//! Logical grid sizing, scaling and taskbar group geometry (C-202, C-206,
//! AC-201, AC-202).

use crate::model::{Rect, Size};

pub const LOGICAL_GRID: f64 = 8.0;
pub const DEFAULT_SCALE: f64 = 1.0;
pub const TASKBAR_COMPAT_THICKNESS: f64 = 48.0;
pub const TASKBAR_COMPAT_RESERVE: f64 = 48.0;
pub const TASKBAR_DEFAULT_THICKNESS: f64 = 64.0;
pub const TASKBAR_DEFAULT_MARGIN: f64 = 16.0;
pub const TASKBAR_DEFAULT_RESERVE: f64 = TASKBAR_DEFAULT_THICKNESS + TASKBAR_DEFAULT_MARGIN;
pub const TASKBAR_HORIZONTAL_GAP: f64 = 12.0;
pub const TASKBAR_VERTICAL_GAP: f64 = 8.0;
pub const TASKBAR_VERTICAL_RESERVE: f64 = 64.0 + 8.0 + 64.0 + 16.0;
pub const TASKBAR_AUTOHIDE_DELAY_MS: u64 = 500;
pub const EDGE_ACTIVATION_WIDTH_RATIO: f64 = 0.60;
pub const EDGE_ACTIVATION_HEIGHT: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetSpan {
    pub columns: u32,
    pub rows: u32,
}

impl WidgetSpan {
    pub const fn new(columns: u32, rows: u32) -> Self {
        Self { columns, rows }
    }

    pub fn logical_size(self) -> Size {
        Size::new(
            f64::from(self.columns) * LOGICAL_GRID,
            f64::from(self.rows) * LOGICAL_GRID,
        )
    }

    pub fn physical_size(self, scale: f64) -> Size {
        let logical = self.logical_size();
        Size::new(logical.width * scale, logical.height * scale)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverflowStrategy {
    Scroll,
    Wrap,
    OverflowMenu,
    Stack,
    Clip,
}

impl OverflowStrategy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "scroll" => Some(Self::Scroll),
            "wrap" => Some(Self::Wrap),
            "overflow-menu" => Some(Self::OverflowMenu),
            "stack" => Some(Self::Stack),
            "clip" => Some(Self::Clip),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeCapability {
    pub min: Size,
    pub max: Size,
    pub preferred: Size,
    pub flexible: bool,
    pub weight: f64,
    pub overflow: OverflowStrategy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Width,
    Height,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverflowState {
    pub strategy: OverflowStrategy,
    pub available: Size,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConstrainedWidget {
    pub logical: Size,
    pub physical: Size,
    pub clamped: Vec<Axis>,
    pub overflow: Option<OverflowState>,
}

/// Clamps width and height independently to the widget's declared range and
/// keeps the declared overflow strategy instead of stretching content into a
/// non-uniform rectangle.
pub fn constrain_widget(
    requested: Size,
    capability: &SizeCapability,
    scale: f64,
    available: Size,
) -> ConstrainedWidget {
    let mut clamped = Vec::new();
    let width = clamp_axis(
        requested.width,
        capability.min.width,
        capability.max.width,
        Axis::Width,
        &mut clamped,
    );
    let height = clamp_axis(
        requested.height,
        capability.min.height,
        capability.max.height,
        Axis::Height,
        &mut clamped,
    );
    let logical = Size::new(width, height);
    let physical = Size::new(width * scale, height * scale);
    let overflow = if width > available.width || height > available.height {
        Some(OverflowState {
            strategy: capability.overflow,
            available,
        })
    } else {
        None
    };
    ConstrainedWidget {
        logical,
        physical,
        clamped,
        overflow,
    }
}

fn clamp_axis(requested: f64, min: f64, max: f64, axis: Axis, clamped: &mut Vec<Axis>) -> f64 {
    if requested < min {
        clamped.push(axis);
        min
    } else if requested > max {
        clamped.push(axis);
        max
    } else {
        requested
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeAnchor {
    TopStart,
    TopCenter,
    TopEnd,
    BottomStart,
    BottomCenter,
    BottomEnd,
}

impl EdgeAnchor {
    pub fn is_top(self) -> bool {
        matches!(self, Self::TopStart | Self::TopCenter | Self::TopEnd)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReserveSpec {
    pub thickness: f64,
    pub margin: f64,
}

impl ReserveSpec {
    pub const fn new(thickness: f64, margin: f64) -> Self {
        Self { thickness, margin }
    }

    pub fn total(&self) -> f64 {
        self.thickness + self.margin
    }
}

pub fn preset_reserve(layout_id: &str) -> ReserveSpec {
    if layout_id == "layout.windows-compat" {
        ReserveSpec::new(TASKBAR_COMPAT_THICKNESS, 0.0)
    } else {
        ReserveSpec::new(TASKBAR_DEFAULT_THICKNESS, TASKBAR_DEFAULT_MARGIN)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarWindowSpec {
    pub id: String,
    pub preferred_width: f64,
    pub min_width: f64,
    pub flexible: bool,
    pub weight: f64,
    pub height: f64,
}

impl TaskbarWindowSpec {
    pub fn fixed(id: impl Into<String>, width: f64, height: f64) -> Self {
        Self {
            id: id.into(),
            preferred_width: width,
            min_width: width,
            flexible: false,
            weight: 0.0,
            height,
        }
    }

    pub fn flexible(
        id: impl Into<String>,
        preferred_width: f64,
        min_width: f64,
        weight: f64,
        height: f64,
    ) -> Self {
        Self {
            id: id.into(),
            preferred_width,
            min_width,
            flexible: true,
            weight,
            height,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedTaskbarWindow {
    pub id: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarGroupLayout {
    pub windows: Vec<PlacedTaskbarWindow>,
    pub group: Rect,
    pub gap: f64,
    pub reserve: ReserveSpec,
}

impl TaskbarGroupLayout {
    pub fn center_x(&self) -> f64 {
        self.group.x + self.group.width / 2.0
    }

    /// The group's continuous hit region includes the gap between its member
    /// windows so crossing the gap never counts as leaving the group.
    pub fn contains_pointer(&self, x: f64, y: f64) -> bool {
        x >= self.group.x
            && x <= self.group.x + self.group.width
            && y >= self.group.y
            && y <= self.group.y + self.group.height
    }
}

/// Horizontal floating group: centered as a whole on the output.
pub fn layout_horizontal_group(
    output: Size,
    windows: &[TaskbarWindowSpec],
    gap: f64,
    margin: f64,
) -> TaskbarGroupLayout {
    let thickness = windows
        .iter()
        .map(|window| window.height)
        .fold(0.0_f64, f64::max);
    let total_width = windows
        .iter()
        .map(|window| window.preferred_width)
        .sum::<f64>()
        + gap * windows.len().saturating_sub(1) as f64;
    let start_x = (output.width - total_width) / 2.0;
    let start_y = output.height - margin - thickness;
    let mut cursor = start_x;
    let mut placed = Vec::with_capacity(windows.len());
    for window in windows {
        placed.push(PlacedTaskbarWindow {
            id: window.id.clone(),
            rect: Rect::new(
                cursor,
                output.height - margin - window.height,
                window.preferred_width,
                window.height,
            ),
        });
        cursor += window.preferred_width + gap;
    }
    TaskbarGroupLayout {
        windows: placed,
        group: Rect::new(start_x, start_y, total_width, thickness),
        gap,
        reserve: ReserveSpec::new(thickness, margin),
    }
}

/// Docked (maximized) group: fills the output width and drops the gap and
/// bottom margin, recomputing the reserve instead of reusing the floating one.
pub fn layout_docked_group(output: Size, windows: &[TaskbarWindowSpec]) -> TaskbarGroupLayout {
    let margin = 0.0;
    let thickness = windows
        .iter()
        .map(|window| window.height)
        .fold(0.0_f64, f64::max);
    let fixed_total: f64 = windows
        .iter()
        .filter(|window| !window.flexible)
        .map(|window| window.preferred_width)
        .sum();
    let flexible_weight: f64 = windows
        .iter()
        .filter(|window| window.flexible)
        .map(|window| window.weight.max(1.0))
        .sum();
    let flexible_space = (output.width - fixed_total).max(0.0);
    let mut cursor = 0.0;
    let mut placed = Vec::with_capacity(windows.len());
    for window in windows {
        let width = if window.flexible {
            let share = if flexible_weight > 0.0 {
                flexible_space * window.weight.max(1.0) / flexible_weight
            } else {
                window.preferred_width
            };
            share.max(window.min_width)
        } else {
            window.preferred_width
        };
        placed.push(PlacedTaskbarWindow {
            id: window.id.clone(),
            rect: Rect::new(
                cursor,
                output.height - margin - window.height,
                width,
                window.height,
            ),
        });
        cursor += width;
    }
    TaskbarGroupLayout {
        windows: placed,
        group: Rect::new(
            0.0,
            output.height - margin - thickness,
            output.width,
            thickness,
        ),
        gap: 0.0,
        reserve: ReserveSpec::new(thickness, margin),
    }
}

/// Vertically stacked bottom taskbars reserve `64 + 8 + 64 + 16 = 152` once.
pub fn layout_vertical_bottom_group(
    output: Size,
    windows: &[TaskbarWindowSpec],
    gap: f64,
    margin: f64,
) -> TaskbarGroupLayout {
    let total_height = windows.iter().map(|window| window.height).sum::<f64>()
        + gap * windows.len().saturating_sub(1) as f64;
    let max_width = windows
        .iter()
        .map(|window| window.preferred_width)
        .fold(0.0_f64, f64::max);
    let group_x = (output.width - max_width) / 2.0;
    let start_y = output.height - margin - total_height;
    let mut cursor = start_y;
    let mut placed = Vec::with_capacity(windows.len());
    for window in windows {
        placed.push(PlacedTaskbarWindow {
            id: window.id.clone(),
            rect: Rect::new(
                (output.width - window.preferred_width) / 2.0,
                cursor,
                window.preferred_width,
                window.height,
            ),
        });
        cursor += window.height + gap;
    }
    TaskbarGroupLayout {
        windows: placed,
        group: Rect::new(group_x, start_y, max_width, total_height),
        gap,
        reserve: ReserveSpec::new(total_height, margin),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EdgeTaskbarLayout {
    pub rect: Rect,
    pub reserve: ReserveSpec,
}

/// Independent top or bottom bar: each edge reserves only its own thickness.
pub fn layout_edge_taskbar(
    output: Size,
    anchor: EdgeAnchor,
    thickness: f64,
    margin: f64,
) -> EdgeTaskbarLayout {
    let rect = match anchor {
        EdgeAnchor::TopStart => Rect::new(0.0, margin, output.width, thickness),
        EdgeAnchor::TopCenter => Rect::new(0.0, margin, output.width, thickness),
        EdgeAnchor::TopEnd => Rect::new(0.0, margin, output.width, thickness),
        EdgeAnchor::BottomStart | EdgeAnchor::BottomCenter | EdgeAnchor::BottomEnd => Rect::new(
            0.0,
            output.height - margin - thickness,
            output.width,
            thickness,
        ),
    };
    EdgeTaskbarLayout {
        rect,
        reserve: ReserveSpec::new(thickness, margin),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarPresence {
    Floating,
    Docked,
    Hidden,
    Revealed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceDriver {
    InteractionLock,
    ActiveWake,
    Hover,
    AutoHide,
    Base,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresenceInput {
    pub maximized: bool,
    pub fullscreen: bool,
    pub interaction_lock: bool,
    pub hot_zone_pointer: bool,
    pub hover: bool,
    pub fullscreen_elapsed_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresenceDecision {
    pub presence: TaskbarPresence,
    pub driver: PresenceDriver,
    pub reserve: ReserveSpec,
}

/// Applies the fixed visibility precedence:
/// interaction/popup lock > active wake > hover > auto-hide > base state.
pub fn decide_taskbar_presence(
    input: PresenceInput,
    spec: ReserveSpec,
    auto_hide_enabled: bool,
) -> PresenceDecision {
    let released = ReserveSpec::new(0.0, 0.0);
    let floating_reserve = if input.fullscreen { released } else { spec };
    let docked_reserve = if input.fullscreen {
        released
    } else {
        ReserveSpec::new(spec.thickness, 0.0)
    };
    if input.interaction_lock {
        return PresenceDecision {
            presence: if input.fullscreen {
                TaskbarPresence::Revealed
            } else if input.maximized {
                TaskbarPresence::Docked
            } else {
                TaskbarPresence::Floating
            },
            driver: PresenceDriver::InteractionLock,
            reserve: if input.maximized {
                docked_reserve
            } else {
                floating_reserve
            },
        };
    }
    if input.hot_zone_pointer {
        return PresenceDecision {
            presence: if input.fullscreen {
                TaskbarPresence::Revealed
            } else if input.maximized {
                TaskbarPresence::Docked
            } else {
                TaskbarPresence::Floating
            },
            driver: PresenceDriver::ActiveWake,
            reserve: if input.maximized {
                docked_reserve
            } else {
                floating_reserve
            },
        };
    }
    if input.hover {
        return PresenceDecision {
            presence: if input.fullscreen {
                TaskbarPresence::Revealed
            } else if input.maximized {
                TaskbarPresence::Docked
            } else {
                TaskbarPresence::Floating
            },
            driver: PresenceDriver::Hover,
            reserve: if input.maximized {
                docked_reserve
            } else {
                floating_reserve
            },
        };
    }
    if input.fullscreen && auto_hide_enabled {
        if input.fullscreen_elapsed_ms >= TASKBAR_AUTOHIDE_DELAY_MS {
            return PresenceDecision {
                presence: TaskbarPresence::Hidden,
                driver: PresenceDriver::AutoHide,
                reserve: released,
            };
        }
        return PresenceDecision {
            presence: if input.maximized {
                TaskbarPresence::Docked
            } else {
                TaskbarPresence::Floating
            },
            driver: PresenceDriver::AutoHide,
            reserve: if input.maximized {
                docked_reserve
            } else {
                floating_reserve
            },
        };
    }
    if input.maximized {
        PresenceDecision {
            presence: TaskbarPresence::Docked,
            driver: PresenceDriver::Base,
            reserve: docked_reserve,
        }
    } else {
        PresenceDecision {
            presence: TaskbarPresence::Floating,
            driver: PresenceDriver::Base,
            reserve: floating_reserve,
        }
    }
}

pub fn edge_activation_hot_zone(output: Size) -> Rect {
    Rect::new(
        output.width * (1.0 - EDGE_ACTIVATION_WIDTH_RATIO) / 2.0,
        output.height - EDGE_ACTIVATION_HEIGHT,
        output.width * EDGE_ACTIVATION_WIDTH_RATIO,
        EDGE_ACTIVATION_HEIGHT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn horizontal_taskbar() -> Vec<TaskbarWindowSpec> {
        vec![
            TaskbarWindowSpec::flexible("window.tasks", 400.0, 128.0, 1.0, 64.0),
            TaskbarWindowSpec::fixed("window.tray", 200.0, 64.0),
        ]
    }

    #[test]
    fn logical_grid_and_fractional_scale_keep_both_axes_independent() {
        assert_eq!(LOGICAL_GRID, 8.0);
        let span = WidgetSpan::new(6, 6);
        assert_eq!(span.logical_size(), Size::new(48.0, 48.0));
        assert_eq!(span.physical_size(1.5), Size::new(72.0, 72.0));

        let capability = SizeCapability {
            min: Size::new(32.0, 32.0),
            max: Size::new(96.0, 96.0),
            preferred: Size::new(48.0, 48.0),
            flexible: true,
            weight: 1.0,
            overflow: OverflowStrategy::Scroll,
        };
        let constrained = constrain_widget(
            Size::new(20.0, 120.0),
            &capability,
            1.5,
            Size::new(200.0, 200.0),
        );
        assert_eq!(constrained.logical, Size::new(32.0, 96.0));
        assert_eq!(constrained.physical, Size::new(48.0, 144.0));
        assert_eq!(constrained.clamped, vec![Axis::Width, Axis::Height]);
        assert!(constrained.overflow.is_none());

        // The declared recommended size passes through unchanged at 150%.
        let recommended = constrain_widget(
            capability.preferred,
            &capability,
            1.5,
            Size::new(200.0, 200.0),
        );
        assert_eq!(recommended.logical, Size::new(48.0, 48.0));
        assert_eq!(recommended.physical, Size::new(72.0, 72.0));
        assert!(recommended.clamped.is_empty());
        assert!(recommended.overflow.is_none());

        // Width and height clamp independently; the content is never stretched
        // into a single non-uniform rectangle.
        assert_ne!(
            constrained.logical.width / constrained.logical.height,
            20.0 / 120.0
        );

        let overflowing = constrain_widget(
            Size::new(120.0, 40.0),
            &capability,
            1.0,
            Size::new(80.0, 80.0),
        );
        assert_eq!(overflowing.logical, Size::new(96.0, 40.0));
        let overflow = overflowing.overflow.expect("declared overflow state");
        assert_eq!(overflow.strategy, OverflowStrategy::Scroll);
        assert_eq!(overflow.available, Size::new(80.0, 80.0));
    }

    #[test]
    fn horizontal_floating_group_keeps_center_and_reserves_eighty() {
        let output = Size::new(1920.0, 1080.0);
        let windows = horizontal_taskbar();
        let layout = layout_horizontal_group(output, &windows, TASKBAR_HORIZONTAL_GAP, 16.0);
        assert_eq!(layout.windows[0].rect.x, 654.0);
        assert_eq!(layout.windows[1].rect.x, 1066.0);
        assert_eq!(layout.group.width, 612.0);
        assert_eq!(layout.group.x, 654.0);
        assert_eq!(layout.center_x(), 960.0);
        assert_eq!(layout.reserve.thickness, 64.0);
        assert_eq!(layout.reserve.margin, 16.0);
        assert_eq!(layout.reserve.total(), 80.0);
        assert_eq!(layout.group.y, 1000.0);
        assert_eq!(layout.group.height, 64.0);

        // Crossing the gap between the two member windows stays inside the
        // group's continuous pointer region.
        assert!(layout.contains_pointer(1060.0, 1030.0));
        assert!(!layout.contains_pointer(600.0, 1030.0));

        let mut wider = horizontal_taskbar();
        wider[0] = TaskbarWindowSpec::flexible("window.tasks", 452.0, 128.0, 1.0, 64.0);
        let reflowed = layout_horizontal_group(output, &wider, TASKBAR_HORIZONTAL_GAP, 16.0);
        assert_eq!(reflowed.windows[0].rect.x, 628.0);
        assert_eq!(reflowed.windows[1].rect.x, 1092.0);
        assert_eq!(reflowed.center_x(), 960.0);
        assert_eq!(reflowed.reserve.total(), 80.0);
    }

    #[test]
    fn docked_group_recomputes_width_gap_and_reserve() {
        let output = Size::new(1920.0, 1080.0);
        let docked = layout_docked_group(output, &horizontal_taskbar());
        assert_eq!(docked.group.width, 1920.0);
        assert_eq!(docked.group.x, 0.0);
        assert_eq!(docked.gap, 0.0);
        assert_eq!(docked.windows[0].rect.x, 0.0);
        assert_eq!(docked.windows[0].rect.width, 1720.0);
        assert_eq!(docked.windows[1].rect.x, 1720.0);
        assert_eq!(docked.windows[1].rect.width, 200.0);
        assert_eq!(docked.reserve.thickness, 64.0);
        assert_eq!(docked.reserve.margin, 0.0);
        assert_eq!(docked.reserve.total(), 64.0);
        assert_ne!(docked.reserve.total(), 80.0);
    }

    #[test]
    fn vertical_bottom_group_reserves_152_once() {
        let output = Size::new(1920.0, 1080.0);
        let windows = vec![
            TaskbarWindowSpec::fixed("window.taskbar-bottom-main", 400.0, 64.0),
            TaskbarWindowSpec::fixed("window.taskbar-bottom-secondary", 400.0, 64.0),
        ];
        let layout = layout_vertical_bottom_group(output, &windows, TASKBAR_VERTICAL_GAP, 16.0);
        assert_eq!(layout.windows[0].rect.y, 928.0);
        assert_eq!(layout.windows[0].rect.height, 64.0);
        assert_eq!(layout.windows[1].rect.y, 1000.0);
        assert_eq!(layout.windows[1].rect.height, 64.0);
        assert_eq!(layout.windows[0].rect.x, 760.0);
        assert_eq!(layout.group.height, 136.0);
        assert_eq!(layout.reserve.thickness, 136.0);
        assert_eq!(layout.reserve.margin, 16.0);
        assert_eq!(layout.reserve.total(), 152.0);
        assert_eq!(64.0 + 8.0 + 64.0 + 16.0, 152.0);
    }

    #[test]
    fn top_and_bottom_taskbars_reserve_each_edge_without_merging() {
        let output = Size::new(1920.0, 1080.0);
        let top = layout_edge_taskbar(output, EdgeAnchor::TopCenter, 64.0, 0.0);
        let bottom = layout_edge_taskbar(output, EdgeAnchor::BottomCenter, 64.0, 0.0);
        assert_eq!(top.rect, Rect::new(0.0, 0.0, 1920.0, 64.0));
        assert_eq!(top.reserve.total(), 64.0);
        assert_eq!(bottom.rect, Rect::new(0.0, 1016.0, 1920.0, 64.0));
        assert_eq!(bottom.reserve.total(), 64.0);
        assert_eq!(top.reserve.total() + bottom.reserve.total(), 128.0);
        assert_ne!(top.reserve.total(), 152.0);
    }

    #[test]
    fn presence_precedence_and_fullscreen_reserve_release() {
        let spec = ReserveSpec::new(64.0, 16.0);
        let floating = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: false,
                interaction_lock: false,
                hot_zone_pointer: false,
                hover: false,
                fullscreen_elapsed_ms: 0,
            },
            spec,
            true,
        );
        assert_eq!(floating.presence, TaskbarPresence::Floating);
        assert_eq!(floating.driver, PresenceDriver::Base);
        assert_eq!(floating.reserve.total(), 80.0);

        let docked = decide_taskbar_presence(
            PresenceInput {
                maximized: true,
                fullscreen: false,
                interaction_lock: false,
                hot_zone_pointer: false,
                hover: false,
                fullscreen_elapsed_ms: 0,
            },
            spec,
            true,
        );
        assert_eq!(docked.presence, TaskbarPresence::Docked);
        assert_eq!(docked.reserve.total(), 64.0);

        let before_delay = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: true,
                interaction_lock: false,
                hot_zone_pointer: false,
                hover: false,
                fullscreen_elapsed_ms: 499,
            },
            spec,
            true,
        );
        assert_eq!(before_delay.presence, TaskbarPresence::Floating);
        assert_eq!(before_delay.driver, PresenceDriver::AutoHide);
        assert_eq!(before_delay.reserve.total(), 0.0);

        let hidden = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: true,
                interaction_lock: false,
                hot_zone_pointer: false,
                hover: false,
                fullscreen_elapsed_ms: 500,
            },
            spec,
            true,
        );
        assert_eq!(hidden.presence, TaskbarPresence::Hidden);
        assert_eq!(hidden.reserve.total(), 0.0);

        // Interaction lock wins over active wake, hover and auto-hide.
        let locked = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: true,
                interaction_lock: true,
                hot_zone_pointer: true,
                hover: true,
                fullscreen_elapsed_ms: 5000,
            },
            spec,
            true,
        );
        assert_eq!(locked.presence, TaskbarPresence::Revealed);
        assert_eq!(locked.driver, PresenceDriver::InteractionLock);
        assert_eq!(locked.reserve.total(), 0.0);

        let hot_zone = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: true,
                interaction_lock: false,
                hot_zone_pointer: true,
                hover: true,
                fullscreen_elapsed_ms: 5000,
            },
            spec,
            true,
        );
        assert_eq!(hot_zone.driver, PresenceDriver::ActiveWake);
        assert_eq!(hot_zone.presence, TaskbarPresence::Revealed);

        let hover = decide_taskbar_presence(
            PresenceInput {
                maximized: false,
                fullscreen: true,
                interaction_lock: false,
                hot_zone_pointer: false,
                hover: true,
                fullscreen_elapsed_ms: 5000,
            },
            spec,
            true,
        );
        assert_eq!(hover.driver, PresenceDriver::Hover);
        assert_eq!(hover.presence, TaskbarPresence::Revealed);
    }

    #[test]
    fn edge_activation_hot_zone_is_centered_and_three_pixels_high() {
        let zone = edge_activation_hot_zone(Size::new(1920.0, 1080.0));
        assert_eq!(zone.x, 384.0);
        assert_eq!(zone.width, 1152.0);
        assert_eq!(zone.x + zone.width / 2.0, 960.0);
        assert_eq!(zone.y, 1077.0);
        assert_eq!(zone.height, 3.0);
    }

    #[test]
    fn preset_reserve_distinguishes_default_and_compat() {
        let default = preset_reserve("layout.windows-default");
        assert_eq!(default.total(), 80.0);
        let compat = preset_reserve("layout.windows-compat");
        assert_eq!(compat.thickness, 48.0);
        assert_eq!(compat.margin, 0.0);
        assert_eq!(compat.total(), 48.0);
    }
}
