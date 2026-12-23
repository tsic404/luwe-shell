//! Default-assembly unit size capabilities (C-210..C-217) and the content
//! breakpoints frozen in `modules.md` §4.1 with boundary inputs in
//! `TC-tech-201`. Every dimension is a logical-pixel outer frame assigned by
//! the layout engine; a breakpoint `b` selects the wide content tier when the
//! actual assigned axis is `>= b` and the narrow tier otherwise.

use crate::model::Size;

/// The precise axis outcome of a C-206 constraint step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisAllocation {
    pub requested: f64,
    pub available: f64,
    pub actual: f64,
    pub clamped_high: bool,
    pub clamped_low: bool,
    /// The declared minimum did not fit in the parent slot; the layout keeps
    /// the minimum and scrolls instead of shrinking below it.
    pub overflow: bool,
}

/// One axis of a declared size capability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisCapability {
    pub min: f64,
    pub recommended: f64,
    /// `None` means the axis is bounded by the parent's `available` extent.
    pub max: Option<f64>,
    pub breakpoint: Option<f64>,
}

impl AxisCapability {
    pub const fn new(min: f64, recommended: f64, max: Option<f64>) -> Self {
        Self {
            min,
            recommended,
            max,
            breakpoint: None,
        }
    }

    pub const fn with_breakpoint(mut self, breakpoint: f64) -> Self {
        self.breakpoint = Some(breakpoint);
        self
    }

    /// Clamps an explicit request into the declared range, bounded by the
    /// slot/Grid area actually assigned by the parent layout (C-206). A slot
    /// smaller than the declared minimum keeps the minimum and reports
    /// overflow: C-210/C-213 require scrolling, never shrinking below min.
    pub fn allocate_axis(&self, requested: f64, available: f64) -> AxisAllocation {
        let ceiling = self
            .max
            .unwrap_or(f64::INFINITY)
            .min(available.max(self.min));
        let actual = requested.clamp(self.min, ceiling);
        AxisAllocation {
            requested,
            available,
            actual,
            clamped_high: requested > actual,
            clamped_low: requested < self.min,
            overflow: actual > available,
        }
    }

    pub fn constrain(&self, requested: f64, available: f64) -> f64 {
        self.allocate_axis(requested, available).actual
    }

    /// `true` selects the wide tier; `false` the narrow tier.
    pub fn wide_tier(&self, actual: f64) -> bool {
        self.breakpoint.is_none_or(|b| actual >= b)
    }
}

/// The two axes of one default-assembly unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitCapability {
    pub id: &'static str,
    pub clause: &'static str,
    pub width: AxisCapability,
    pub height: AxisCapability,
}

impl UnitCapability {
    /// Applies C-206 to an explicit request against the final slot/Grid area
    /// allocation, then judges both content tiers from the actual values.
    pub fn allocate(&self, requested: Size, available: Size) -> UnitAllocation {
        let width_axis = self.width.allocate_axis(requested.width, available.width);
        let height_axis = self
            .height
            .allocate_axis(requested.height, available.height);
        UnitAllocation {
            unit: *self,
            logical: Size::new(width_axis.actual, height_axis.actual),
            wide: self.width.wide_tier(width_axis.actual),
            tall: self.height.wide_tier(height_axis.actual),
            width_axis,
            height_axis,
            requested,
            available,
        }
    }

    /// Recommended size bounded by the slot/Grid area when no explicit
    /// request is configured.
    pub fn recommended(&self, available: Size) -> UnitAllocation {
        self.allocate(
            Size::new(self.width.recommended, self.height.recommended),
            available,
        )
    }

    /// Physical pixels only affect presentation, never the tier (§4.1).
    pub fn physical(logical: Size, scale: f64) -> Size {
        Size::new(logical.width * scale, logical.height * scale)
    }
}

/// The unique content result of one allocation (§4.1 跨轴合成).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnitAllocation {
    pub unit: UnitCapability,
    pub logical: Size,
    pub wide: bool,
    pub tall: bool,
    pub width_axis: AxisAllocation,
    pub height_axis: AxisAllocation,
    pub requested: Size,
    pub available: Size,
}

impl UnitAllocation {
    pub fn overflow(&self) -> bool {
        self.width_axis.overflow || self.height_axis.overflow
    }

    pub fn clamped(&self) -> bool {
        self.width_axis.clamped_high
            || self.width_axis.clamped_low
            || self.height_axis.clamped_high
            || self.height_axis.clamped_low
    }

    pub fn hit(&self) -> String {
        format!(
            "{} · {} {}",
            self.unit.clause,
            if self.wide { "宽档" } else { "窄档" },
            match self.unit.height.breakpoint {
                Some(_) => {
                    if self.tall {
                        "高档"
                    } else {
                        "矮档"
                    }
                }
                None => "高无断点",
            }
        )
    }
}

const fn unit(
    id: &'static str,
    clause: &'static str,
    width: AxisCapability,
    height: AxisCapability,
) -> UnitCapability {
    UnitCapability {
        id,
        clause,
        width,
        height,
    }
}

pub const TASK_ITEM: UnitCapability = unit(
    "task-item",
    "C-210",
    AxisCapability::new(40.0, 144.0, Some(240.0)).with_breakpoint(88.0),
    AxisCapability::new(40.0, 40.0, Some(40.0)),
);
pub const WORKSPACE_SWITCHER: UnitCapability = unit(
    "widget.workspace-switcher",
    "C-210",
    AxisCapability::new(40.0, 96.0, Some(160.0)).with_breakpoint(88.0),
    AxisCapability::new(40.0, 40.0, Some(40.0)),
);
pub const TRAY_ITEM: UnitCapability = unit(
    "tray-item",
    "C-210",
    AxisCapability::new(40.0, 40.0, Some(56.0)).with_breakpoint(48.0),
    AxisCapability::new(40.0, 40.0, Some(40.0)),
);
pub const TASKBAR_SEARCH: UnitCapability = unit(
    "widget.taskbar-search",
    "C-210",
    AxisCapability::new(40.0, 240.0, Some(360.0)).with_breakpoint(160.0),
    AxisCapability::new(40.0, 40.0, Some(40.0)),
);
pub const MORE_SLOT: UnitCapability = unit(
    "more-slot",
    "C-210",
    AxisCapability::new(40.0, 40.0, Some(40.0)),
    AxisCapability::new(40.0, 40.0, Some(40.0)),
);

pub const TASKBAR_SINGLE: UnitCapability = unit(
    "window.taskbar-single",
    "C-211",
    AxisCapability::new(320.0, 600.0, None),
    AxisCapability::new(64.0, 64.0, Some(64.0)),
);
pub const TASKBAR_TASKS: UnitCapability = unit(
    "window.tasks",
    "C-211",
    AxisCapability::new(128.0, 400.0, None),
    AxisCapability::new(64.0, 64.0, Some(64.0)),
);
pub const TASKBAR_TRAY: UnitCapability = unit(
    "window.tray",
    "C-211",
    AxisCapability::new(160.0, 200.0, Some(200.0)),
    AxisCapability::new(64.0, 64.0, Some(64.0)),
);
pub const TASKBAR_SEARCH_WINDOW: UnitCapability = unit(
    "window.search-taskbar",
    "C-211",
    AxisCapability::new(320.0, 640.0, None),
    AxisCapability::new(64.0, 64.0, Some(64.0)),
);

pub const START_SEARCH: UnitCapability = unit(
    "widget.start-search",
    "C-212",
    AxisCapability::new(320.0, 640.0, Some(872.0)).with_breakpoint(640.0),
    AxisCapability::new(48.0, 48.0, Some(48.0)),
);
pub const PINNED_APPS: UnitCapability = unit(
    "widget.pinned-apps",
    "C-212",
    AxisCapability::new(320.0, 480.0, Some(552.0)).with_breakpoint(480.0),
    AxisCapability::new(96.0, 128.0, Some(168.0)).with_breakpoint(128.0),
);
pub const RECENT_ITEMS: UnitCapability = unit(
    "widget.recent-items",
    "C-212",
    AxisCapability::new(320.0, 480.0, Some(552.0)).with_breakpoint(480.0),
    AxisCapability::new(96.0, 128.0, Some(168.0)).with_breakpoint(128.0),
);
pub const APP_LIST: UnitCapability = unit(
    "widget.app-list",
    "C-212",
    AxisCapability::new(240.0, 320.0, Some(392.0)).with_breakpoint(320.0),
    AxisCapability::new(192.0, 256.0, Some(352.0)).with_breakpoint(256.0),
);
pub const USER_MENU: UnitCapability = unit(
    "widget.user-menu",
    "C-212",
    AxisCapability::new(160.0, 240.0, Some(320.0)).with_breakpoint(192.0),
    AxisCapability::new(48.0, 64.0, Some(96.0)),
);
pub const POWER_MENU: UnitCapability = unit(
    "widget.power-menu",
    "C-212",
    AxisCapability::new(96.0, 128.0, Some(152.0)).with_breakpoint(128.0),
    AxisCapability::new(48.0, 48.0, Some(64.0)),
);

pub const QUICK_ROOT: UnitCapability = unit(
    "popup.quick-settings",
    "C-213",
    AxisCapability::new(320.0, 384.0, Some(480.0)).with_breakpoint(384.0),
    AxisCapability::new(400.0, 512.0, Some(720.0)),
);
pub const NETWORK_DETAILS: UnitCapability = unit(
    "popup.network-details",
    "C-213",
    AxisCapability::new(320.0, 360.0, Some(480.0)).with_breakpoint(360.0),
    AxisCapability::new(400.0, 480.0, Some(640.0)).with_breakpoint(480.0),
);
pub const AUDIO_DEVICES: UnitCapability = unit(
    "popup.audio-devices",
    "C-213",
    AxisCapability::new(320.0, 360.0, Some(480.0)).with_breakpoint(360.0),
    AxisCapability::new(320.0, 400.0, Some(560.0)).with_breakpoint(400.0),
);
pub const QUICK_CARD: UnitCapability = unit(
    "quick-card",
    "C-213",
    AxisCapability::new(96.0, 176.0, Some(240.0)).with_breakpoint(160.0),
    AxisCapability::new(96.0, 128.0, Some(160.0)).with_breakpoint(128.0),
);
pub const QUICK_ALL_MISSING_PANEL: UnitCapability = unit(
    "quick-all-missing-panel",
    "C-213",
    AxisCapability::new(240.0, 320.0, Some(400.0)),
    AxisCapability::new(120.0, 160.0, Some(240.0)),
);

pub const NOTIFICATION_CENTER: UnitCapability = unit(
    "window.notification-center",
    "C-214",
    AxisCapability::new(320.0, 400.0, Some(480.0)).with_breakpoint(400.0),
    AxisCapability::new(400.0, 600.0, Some(800.0)).with_breakpoint(600.0),
);
pub const NOTIFICATION_BANNER: UnitCapability = unit(
    "notification-banner",
    "C-214",
    AxisCapability::new(320.0, 480.0, Some(640.0)).with_breakpoint(480.0),
    AxisCapability::new(80.0, 96.0, Some(128.0)).with_breakpoint(96.0),
);
pub const TOAST: UnitCapability = unit(
    "toast",
    "C-214",
    AxisCapability::new(240.0, 360.0, Some(480.0)).with_breakpoint(360.0),
    AxisCapability::new(48.0, 64.0, Some(80.0)).with_breakpoint(64.0),
);

pub const DESKTOP_ICON: UnitCapability = unit(
    "desktop-icon",
    "C-215",
    AxisCapability::new(48.0, 48.0, Some(96.0)).with_breakpoint(80.0),
    AxisCapability::new(48.0, 48.0, Some(48.0)),
);
pub const DESKTOP_SHORTCUT: UnitCapability = unit(
    "desktop-shortcut",
    "C-215",
    AxisCapability::new(48.0, 96.0, Some(128.0)).with_breakpoint(96.0),
    AxisCapability::new(48.0, 80.0, Some(96.0)).with_breakpoint(80.0),
);
pub const DESKTOP_CARD: UnitCapability = unit(
    "desktop-card",
    "C-215",
    AxisCapability::new(96.0, 192.0, Some(320.0)).with_breakpoint(160.0),
    AxisCapability::new(80.0, 128.0, Some(240.0)).with_breakpoint(128.0),
);
pub const WORKSPACE_PREVIEW: UnitCapability = unit(
    "workspace-preview",
    "C-215",
    AxisCapability::new(160.0, 240.0, Some(400.0)).with_breakpoint(240.0),
    AxisCapability::new(120.0, 160.0, Some(280.0)).with_breakpoint(160.0),
);

pub const SETTINGS_EDITOR: UnitCapability = unit(
    "window.settings-editor",
    "C-216",
    AxisCapability::new(960.0, 1280.0, Some(1920.0)).with_breakpoint(1120.0),
    AxisCapability::new(640.0, 800.0, Some(1200.0)).with_breakpoint(720.0),
);
pub const PLAYGROUND: UnitCapability = unit(
    "window.playground",
    "C-216",
    AxisCapability::new(800.0, 1120.0, Some(1920.0)).with_breakpoint(960.0),
    AxisCapability::new(560.0, 720.0, Some(1200.0)).with_breakpoint(640.0),
);

pub const FAILURE_PLACEHOLDER: UnitCapability = unit(
    "failure-placeholder",
    "C-217",
    AxisCapability::new(80.0, 160.0, Some(320.0)).with_breakpoint(160.0),
    AxisCapability::new(40.0, 80.0, Some(160.0)).with_breakpoint(80.0),
);

// ---------------------------------------------------------------------------
// C-210 taskbar flex allocation
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskbarItemKind {
    Task {
        title: String,
    },
    Workspace {
        name: String,
    },
    Tray {
        short_label: String,
        screen_reader: String,
    },
    Search {
        text: String,
        placeholder: String,
    },
}

impl TaskbarItemKind {
    pub fn capability(&self) -> &'static UnitCapability {
        match self {
            Self::Task { .. } => &TASK_ITEM,
            Self::Workspace { .. } => &WORKSPACE_SWITCHER,
            Self::Tray { .. } => &TRAY_ITEM,
            Self::Search { .. } => &TASKBAR_SEARCH,
        }
    }

    fn weight(&self) -> f64 {
        match self {
            Self::Task { .. } | Self::Workspace { .. } => 1.0,
            Self::Tray { .. } => 0.0,
            Self::Search { .. } => 2.0,
        }
    }

    fn is_collapsible(&self) -> bool {
        matches!(self, Self::Task { .. } | Self::Tray { .. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarFlexItem {
    pub id: String,
    pub kind: TaskbarItemKind,
    pub width_request: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlexItemContent {
    Task {
        show_label: bool,
        screen_reader: String,
    },
    Workspace {
        show_name: bool,
        screen_reader: String,
    },
    Tray {
        show_short_label: bool,
        short_label: String,
        screen_reader: String,
    },
    Search {
        show_input: bool,
        show_placeholder: bool,
        text: String,
        placeholder: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct FlexItemPlacement {
    pub id: String,
    pub index: usize,
    pub kind: TaskbarItemKind,
    pub allocation: UnitAllocation,
    pub content: FlexItemContent,
    pub visible: bool,
    pub in_more: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarFlexLayout {
    pub available_width: f64,
    pub gap: f64,
    pub items: Vec<FlexItemPlacement>,
    pub visible_order: Vec<usize>,
    pub overflow_order: Vec<usize>,
    pub more: Option<UnitAllocation>,
    pub scroll: bool,
    pub scroll_extent: f64,
    pub overflow_width: f64,
}

impl TaskbarFlexLayout {
    pub fn visible_items(&self) -> Vec<&FlexItemPlacement> {
        self.items.iter().filter(|item| item.visible).collect()
    }

    pub fn overflow_items(&self) -> Vec<&FlexItemPlacement> {
        self.items.iter().filter(|item| item.in_more).collect()
    }
}

pub fn taskbar_item_content(
    request: &TaskbarFlexItem,
    allocation: &UnitAllocation,
) -> FlexItemContent {
    match &request.kind {
        TaskbarItemKind::Task { title } => FlexItemContent::Task {
            show_label: allocation.wide,
            screen_reader: title.clone(),
        },
        TaskbarItemKind::Workspace { name } => FlexItemContent::Workspace {
            show_name: allocation.wide,
            screen_reader: name.clone(),
        },
        TaskbarItemKind::Tray {
            short_label,
            screen_reader,
        } => FlexItemContent::Tray {
            show_short_label: allocation.wide,
            short_label: short_label.clone(),
            screen_reader: screen_reader.clone(),
        },
        TaskbarItemKind::Search { text, placeholder } => {
            let show_input = allocation.wide;
            let show_placeholder = show_input && text.is_empty();
            FlexItemContent::Search {
                show_input,
                show_placeholder,
                text: text.clone(),
                placeholder: show_placeholder.then(|| placeholder.clone()),
            }
        }
    }
}

/// C-210 flex container allocation: fixed/recommended targets first, flexible
/// compression to the declared minimums, then trailing collapsible items move
/// to one `more` slot in original order. A minimum that still cannot fit keeps
/// its size and scrolls the container.
pub fn allocate_taskbar_flex(
    available_width: f64,
    gap: f64,
    requests: &[TaskbarFlexItem],
) -> TaskbarFlexLayout {
    let count = requests.len();
    if count == 0 {
        return TaskbarFlexLayout {
            available_width,
            gap,
            items: Vec::new(),
            visible_order: Vec::new(),
            overflow_order: Vec::new(),
            more: None,
            scroll: false,
            scroll_extent: 0.0,
            overflow_width: 0.0,
        };
    }
    let caps: Vec<&'static UnitCapability> = requests
        .iter()
        .map(|request| request.kind.capability())
        .collect();
    let mut targets: Vec<f64> = requests
        .iter()
        .enumerate()
        .map(|(index, request)| {
            let cap = caps[index];
            let maximum = cap.width.max.unwrap_or(f64::INFINITY);
            match request.width_request {
                Some(requested) => requested.clamp(cap.width.min, maximum),
                None => cap.width.recommended.clamp(cap.width.min, maximum),
            }
        })
        .collect();
    let gaps_between = |items: usize| gap * items.saturating_sub(1) as f64;
    let total_target = targets.iter().sum::<f64>() + gaps_between(count);

    if total_target > available_width + 1e-9 {
        // C-206: insufficient space compresses flexible items to their minimum
        // before any overflow strategy runs.
        for (index, request) in requests.iter().enumerate() {
            if request.width_request.is_none() {
                targets[index] = caps[index].width.min;
            }
        }
        let min_sum: f64 = caps.iter().map(|cap| cap.width.min).sum::<f64>() + gaps_between(count);
        for (index, request) in requests.iter().enumerate() {
            if request.width_request.is_some() {
                let others_min = min_sum - caps[index].width.min;
                let allowance = (available_width - others_min).max(caps[index].width.min);
                targets[index] = targets[index].min(allowance);
            }
        }
    } else if total_target < available_width - 1e-9 {
        // Surplus only expands items without an explicit request, by weight.
        let maxes: Vec<f64> = caps
            .iter()
            .map(|cap| cap.width.max.unwrap_or(f64::INFINITY))
            .collect();
        let mut used = total_target;
        let mut remaining = available_width - total_target;
        for _ in 0..4 {
            let active: Vec<usize> = (0..count)
                .filter(|&index| {
                    requests[index].width_request.is_none() && targets[index] + 1e-9 < maxes[index]
                })
                .collect();
            if active.is_empty() || remaining <= 1e-9 {
                break;
            }
            let total_weight: f64 = active
                .iter()
                .map(|&index| requests[index].kind.weight())
                .sum();
            if total_weight <= 0.0 {
                break;
            }
            let round_surplus = remaining;
            for &index in &active {
                let share = round_surplus * requests[index].kind.weight() / total_weight;
                let grow = share.min((maxes[index] - targets[index]).max(0.0));
                targets[index] += grow;
                used += grow;
            }
            let next_remaining = (available_width - used).max(0.0);
            if (next_remaining - remaining).abs() < 1e-9 {
                break;
            }
            remaining = next_remaining;
        }
    }

    let more_width = MORE_SLOT.width.min;
    let widths = |items: usize| targets[..items].iter().sum::<f64>() + gaps_between(items);
    let with_more = |items: usize| {
        if items == 0 {
            more_width
        } else {
            widths(items) + gap + more_width
        }
    };
    let mut visible_count = count;
    let mut overflow_indices: Vec<usize> = Vec::new();
    if widths(visible_count) > available_width + 1e-9 {
        // Move a contiguous suffix only: visible items always remain the
        // original prefix, and search/workspace never enter `more`.
        while visible_count > 0 {
            let last = visible_count - 1;
            if !requests[last].kind.is_collapsible() {
                break;
            }
            overflow_indices.push(last);
            visible_count -= 1;
            if with_more(visible_count) <= available_width + 1e-9 {
                break;
            }
        }
        overflow_indices.reverse();
    }

    let more_shown = !overflow_indices.is_empty();
    let visible_width = widths(visible_count);
    let scroll_extent = if more_shown {
        if visible_count == 0 {
            more_width
        } else {
            visible_width + gap + more_width
        }
    } else {
        visible_width
    };
    let scroll = scroll_extent > available_width + 1e-9;
    let overflow_width = (scroll_extent - available_width).max(0.0);

    let mut items = Vec::with_capacity(count);
    for (index, request) in requests.iter().enumerate() {
        let cap = caps[index];
        let visible = index < visible_count;
        let in_more = overflow_indices.contains(&index);
        let target = if visible {
            targets[index]
        } else {
            cap.width.min
        };
        let item_available = if visible {
            if visible_count == 1 {
                available_width
            } else {
                target
            }
        } else {
            cap.width.min
        };
        let width_axis = cap.width.allocate_axis(target, item_available);
        let height_axis = cap.height.allocate_axis(cap.height.min, cap.height.min);
        let allocation = UnitAllocation {
            unit: *cap,
            logical: Size::new(width_axis.actual, height_axis.actual),
            wide: cap.width.wide_tier(width_axis.actual),
            tall: cap.height.wide_tier(height_axis.actual),
            width_axis,
            height_axis,
            requested: Size::new(target, cap.height.min),
            available: Size::new(item_available, cap.height.min),
        };
        let content = taskbar_item_content(request, &allocation);
        items.push(FlexItemPlacement {
            id: request.id.clone(),
            index,
            kind: request.kind.clone(),
            allocation,
            content,
            visible,
            in_more,
        });
    }

    let more = more_shown.then(|| {
        let width_axis = MORE_SLOT.width.allocate_axis(40.0, 40.0);
        let height_axis = MORE_SLOT.height.allocate_axis(40.0, 40.0);
        UnitAllocation {
            unit: MORE_SLOT,
            logical: Size::new(40.0, 40.0),
            wide: MORE_SLOT.width.wide_tier(40.0),
            tall: MORE_SLOT.height.wide_tier(40.0),
            width_axis,
            height_axis,
            requested: Size::new(40.0, 40.0),
            available: Size::new(40.0, 40.0),
        }
    });

    TaskbarFlexLayout {
        available_width,
        gap,
        items,
        visible_order: (0..visible_count).collect(),
        overflow_order: overflow_indices,
        more,
        scroll,
        scroll_extent,
        overflow_width,
    }
}

// ---------------------------------------------------------------------------
// C-212 start menu grid allocation
// ---------------------------------------------------------------------------

pub const START_MENU_GAP: f64 = 8.0;
pub const START_MENU_COLUMNS: u32 = 12;
pub const START_MENU_ROWS: u32 = 4;
pub const START_MENU_WIDGET_AREAS: [(&str, u32, u32, u32, u32); 6] = [
    ("widget.start-search", 1, 1, 12, 1),
    ("widget.pinned-apps", 1, 2, 7, 1),
    ("widget.recent-items", 1, 3, 7, 1),
    ("widget.app-list", 8, 2, 5, 2),
    ("widget.user-menu", 1, 4, 10, 1),
    ("widget.power-menu", 11, 4, 2, 1),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartMenuGrid {
    pub popup: Size,
    pub column_track: f64,
    pub row_track: f64,
}

impl StartMenuGrid {
    pub fn new(popup: Size) -> Self {
        Self {
            popup,
            column_track: (popup.width - f64::from(START_MENU_COLUMNS - 1) * START_MENU_GAP)
                / f64::from(START_MENU_COLUMNS),
            row_track: (popup.height - f64::from(START_MENU_ROWS - 1) * START_MENU_GAP)
                / f64::from(START_MENU_ROWS),
        }
    }

    pub fn area_for_span(&self, column_span: u32, row_span: u32) -> Size {
        Size::new(
            f64::from(column_span) * self.column_track
                + f64::from(column_span.saturating_sub(1)) * START_MENU_GAP,
            f64::from(row_span) * self.row_track
                + f64::from(row_span.saturating_sub(1)) * START_MENU_GAP,
        )
    }

    pub fn widget_area(&self, widget_id: &str) -> Size {
        let (_, _, _, column_span, row_span) = START_MENU_WIDGET_AREAS
            .iter()
            .find(|entry| entry.0 == widget_id)
            .unwrap_or_else(|| panic!("unknown start-menu widget {widget_id}"));
        self.area_for_span(*column_span, *row_span)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    None,
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartMenuItemPlan {
    pub index: usize,
    pub name: String,
    pub labeled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinnedAppsPlan {
    pub allocation: UnitAllocation,
    pub columns_per_row: u32,
    pub labeled: bool,
    pub rows_on_screen: u32,
    pub scroll_axis: ScrollAxis,
    pub items: Vec<StartMenuItemPlan>,
    pub first_screen_count: usize,
}

impl PinnedAppsPlan {
    pub fn first_screen(&self) -> &[StartMenuItemPlan] {
        &self.items[..self.first_screen_count.min(self.items.len())]
    }

    pub fn select(&self, index: usize) -> Option<&StartMenuItemPlan> {
        self.items.get(index)
    }
}

pub fn pinned_apps_plan(allocation: &UnitAllocation, names: &[String]) -> PinnedAppsPlan {
    let columns_per_row = if allocation.wide { 7 } else { 4 };
    let rows_on_screen = if allocation.tall { 2 } else { 1 };
    let capacity = (columns_per_row * rows_on_screen) as usize;
    let first_screen_count = names.len().min(capacity);
    let scroll_axis = if !allocation.tall {
        ScrollAxis::Horizontal
    } else if names.len() > capacity {
        ScrollAxis::Vertical
    } else {
        ScrollAxis::None
    };
    let items = names
        .iter()
        .enumerate()
        .map(|(index, name)| StartMenuItemPlan {
            index,
            name: name.clone(),
            labeled: allocation.wide,
        })
        .collect();
    PinnedAppsPlan {
        allocation: *allocation,
        columns_per_row,
        labeled: allocation.wide,
        rows_on_screen,
        scroll_axis,
        items,
        first_screen_count,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchPlan {
    pub allocation: UnitAllocation,
    pub show_input: bool,
    pub show_hint: bool,
}

pub fn search_plan(allocation: &UnitAllocation) -> SearchPlan {
    SearchPlan {
        allocation: *allocation,
        show_input: true,
        show_hint: allocation.wide,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecentItemsPlan {
    pub allocation: UnitAllocation,
    pub show_time_source: bool,
    pub rows: u32,
    pub scroll_axis: ScrollAxis,
}

pub fn recent_items_plan(allocation: &UnitAllocation) -> RecentItemsPlan {
    RecentItemsPlan {
        allocation: *allocation,
        show_time_source: allocation.wide,
        rows: if allocation.tall { 2 } else { 1 },
        scroll_axis: if allocation.tall {
            ScrollAxis::Vertical
        } else {
            ScrollAxis::Horizontal
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppListPlan {
    pub allocation: UnitAllocation,
    pub show_category: bool,
    pub columns: u32,
    pub scroll_axis: ScrollAxis,
}

pub fn app_list_plan(allocation: &UnitAllocation) -> AppListPlan {
    AppListPlan {
        allocation: *allocation,
        show_category: allocation.wide,
        columns: if allocation.tall { 2 } else { 1 },
        scroll_axis: ScrollAxis::Vertical,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UserMenuPlan {
    pub allocation: UnitAllocation,
    pub show_account_name: bool,
}

pub fn user_menu_plan(allocation: &UnitAllocation) -> UserMenuPlan {
    UserMenuPlan {
        allocation: *allocation,
        show_account_name: allocation.wide,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerMenuPlan {
    pub allocation: UnitAllocation,
    pub show_text: bool,
}

pub fn power_menu_plan(allocation: &UnitAllocation) -> PowerMenuPlan {
    PowerMenuPlan {
        allocation: *allocation,
        show_text: allocation.wide,
    }
}

// ---------------------------------------------------------------------------
// C-213 quick settings root, cards and nested details
// ---------------------------------------------------------------------------

pub const QUICK_ROOT_PADDING: f64 = 12.0;
pub const QUICK_ROOT_GAP: f64 = 8.0;
pub const QUICK_CARD_IDS: [&str; 6] = [
    "widget.network",
    "widget.audio",
    "widget.bluetooth",
    "widget.do-not-disturb",
    "widget.brightness",
    "widget.capture",
];

/// C-213 quick-settings root geometry: 12 px padding, 8 px gaps, six cards.
/// `card_width`/`card_height` are the Grid track sizes; card content is
/// allocated inside those tracks by C-206.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuickRootLayout {
    pub root: Size,
    pub columns: u32,
    pub card_width: f64,
    pub card_height: f64,
    pub viewport_height: f64,
    pub fully_visible: u32,
    pub partial_visible: u32,
    /// Maximum vertical scroll offset inside the content viewport.
    pub scroll_remainder: f64,
    pub all_visible: bool,
}

impl QuickRootLayout {
    pub fn slot_area(&self, index: usize) -> Size {
        let _ = index;
        Size::new(self.card_width, self.card_height)
    }

    pub fn slot_column(&self, index: usize) -> u32 {
        (index as u32) % self.columns
    }

    pub fn slot_row(&self, index: usize) -> u32 {
        (index as u32) / self.columns
    }

    pub fn card_top(&self, index: usize) -> f64 {
        f64::from(self.slot_row(index)) * (self.card_height + QUICK_ROOT_GAP)
    }

    pub fn card_fully_visible_at(&self, index: usize, scroll_offset: f64) -> bool {
        let top = self.card_top(index);
        let bottom = top + self.card_height;
        top + 1e-9 >= scroll_offset && bottom <= scroll_offset + self.viewport_height + 1e-9
    }

    pub fn card_visible_at(&self, index: usize, scroll_offset: f64) -> bool {
        let top = self.card_top(index);
        let bottom = top + self.card_height;
        bottom > scroll_offset + 1e-9 && top < scroll_offset + self.viewport_height - 1e-9
    }

    pub fn allocate_card(
        &self,
        index: usize,
        request: Option<Size>,
        missing_reason: Option<String>,
    ) -> QuickCardPlacement {
        debug_assert!(index < QUICK_CARD_IDS.len());
        let area = self.slot_area(index);
        let requested = request.unwrap_or(Size::new(
            QUICK_CARD.width.recommended,
            QUICK_CARD.height.recommended,
        ));
        let allocation = QUICK_CARD.allocate(requested, area);
        let placeholder = missing_reason.is_some();
        let content = if placeholder {
            QuickCardContent {
                placeholder: true,
                show_icon: true,
                show_title: false,
                show_primary: false,
                show_status_label: false,
                show_secondary: false,
                primary_single_line: true,
                volume_control: false,
                missing_reason,
            }
        } else {
            QuickCardContent {
                placeholder: false,
                show_icon: true,
                show_title: true,
                show_primary: true,
                show_status_label: allocation.wide,
                show_secondary: allocation.wide && allocation.tall,
                primary_single_line: !allocation.tall,
                volume_control: index == 1,
                missing_reason: None,
            }
        };
        QuickCardPlacement {
            index,
            id: QUICK_CARD_IDS[index],
            column: self.slot_column(index),
            row: self.slot_row(index),
            area,
            allocation,
            content,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickCardContent {
    pub placeholder: bool,
    pub show_icon: bool,
    pub show_title: bool,
    pub show_primary: bool,
    pub show_status_label: bool,
    pub show_secondary: bool,
    pub primary_single_line: bool,
    pub volume_control: bool,
    pub missing_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickCardPlacement {
    pub index: usize,
    pub id: &'static str,
    pub column: u32,
    pub row: u32,
    pub area: Size,
    pub allocation: UnitAllocation,
    pub content: QuickCardContent,
}

pub fn quick_root_layout(root: Size) -> QuickRootLayout {
    let viewport_height = (root.height - 2.0 * QUICK_ROOT_PADDING).max(0.0);
    if root.width >= 384.0 {
        let card_width = (root.width - 2.0 * QUICK_ROOT_PADDING - QUICK_ROOT_GAP) / 2.0;
        let card_height = (root.height - 2.0 * QUICK_ROOT_PADDING - 2.0 * QUICK_ROOT_GAP) / 3.0;
        let layout = QuickRootLayout {
            root,
            columns: 2,
            card_width,
            card_height,
            viewport_height,
            fully_visible: 6,
            partial_visible: 0,
            scroll_remainder: 0.0,
            all_visible: true,
        };
        return layout;
    }
    let card_width = (root.width - 2.0 * QUICK_ROOT_PADDING).max(0.0);
    if root.height >= 640.0 {
        let card_height = (root.height - 2.0 * QUICK_ROOT_PADDING - 5.0 * QUICK_ROOT_GAP) / 6.0;
        return QuickRootLayout {
            root,
            columns: 1,
            card_width,
            card_height,
            viewport_height,
            fully_visible: 6,
            partial_visible: 0,
            scroll_remainder: 0.0,
            all_visible: true,
        };
    }
    let card_height = 96.0;
    let content_height = 6.0 * card_height + 5.0 * QUICK_ROOT_GAP;
    let scroll_remainder = (content_height - viewport_height).max(0.0);
    let mut fully_visible = 0;
    let mut partial_visible = 0;
    let layout = QuickRootLayout {
        root,
        columns: 1,
        card_width,
        card_height,
        viewport_height,
        fully_visible: 0,
        partial_visible: 0,
        scroll_remainder,
        all_visible: false,
    };
    for index in 0..6 {
        let top = layout.card_top(index);
        let bottom = top + layout.card_height;
        if bottom <= viewport_height + 1e-9 {
            fully_visible += 1;
        } else if top < viewport_height - 1e-9 && bottom > viewport_height + 1e-9 {
            partial_visible += 1;
        }
    }
    QuickRootLayout {
        fully_visible,
        partial_visible,
        ..layout
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickDetailKind {
    Network,
    Audio,
}

impl QuickDetailKind {
    pub fn capability(self) -> &'static UnitCapability {
        match self {
            Self::Network => &NETWORK_DETAILS,
            Self::Audio => &AUDIO_DEVICES,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickDetailContent {
    pub show_name_only_row: bool,
    pub show_extra_field: bool,
    pub detail_same_screen: bool,
    pub scroll_to_detail: bool,
    pub row_single_line: bool,
    pub screen_reader_full_name: bool,
}

pub fn quick_detail_content(
    _kind: QuickDetailKind,
    allocation: &UnitAllocation,
) -> QuickDetailContent {
    QuickDetailContent {
        show_name_only_row: !allocation.wide,
        show_extra_field: allocation.wide,
        detail_same_screen: allocation.tall,
        scroll_to_detail: !allocation.tall,
        row_single_line: true,
        screen_reader_full_name: true,
    }
}

pub fn quick_all_missing_layout(requested: Size, available: Size) -> UnitAllocation {
    QUICK_ALL_MISSING_PANEL.allocate(requested, available)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickAllMissingContent {
    pub shows_reason: bool,
    pub scrolls: bool,
}

/// The all-missing quick-settings panel has no breakpoints; it always shows
/// the readable reason and keeps its content reachable by scrolling.
pub fn quick_all_missing_content(_allocation: &UnitAllocation) -> QuickAllMissingContent {
    QuickAllMissingContent {
        shows_reason: true,
        scrolls: true,
    }
}

// ---------------------------------------------------------------------------
// C-214 notification surfaces
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationCenterContent {
    pub actions_beside_body: bool,
    pub list_and_group_titles_same_screen: bool,
    pub list_scrolls: bool,
}

pub fn notification_center_content(allocation: &UnitAllocation) -> NotificationCenterContent {
    NotificationCenterContent {
        actions_beside_body: allocation.wide,
        list_and_group_titles_same_screen: allocation.tall,
        list_scrolls: !allocation.tall,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotificationBannerContent {
    pub max_actions: u32,
    pub body_lines: u32,
    pub body_scrolls: bool,
}

pub fn notification_banner_content(allocation: &UnitAllocation) -> NotificationBannerContent {
    NotificationBannerContent {
        max_actions: if allocation.wide { 2 } else { 0 },
        body_lines: if allocation.tall { 3 } else { 2 },
        body_scrolls: !allocation.tall,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToastContent {
    pub max_lines: u32,
    pub truncated: bool,
    pub screen_reader_full_message: bool,
    pub enters_history: bool,
    pub increments_unread: bool,
    pub takes_focus: bool,
}

pub fn toast_content(allocation: &UnitAllocation) -> ToastContent {
    let max_lines = if allocation.wide && allocation.tall {
        2
    } else {
        1
    };
    ToastContent {
        max_lines,
        truncated: max_lines == 1,
        screen_reader_full_message: true,
        enters_history: false,
        increments_unread: false,
        takes_focus: false,
    }
}

// ---------------------------------------------------------------------------
// C-215 desktop units
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopIconContent {
    pub show_name: bool,
    pub show_status_sublabel: bool,
}

pub fn desktop_icon_content(allocation: &UnitAllocation) -> DesktopIconContent {
    DesktopIconContent {
        show_name: true,
        show_status_sublabel: allocation.wide,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortcutContent {
    pub max_name_lines: u32,
    pub show_badge_status: bool,
}

pub fn shortcut_content(allocation: &UnitAllocation) -> ShortcutContent {
    ShortcutContent {
        max_name_lines: if allocation.wide { 2 } else { 1 },
        show_badge_status: allocation.tall,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopCardContent {
    pub show_icon: bool,
    pub show_title: bool,
    pub show_primary: bool,
    pub show_secondary: bool,
    pub show_action: bool,
    pub secondary_on_first_screen: bool,
    pub action_on_first_screen: bool,
    pub scroll_reveals_secondary_and_action: bool,
}

pub fn desktop_card_content(allocation: &UnitAllocation) -> DesktopCardContent {
    let wide = allocation.wide;
    let both_axes = allocation.wide && allocation.tall;
    DesktopCardContent {
        show_icon: true,
        show_title: true,
        show_primary: true,
        show_secondary: wide,
        show_action: wide,
        secondary_on_first_screen: both_axes,
        action_on_first_screen: both_axes,
        scroll_reveals_secondary_and_action: wide && !allocation.tall,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspacePreviewContent {
    pub show_title_and_preview: bool,
    pub show_status_actions: bool,
    pub preview_scrolls: bool,
}

pub fn workspace_preview_content(allocation: &UnitAllocation) -> WorkspacePreviewContent {
    WorkspacePreviewContent {
        show_title_and_preview: true,
        show_status_actions: allocation.wide,
        preview_scrolls: !allocation.tall,
    }
}

// ---------------------------------------------------------------------------
// C-216 editor and Playground
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsEditorContent {
    pub nav_rail_width: f64,
    pub nav_text: bool,
    pub panes_stacked: bool,
    pub content_scrolls: bool,
}

pub fn settings_editor_content(allocation: &UnitAllocation) -> SettingsEditorContent {
    SettingsEditorContent {
        nav_rail_width: if allocation.wide { 240.0 } else { 64.0 },
        nav_text: allocation.wide,
        panes_stacked: !allocation.tall,
        content_scrolls: !allocation.tall,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaygroundContent {
    pub control_rail_width: f64,
    pub control_text: bool,
    pub tool_column_scrolls: bool,
    pub tools_and_preview_same_screen: bool,
}

pub fn playground_content(allocation: &UnitAllocation) -> PlaygroundContent {
    PlaygroundContent {
        control_rail_width: if allocation.wide { 240.0 } else { 64.0 },
        control_text: allocation.wide,
        tool_column_scrolls: !allocation.tall,
        tools_and_preview_same_screen: allocation.tall,
    }
}

// ---------------------------------------------------------------------------
// C-217 unknown/failure placeholder and crash retention
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailurePlaceholderContent {
    pub show_icon: bool,
    pub show_reason_first_line: bool,
    pub recovery_entry_on_first_screen: bool,
    pub scroll_reveals_recovery: bool,
    pub screen_reader_full_reason: bool,
    pub focus_move_reveals_recovery: bool,
    pub focus_retries_automatically: bool,
}

pub fn failure_placeholder_content(allocation: &UnitAllocation) -> FailurePlaceholderContent {
    let both_axes = allocation.wide && allocation.tall;
    FailurePlaceholderContent {
        show_icon: true,
        show_reason_first_line: true,
        recovery_entry_on_first_screen: both_axes,
        scroll_reveals_recovery: !both_axes,
        screen_reader_full_reason: true,
        focus_move_reveals_recovery: !both_axes,
        focus_retries_automatically: false,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NeighbourPlacement {
    pub id: String,
    pub frame: Size,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaceholderStation {
    pub frame: Size,
    pub allocation: UnitAllocation,
    pub content: FailurePlaceholderContent,
    pub neighbours: Vec<NeighbourPlacement>,
    pub retained_last_frame: bool,
    pub recovery_entry_available: bool,
}

/// C-217: an unknown or first-failure unit uses the declared recommended frame;
/// an already instantiated unit keeps its last actual frame so neighbours never
/// reflow.
pub fn place_failed_instance(
    last_frame: Option<Size>,
    available: Size,
    recovery_entry_available: bool,
    neighbours: &[NeighbourPlacement],
) -> PlaceholderStation {
    let (requested, slot) = match last_frame {
        Some(frame) => (frame, frame),
        None => (
            Size::new(
                FAILURE_PLACEHOLDER.width.recommended,
                FAILURE_PLACEHOLDER.height.recommended,
            ),
            available,
        ),
    };
    let allocation = FAILURE_PLACEHOLDER.allocate(requested, slot);
    PlaceholderStation {
        frame: allocation.logical,
        content: failure_placeholder_content(&allocation),
        allocation,
        neighbours: neighbours.to_vec(),
        retained_last_frame: last_frame.is_some(),
        recovery_entry_available,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecoveredInstance {
    pub frame: Size,
    pub neighbours: Vec<NeighbourPlacement>,
}

/// Explicit recovery replaces the instance at its placeholder frame; neighbours
/// keep their rectangles.
pub fn recover_instance_in_place(station: &PlaceholderStation) -> RecoveredInstance {
    RecoveredInstance {
        frame: station.frame,
        neighbours: station.neighbours.clone(),
    }
}

/// Switching to the most recent available layout reallocates the unit from
/// that layout's declared capability instead of reusing a stale frame.
pub fn reassign_station_for_layout(
    station: &PlaceholderStation,
    request: Option<Size>,
    available: Size,
    recovery_entry_available: bool,
) -> PlaceholderStation {
    let requested = request.unwrap_or(Size::new(
        FAILURE_PLACEHOLDER.width.recommended,
        FAILURE_PLACEHOLDER.height.recommended,
    ));
    let allocation = FAILURE_PLACEHOLDER.allocate(requested, available);
    PlaceholderStation {
        frame: allocation.logical,
        content: failure_placeholder_content(&allocation),
        allocation,
        neighbours: station.neighbours.clone(),
        retained_last_frame: false,
        recovery_entry_available,
    }
}

/// C-217: an already instantiated unit keeps its last actual frame on crash
/// or load failure, so neighbours never reflow.
pub fn failure_frame(last_actual: Option<Size>) -> Size {
    last_actual.unwrap_or(Size::new(
        FAILURE_PLACEHOLDER.width.recommended,
        FAILURE_PLACEHOLDER.height.recommended,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::geometry::{
        layout_horizontal_group, TaskbarWindowSpec, TASKBAR_HORIZONTAL_GAP,
    };

    fn size(width: f64, height: f64) -> Size {
        Size::new(width, height)
    }

    fn approx(left: f64, right: f64) -> bool {
        (left - right).abs() < 1e-6
    }

    fn task(id: &str, title: &str) -> TaskbarFlexItem {
        TaskbarFlexItem {
            id: id.into(),
            kind: TaskbarItemKind::Task {
                title: title.into(),
            },
            width_request: None,
        }
    }

    #[test]
    fn taskbar_items_break_at_logical_width_thresholds_with_real_slots() {
        let task_slot = size(240.0, 40.0);
        let task_narrow = TASK_ITEM.allocate(size(80.0, 40.0), task_slot);
        let task_wide = TASK_ITEM.allocate(size(88.0, 40.0), task_slot);
        assert_eq!(task_narrow.logical, size(80.0, 40.0));
        assert_eq!(task_wide.logical, size(88.0, 40.0));
        assert!(!task_narrow.wide && task_wide.wide);
        assert_eq!(TASK_ITEM.recommended(task_slot).logical, size(144.0, 40.0));
        assert_eq!(
            TASK_ITEM.allocate(size(9999.0, 40.0), task_slot).logical,
            size(240.0, 40.0)
        );
        assert_eq!(
            TASK_ITEM.allocate(size(8.0, 40.0), task_slot).logical,
            size(40.0, 40.0)
        );

        let workspace_slot = size(160.0, 40.0);
        let workspace_narrow = WORKSPACE_SWITCHER.allocate(size(80.0, 40.0), workspace_slot);
        let workspace_wide = WORKSPACE_SWITCHER.allocate(size(88.0, 40.0), workspace_slot);
        assert_eq!(workspace_narrow.logical.width, 80.0);
        assert_eq!(workspace_wide.logical.width, 88.0);
        assert!(!workspace_narrow.wide && workspace_wide.wide);

        let tray_slot = size(56.0, 40.0);
        let tray_narrow = TRAY_ITEM.allocate(size(40.0, 40.0), tray_slot);
        let tray_wide = TRAY_ITEM.allocate(size(48.0, 40.0), tray_slot);
        assert_eq!(tray_narrow.logical.width, 40.0);
        assert_eq!(tray_wide.logical.width, 48.0);
        assert!(!tray_narrow.wide && tray_wide.wide);

        let search_slot = size(360.0, 40.0);
        let search_narrow = TASKBAR_SEARCH.allocate(size(152.0, 40.0), search_slot);
        let search_wide = TASKBAR_SEARCH.allocate(size(160.0, 40.0), search_slot);
        assert_eq!(search_narrow.logical.width, 152.0);
        assert_eq!(search_wide.logical.width, 160.0);
        assert!(!search_narrow.wide && search_wide.wide);
    }

    #[test]
    fn explicit_requests_clamp_to_the_slot_but_never_below_minimum() {
        let task = TASK_ITEM.allocate(size(240.0, 40.0), size(152.0, 40.0));
        assert_eq!(task.logical.width, 152.0);
        assert!(task.wide);
        assert!(task.width_axis.clamped_high);
        assert!(!task.overflow());

        let search = TASKBAR_SEARCH.allocate(size(360.0, 40.0), size(152.0, 40.0));
        assert_eq!(search.logical.width, 152.0);
        assert!(!search.wide);

        // A 32 px slot still keeps the 40 px search entry and reports
        // overflow: C-210 scrolls, it never shrinks below the minimum.
        let short_search = TASKBAR_SEARCH.allocate(size(40.0, 40.0), size(32.0, 40.0));
        assert_eq!(short_search.logical.width, 40.0);
        assert!(short_search.width_axis.overflow);
        assert!(short_search.overflow());
        assert!(short_search.width_axis.available == 32.0);
        assert!(!short_search.wide);
    }

    #[test]
    fn taskbar_windows_keep_frozen_thickness_and_reflect_group_geometry() {
        let available = size(1920.0, 64.0);
        let tasks_400 = TASKBAR_TASKS.allocate(size(400.0, 64.0), available);
        let tasks_452 = TASKBAR_TASKS.allocate(size(452.0, 64.0), available);
        let tray = TASKBAR_TRAY.allocate(size(400.0, 64.0), available);
        assert_eq!(tasks_400.logical, size(400.0, 64.0));
        assert_eq!(tasks_452.logical, size(452.0, 64.0));
        assert_eq!(tray.logical, size(200.0, 64.0));

        let group_400 = layout_horizontal_group(
            size(1920.0, 1080.0),
            &[
                TaskbarWindowSpec::flexible(
                    "window.tasks",
                    tasks_400.logical.width,
                    128.0,
                    1.0,
                    tasks_400.logical.height,
                ),
                TaskbarWindowSpec::fixed("window.tray", tray.logical.width, tray.logical.height),
            ],
            TASKBAR_HORIZONTAL_GAP,
            16.0,
        );
        let group_452 = layout_horizontal_group(
            size(1920.0, 1080.0),
            &[
                TaskbarWindowSpec::flexible(
                    "window.tasks",
                    tasks_452.logical.width,
                    128.0,
                    1.0,
                    tasks_452.logical.height,
                ),
                TaskbarWindowSpec::fixed("window.tray", tray.logical.width, tray.logical.height),
            ],
            TASKBAR_HORIZONTAL_GAP,
            16.0,
        );
        assert_eq!(group_400.windows[0].rect.x, 654.0);
        assert_eq!(group_400.windows[1].rect.x, 1066.0);
        assert_eq!(group_400.center_x(), 960.0);
        assert_eq!(group_400.reserve.total(), 80.0);
        assert_eq!(group_452.windows[0].rect.x, 628.0);
        assert_eq!(group_452.windows[1].rect.x, 1092.0);
        assert_eq!(group_452.center_x(), 960.0);

        assert_eq!(
            TASKBAR_SINGLE.recommended(available).logical,
            size(600.0, 64.0)
        );
        assert_eq!(
            TASKBAR_SEARCH_WINDOW.recommended(available).logical,
            size(640.0, 64.0)
        );
        assert_eq!(
            TASKBAR_SINGLE
                .allocate(size(9999.0, 64.0), available)
                .logical
                .width,
            1920.0
        );
    }

    #[test]
    fn taskbar_flex_compresses_to_minimum_then_moves_tail_to_more_in_order() {
        let requests = vec![
            TaskbarFlexItem {
                id: "widget.workspace-switcher".into(),
                kind: TaskbarItemKind::Workspace {
                    name: "工作 1".into(),
                },
                width_request: None,
            },
            task("task-1", "终端"),
            task("task-2", "文件"),
            task("task-3", "浏览器"),
            task("task-4", "编辑器"),
        ];
        let layout = allocate_taskbar_flex(160.0, 4.0, &requests);
        assert_eq!(layout.visible_order, vec![0, 1]);
        assert_eq!(layout.overflow_order, vec![2, 3, 4]);
        let visible_ids: Vec<&str> = layout
            .visible_items()
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(visible_ids, vec!["widget.workspace-switcher", "task-1"]);
        let overflow_ids: Vec<&str> = layout
            .overflow_items()
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(overflow_ids, vec!["task-2", "task-3", "task-4"]);
        for visible in layout.visible_items() {
            assert_eq!(visible.allocation.logical.width, 40.0);
            assert_eq!(visible.allocation.logical.height, 40.0);
        }
        for overflow in layout.overflow_items() {
            assert!(overflow.in_more && !overflow.visible);
        }
        let more = layout.more.expect("overflow shows a more slot");
        assert_eq!(more.logical, size(40.0, 40.0));
        assert!(!layout.scroll);
        assert_eq!(layout.scroll_extent, 128.0);
        // Workspace switcher never enters the task or tray overflow menu.
        assert!(layout
            .overflow_items()
            .iter()
            .all(|item| !matches!(item.kind, TaskbarItemKind::Workspace { .. })));
    }

    #[test]
    fn taskbar_flex_keeps_search_entry_and_scrolls_when_only_32_px_remain() {
        let requests = vec![TaskbarFlexItem {
            id: "widget.taskbar-search".into(),
            kind: TaskbarItemKind::Search {
                text: String::new(),
                placeholder: "搜索应用".into(),
            },
            width_request: Some(40.0),
        }];
        let layout = allocate_taskbar_flex(32.0, 4.0, &requests);
        let search = &layout.items[0];
        assert!(search.visible && !search.in_more);
        assert_eq!(search.allocation.logical, size(40.0, 40.0));
        assert!(search.allocation.width_axis.overflow);
        assert!(layout.scroll);
        assert!(layout.more.is_none());
        assert_eq!(layout.overflow_width, 8.0);
        match &search.content {
            FlexItemContent::Search {
                show_input,
                show_placeholder,
                placeholder,
                ..
            } => {
                assert!(!show_input && !show_placeholder && placeholder.is_none());
            }
            other => panic!("expected search content, got {other:?}"),
        }
    }

    #[test]
    fn taskbar_flex_restores_items_to_original_order_when_space_returns() {
        let requests = vec![
            TaskbarFlexItem {
                id: "widget.workspace-switcher".into(),
                kind: TaskbarItemKind::Workspace {
                    name: "工作 1".into(),
                },
                width_request: None,
            },
            task("task-1", "终端"),
            task("task-2", "文件"),
            task("task-3", "浏览器"),
        ];
        let tight = allocate_taskbar_flex(128.0, 4.0, &requests);
        assert!(tight.more.is_some());
        assert!(tight.overflow_order.len() >= 2);

        let restored = allocate_taskbar_flex(1200.0, 4.0, &requests);
        assert_eq!(restored.visible_order, vec![0, 1, 2, 3]);
        assert!(restored.overflow_order.is_empty());
        assert!(restored.more.is_none());
        assert!(!restored.scroll);
        let ids: Vec<&str> = restored
            .items
            .iter()
            .filter(|item| item.visible)
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(
            ids,
            vec!["widget.workspace-switcher", "task-1", "task-2", "task-3"]
        );
        // Surplus expansion keeps explicit requests untouched; flexible items
        // stay within their declared maxima.
        assert!(restored.items[1].allocation.logical.width <= 240.0);
    }

    #[test]
    fn workspace_switcher_clock_and_search_content_follow_their_breakpoints() {
        let workspace_slot = size(160.0, 40.0);
        let workspace_request = TaskbarFlexItem {
            id: "widget.workspace-switcher".into(),
            kind: TaskbarItemKind::Workspace {
                name: "工作区 1".into(),
            },
            width_request: Some(80.0),
        };
        let narrow = WORKSPACE_SWITCHER.allocate(size(80.0, 40.0), workspace_slot);
        let wide = WORKSPACE_SWITCHER.allocate(size(88.0, 40.0), workspace_slot);
        for (allocation, expected_name) in [(&narrow, false), (&wide, true)] {
            match taskbar_item_content(&workspace_request, allocation) {
                FlexItemContent::Workspace {
                    show_name,
                    screen_reader,
                } => {
                    assert_eq!(show_name, expected_name);
                    assert_eq!(screen_reader, "工作区 1");
                }
                other => panic!("expected workspace content, got {other:?}"),
            }
        }

        let clock_request = TaskbarFlexItem {
            id: "widget.clock".into(),
            kind: TaskbarItemKind::Tray {
                short_label: "12月18日".into(),
                screen_reader: "18:00 · 2026年12月18日".into(),
            },
            width_request: Some(40.0),
        };
        let clock_slot = size(56.0, 40.0);
        for (width, expected_label) in [(40.0, false), (48.0, true)] {
            let allocation = TRAY_ITEM.allocate(size(width, 40.0), clock_slot);
            assert_eq!(allocation.logical.width, width);
            match taskbar_item_content(&clock_request, &allocation) {
                FlexItemContent::Tray {
                    show_short_label,
                    short_label,
                    screen_reader,
                } => {
                    assert_eq!(show_short_label, expected_label);
                    // The short label is the formatted date, never the time;
                    // the screen reader still receives both time and date.
                    assert_eq!(short_label, "12月18日");
                    assert!(screen_reader.contains("18:00"));
                    assert!(screen_reader.contains("2026年12月18日"));
                }
                other => panic!("expected tray content, got {other:?}"),
            }
        }

        let search_request = TaskbarFlexItem {
            id: "widget.taskbar-search".into(),
            kind: TaskbarItemKind::Search {
                text: String::new(),
                placeholder: "搜索应用".into(),
            },
            width_request: None,
        };
        let search_slot = size(360.0, 40.0);
        let narrow_search = TASKBAR_SEARCH.allocate(size(152.0, 40.0), search_slot);
        let wide_search = TASKBAR_SEARCH.allocate(size(160.0, 40.0), search_slot);
        match taskbar_item_content(&search_request, &narrow_search) {
            FlexItemContent::Search {
                show_input,
                show_placeholder,
                placeholder,
                ..
            } => {
                assert!(!show_input);
                assert!(!show_placeholder);
                assert!(placeholder.is_none());
            }
            other => panic!("expected narrow search content, got {other:?}"),
        }
        match taskbar_item_content(&search_request, &wide_search) {
            FlexItemContent::Search {
                show_input,
                show_placeholder,
                placeholder,
                ..
            } => {
                assert!(show_input && show_placeholder);
                assert_eq!(placeholder.as_deref(), Some("搜索应用"));
            }
            other => panic!("expected wide search content, got {other:?}"),
        }
    }

    #[test]
    fn start_menu_grid_tracks_fit_breakpoint_inputs_and_widget_maxima() {
        let breakpoint_popup = StartMenuGrid::new(size(880.0, 560.0));
        assert!(breakpoint_popup.widget_area("widget.start-search").width >= 640.0);
        for (widget_id, allocation) in [
            ("widget.pinned-apps", PINNED_APPS),
            ("widget.recent-items", RECENT_ITEMS),
            ("widget.app-list", APP_LIST),
            ("widget.user-menu", USER_MENU),
            ("widget.power-menu", POWER_MENU),
        ] {
            let area = breakpoint_popup.widget_area(widget_id);
            let (request_width, request_height) = match widget_id {
                "widget.pinned-apps" | "widget.recent-items" => (480.0, 128.0),
                "widget.app-list" => (320.0, 256.0),
                "widget.user-menu" => (192.0, 64.0),
                _ => (128.0, 48.0),
            };
            let allocated = allocation.allocate(size(request_width, request_height), area);
            assert_eq!(
                allocated.logical,
                size(request_width, request_height),
                "{widget_id} breakpoint input must fit in 880x560"
            );
        }

        let max_popup = StartMenuGrid::new(size(960.0, 720.0));
        for (widget_id, allocation, maximum) in [
            ("widget.start-search", START_SEARCH, size(872.0, 48.0)),
            ("widget.pinned-apps", PINNED_APPS, size(552.0, 168.0)),
            ("widget.recent-items", RECENT_ITEMS, size(552.0, 168.0)),
            ("widget.app-list", APP_LIST, size(392.0, 352.0)),
            ("widget.user-menu", USER_MENU, size(320.0, 96.0)),
            ("widget.power-menu", POWER_MENU, size(152.0, 64.0)),
        ] {
            let area = max_popup.widget_area(widget_id);
            let allocated = allocation.allocate(maximum, area);
            assert_eq!(
                allocated.logical, maximum,
                "{widget_id} maximum must fit in 960x720"
            );
            assert!(!allocated.width_axis.clamped_high);
            assert!(!allocated.height_axis.clamped_high);
        }

        // Every one of the 12 x 4 Grid tracks belongs to exactly one widget and
        // pinned apps never overlaps recent items.
        let mut cells = [[0u32; START_MENU_ROWS as usize]; START_MENU_COLUMNS as usize];
        for (_, column, row, column_span, row_span) in START_MENU_WIDGET_AREAS {
            for column_index in column - 1..column - 1 + column_span {
                for row_index in row - 1..row - 1 + row_span {
                    cells[column_index as usize][row_index as usize] += 1;
                }
            }
        }
        assert!(cells.iter().flatten().all(|&count| count == 1));
    }

    #[test]
    fn pinned_apps_plan_first_screen_rows_and_scroll_axes() {
        let names: Vec<String> = (1..=9).map(|index| format!("app-{index}")).collect();
        let cases = [
            (
                size(880.0, 560.0),
                size(480.0, 120.0),
                7,
                1,
                ScrollAxis::Horizontal,
                true,
            ),
            (
                size(880.0, 560.0),
                size(480.0, 128.0),
                7,
                2,
                ScrollAxis::None,
                true,
            ),
            (
                size(880.0, 560.0),
                size(472.0, 128.0),
                4,
                2,
                ScrollAxis::Vertical,
                false,
            ),
            (
                size(960.0, 720.0),
                size(552.0, 96.0),
                7,
                1,
                ScrollAxis::Horizontal,
                true,
            ),
        ];
        for (popup, request, columns, rows, axis, labeled) in cases {
            let grid = StartMenuGrid::new(popup);
            let allocation = PINNED_APPS.allocate(request, grid.widget_area("widget.pinned-apps"));
            assert_eq!(allocation.logical, request);
            let plan = pinned_apps_plan(&allocation, &names);
            assert_eq!(plan.columns_per_row, columns);
            assert_eq!(plan.rows_on_screen, rows);
            assert_eq!(plan.labeled, labeled);
            assert_eq!(plan.scroll_axis, axis);
            let first_screen = plan.first_screen();
            assert!(first_screen.iter().all(|item| item.labeled == labeled));
            let capacity = columns as usize * rows as usize;
            assert_eq!(first_screen.len(), capacity.min(9));
            if axis != ScrollAxis::None {
                assert_eq!(capacity, first_screen.len(), "overflow must exist");
            }
            assert_eq!(plan.items.len(), 9);
            assert_eq!(
                plan.items
                    .iter()
                    .map(|item| item.name.as_str())
                    .collect::<Vec<_>>(),
                names.iter().map(String::as_str).collect::<Vec<_>>()
            );
            // Reaching and selecting the ninth item keeps its identity and
            // fixed order in every tier.
            let ninth = plan.select(8).expect("ninth item");
            assert_eq!(ninth.name, "app-9");
            assert_eq!(ninth.index, 8);
        }
    }

    #[test]
    fn start_menu_widget_fields_follow_width_and_height_thresholds() {
        let grid = StartMenuGrid::new(size(880.0, 560.0));
        let max_grid = StartMenuGrid::new(size(960.0, 720.0));

        let search_narrow =
            START_SEARCH.allocate(size(632.0, 48.0), grid.widget_area("widget.start-search"));
        let search_wide =
            START_SEARCH.allocate(size(640.0, 48.0), grid.widget_area("widget.start-search"));
        let narrow_plan = search_plan(&search_narrow);
        let wide_plan = search_plan(&search_wide);
        assert!(narrow_plan.show_input && !narrow_plan.show_hint);
        assert!(wide_plan.show_input && wide_plan.show_hint);
        assert_eq!(
            START_SEARCH
                .allocate(
                    size(872.0, 48.0),
                    max_grid.widget_area("widget.start-search")
                )
                .logical,
            size(872.0, 48.0)
        );

        let recent_narrow =
            RECENT_ITEMS.allocate(size(472.0, 128.0), grid.widget_area("widget.recent-items"));
        let recent_wide =
            RECENT_ITEMS.allocate(size(480.0, 128.0), grid.widget_area("widget.recent-items"));
        assert!(!recent_items_plan(&recent_narrow).show_time_source);
        assert!(recent_items_plan(&recent_wide).show_time_source);
        let recent_short =
            RECENT_ITEMS.allocate(size(480.0, 120.0), grid.widget_area("widget.recent-items"));
        assert_eq!(recent_items_plan(&recent_short).rows, 1);
        assert_eq!(
            recent_items_plan(&recent_short).scroll_axis,
            ScrollAxis::Horizontal
        );
        assert_eq!(recent_items_plan(&recent_wide).rows, 2);

        let app_narrow = APP_LIST.allocate(size(312.0, 256.0), grid.widget_area("widget.app-list"));
        let app_wide = APP_LIST.allocate(size(320.0, 256.0), grid.widget_area("widget.app-list"));
        assert!(!app_list_plan(&app_narrow).show_category);
        assert!(app_list_plan(&app_wide).show_category);
        let app_short = APP_LIST.allocate(size(320.0, 248.0), grid.widget_area("widget.app-list"));
        assert_eq!(app_list_plan(&app_short).columns, 1);
        assert_eq!(app_list_plan(&app_wide).columns, 2);
        assert_eq!(
            APP_LIST
                .allocate(size(320.0, 256.0), grid.widget_area("widget.app-list"))
                .logical
                .height,
            256.0
        );

        for (width, expected) in [(184.0, false), (192.0, true)] {
            let allocation =
                USER_MENU.allocate(size(width, 64.0), grid.widget_area("widget.user-menu"));
            assert_eq!(allocation.logical.width, width);
            assert_eq!(user_menu_plan(&allocation).show_account_name, expected);
        }
        for (width, expected) in [(120.0, false), (128.0, true)] {
            let allocation =
                POWER_MENU.allocate(size(width, 48.0), grid.widget_area("widget.power-menu"));
            assert_eq!(allocation.logical.width, width);
            assert_eq!(power_menu_plan(&allocation).show_text, expected);
        }
    }

    #[test]
    fn quick_root_two_column_rows_track_height_and_card_tiers() {
        let recommended = quick_root_layout(size(384.0, 512.0));
        assert_eq!(recommended.columns, 2);
        assert!(approx(recommended.card_width, 176.0));
        assert!(approx(recommended.card_height, 472.0 / 3.0));
        assert_eq!(recommended.fully_visible, 6);
        assert!(recommended.all_visible);
        assert_eq!(recommended.scroll_remainder, 0.0);

        // Root 384x400 gives a 120 px row track, so a 128 px card request is
        // clamped to 120 and stays below the height breakpoint.
        let short_root = quick_root_layout(size(384.0, 400.0));
        assert!(approx(short_root.card_height, 120.0));
        let short_card = short_root.allocate_card(0, Some(size(176.0, 128.0)), None);
        assert_eq!(short_card.allocation.logical, size(176.0, 120.0));
        assert!(short_card.allocation.height_axis.clamped_high);
        assert!(!short_card.allocation.tall);
        assert!(!short_card.content.show_secondary);
        assert!(short_card.content.primary_single_line);

        let tall_root = quick_root_layout(size(384.0, 424.0));
        assert!(approx(tall_root.card_height, 128.0));
        let tall_card = tall_root.allocate_card(0, Some(size(176.0, 128.0)), None);
        assert_eq!(tall_card.allocation.logical, size(176.0, 128.0));
        assert!(tall_card.allocation.tall);

        // Width breakpoint at 160 px uses the real 176 px column.
        for (width, wide) in [(152.0, false), (160.0, true)] {
            let placement = recommended.allocate_card(0, Some(size(width, 128.0)), None);
            assert_eq!(placement.allocation.logical, size(width, 128.0));
            assert_eq!(placement.allocation.wide, wide);
            assert_eq!(placement.content.show_status_label, wide);
            assert_eq!(placement.content.show_secondary, wide);
            assert!(!placement.content.primary_single_line);
        }

        // Root 480 two-column: 240 request clips to the 224 px column.
        let max_two_columns = quick_root_layout(size(480.0, 720.0));
        assert!(approx(max_two_columns.card_width, 224.0));
        let max_card = max_two_columns.allocate_card(0, Some(size(240.0, 160.0)), None);
        assert_eq!(max_card.allocation.logical, size(224.0, 160.0));
        assert!(max_card.allocation.width_axis.clamped_high);
        assert!(max_card.allocation.wide && max_card.allocation.tall);
        assert!(max_card.content.show_status_label && max_card.content.show_secondary);

        // Single-column root 320 can allocate a 240 px card without clipping.
        let single_max = quick_root_layout(size(320.0, 400.0));
        assert!(approx(single_max.card_width, 296.0));
        let wide_card = single_max.allocate_card(0, Some(size(240.0, 96.0)), None);
        assert_eq!(wide_card.allocation.logical, size(240.0, 96.0));
        assert!(!wide_card.allocation.width_axis.clamped_high);

        // Only the audio card carries the volume control; there is no seventh
        // volume card.
        let ids: Vec<&str> = (0..6)
            .map(|index| recommended.allocate_card(index, None, None).id)
            .collect();
        assert_eq!(ids, QUICK_CARD_IDS.to_vec());
        let cards: Vec<QuickCardPlacement> = (0..6)
            .map(|index| recommended.allocate_card(index, None, None))
            .collect();
        assert!(cards[1].content.volume_control);
        assert!(cards
            .iter()
            .enumerate()
            .all(|(index, card)| card.content.volume_control == (index == 1)));
    }

    #[test]
    fn quick_root_single_column_scroll_and_visible_card_counts() {
        let narrow = quick_root_layout(size(376.0, 512.0));
        assert_eq!(narrow.columns, 1);
        assert_eq!(narrow.fully_visible, 4);
        assert_eq!(narrow.partial_visible, 1);
        assert_eq!(narrow.scroll_remainder, 128.0);
        assert!(!narrow.all_visible);
        // Offset 0 shows network..DND fully with brightness partly visible;
        // scrolling to the end reveals the capture card.
        assert!(narrow.card_fully_visible_at(0, 0.0));
        assert!(narrow.card_fully_visible_at(3, 0.0));
        assert!(!narrow.card_fully_visible_at(4, 0.0));
        assert!(narrow.card_visible_at(4, 0.0));
        assert!(narrow.card_fully_visible_at(5, narrow.scroll_remainder));
        assert!(!narrow.card_fully_visible_at(0, narrow.scroll_remainder));

        for (height, expected) in [
            (424.0, 3),
            (432.0, 4),
            (528.0, 4),
            (536.0, 5),
            (632.0, 5),
            (640.0, 6),
        ] {
            let layout = quick_root_layout(size(376.0, height));
            assert_eq!(
                layout.fully_visible, expected,
                "height {height} complete cards"
            );
        }
        let no_overflow = quick_root_layout(size(376.0, 640.0));
        assert_eq!(no_overflow.scroll_remainder, 0.0);
        assert!(no_overflow.all_visible);
        assert_eq!(no_overflow.fully_visible, 6);
    }

    #[test]
    fn quick_root_missing_card_keeps_slot_and_marks_placeholder() {
        let layout = quick_root_layout(size(384.0, 512.0));
        let complete: Vec<QuickCardPlacement> = (0..6)
            .map(|index| layout.allocate_card(index, None, None))
            .collect();
        let mut with_missing = complete.clone();
        with_missing[2] = layout.allocate_card(2, None, Some("蓝牙服务离线".to_string()));
        for index in 0..6 {
            assert_eq!(with_missing[index].area, complete[index].area);
            assert_eq!(with_missing[index].column, complete[index].column);
            assert_eq!(with_missing[index].row, complete[index].row);
            if index != 2 {
                assert_eq!(with_missing[index].content, complete[index].content);
                assert!(!with_missing[index].content.placeholder);
            }
        }
        assert!(with_missing[2].content.placeholder);
        assert_eq!(
            with_missing[2].content.missing_reason.as_deref(),
            Some("蓝牙服务离线")
        );
        assert!(!with_missing[2].content.show_primary);
    }

    #[test]
    fn quick_details_intersect_width_fields_and_height_detail_visibility() {
        for (kind, capability, cases) in [
            (
                QuickDetailKind::Network,
                &NETWORK_DETAILS,
                [
                    (size(352.0, 480.0), false, true, false),
                    (size(360.0, 472.0), true, false, true),
                    (size(360.0, 480.0), true, true, false),
                ],
            ),
            (
                QuickDetailKind::Audio,
                &AUDIO_DEVICES,
                [
                    (size(352.0, 400.0), false, true, false),
                    (size(360.0, 392.0), true, false, true),
                    (size(360.0, 400.0), true, true, false),
                ],
            ),
        ] {
            let slot = if kind == QuickDetailKind::Network {
                size(480.0, 640.0)
            } else {
                size(480.0, 560.0)
            };
            for (request, extra_field, same_screen, scrolls) in cases {
                let allocation = capability.allocate(request, slot);
                assert_eq!(allocation.logical, request);
                let content = quick_detail_content(kind, &allocation);
                assert_eq!(
                    content.show_extra_field, extra_field,
                    "{kind:?} {request:?}"
                );
                assert_eq!(
                    content.show_name_only_row, !extra_field,
                    "{kind:?} {request:?}"
                );
                assert_eq!(content.detail_same_screen, same_screen);
                assert_eq!(content.scroll_to_detail, scrolls);
                assert!(content.row_single_line && content.screen_reader_full_name);
            }
        }

        let mut panel = quick_all_missing_layout(size(240.0, 120.0), size(400.0, 240.0));
        assert_eq!(panel.logical, size(240.0, 120.0));
        panel = quick_all_missing_layout(size(320.0, 160.0), size(400.0, 240.0));
        assert_eq!(panel.logical, size(320.0, 160.0));
        panel = quick_all_missing_layout(size(400.0, 240.0), size(400.0, 240.0));
        assert_eq!(panel.logical, size(400.0, 240.0));
        assert!(QUICK_ALL_MISSING_PANEL.width.breakpoint.is_none());
        assert!(QUICK_ALL_MISSING_PANEL.height.breakpoint.is_none());
        let content = quick_all_missing_content(&panel);
        assert!(content.shows_reason && content.scrolls);
    }

    #[test]
    fn notification_surfaces_show_fields_only_when_both_axes_allow() {
        let center_slot = size(480.0, 800.0);
        for (request, wide, tall) in [
            (size(392.0, 592.0), false, false),
            (size(400.0, 600.0), true, true),
            (size(480.0, 800.0), true, true),
        ] {
            let allocation = NOTIFICATION_CENTER.allocate(request, center_slot);
            assert_eq!(allocation.logical, request);
            let content = notification_center_content(&allocation);
            assert_eq!(content.actions_beside_body, wide);
            assert_eq!(content.list_and_group_titles_same_screen, tall);
            assert_eq!(content.list_scrolls, !tall);
        }

        let banner_slot = size(640.0, 128.0);
        let narrow = NOTIFICATION_BANNER.allocate(size(472.0, 88.0), banner_slot);
        let wide_short = NOTIFICATION_BANNER.allocate(size(480.0, 88.0), banner_slot);
        let both = NOTIFICATION_BANNER.allocate(size(480.0, 96.0), banner_slot);
        assert_eq!(notification_banner_content(&narrow).max_actions, 0);
        assert_eq!(notification_banner_content(&narrow).body_lines, 2);
        assert!(notification_banner_content(&narrow).body_scrolls);
        assert_eq!(notification_banner_content(&wide_short).max_actions, 2);
        assert!(notification_banner_content(&wide_short).body_scrolls);
        assert_eq!(notification_banner_content(&both).body_lines, 3);
        assert!(!notification_banner_content(&both).body_scrolls);

        let toast_slot = size(480.0, 80.0);
        for (request, max_lines) in [
            (size(352.0, 64.0), 1),
            (size(360.0, 56.0), 1),
            (size(360.0, 64.0), 2),
        ] {
            let allocation = TOAST.allocate(request, toast_slot);
            assert_eq!(allocation.logical, request);
            let content = toast_content(&allocation);
            assert_eq!(content.max_lines, max_lines, "{request:?}");
            assert_eq!(content.truncated, max_lines == 1);
            assert!(content.screen_reader_full_message);
            assert!(!content.enters_history);
            assert!(!content.increments_unread);
            assert!(!content.takes_focus);
        }
    }

    #[test]
    fn desktop_card_keeps_secondary_and_action_after_first_screen_when_short() {
        let slot = size(320.0, 240.0);
        let narrow = DESKTOP_CARD.allocate(size(152.0, 128.0), slot);
        assert!(!narrow.wide && narrow.tall);
        let narrow_content = desktop_card_content(&narrow);
        assert!(!narrow_content.show_secondary);
        assert!(!narrow_content.show_action);
        assert!(!narrow_content.secondary_on_first_screen);
        assert!(!narrow_content.scroll_reveals_secondary_and_action);

        let wide_short = DESKTOP_CARD.allocate(size(160.0, 120.0), slot);
        assert!(wide_short.wide && !wide_short.tall);
        let wide_short_content = desktop_card_content(&wide_short);
        assert!(wide_short_content.show_secondary && wide_short_content.show_action);
        assert!(!wide_short_content.secondary_on_first_screen);
        assert!(!wide_short_content.action_on_first_screen);
        assert!(wide_short_content.scroll_reveals_secondary_and_action);

        let both = DESKTOP_CARD.allocate(size(160.0, 128.0), slot);
        assert!(both.wide && both.tall);
        let both_content = desktop_card_content(&both);
        assert!(both_content.show_secondary && both_content.show_action);
        assert!(both_content.secondary_on_first_screen && both_content.action_on_first_screen);
        assert!(!both_content.scroll_reveals_secondary_and_action);
    }

    #[test]
    fn desktop_other_units_follow_their_frozen_content_breakpoints() {
        let icon_slot = size(96.0, 48.0);
        let icon_narrow = DESKTOP_ICON.allocate(size(72.0, 48.0), icon_slot);
        let icon_wide = DESKTOP_ICON.allocate(size(80.0, 48.0), icon_slot);
        assert!(!desktop_icon_content(&icon_narrow).show_status_sublabel);
        assert!(desktop_icon_content(&icon_wide).show_status_sublabel);
        assert_eq!(
            DESKTOP_ICON.allocate(size(48.0, 48.0), icon_slot).logical,
            size(48.0, 48.0)
        );

        let shortcut_slot = size(128.0, 96.0);
        let shortcut_narrow = DESKTOP_SHORTCUT.allocate(size(88.0, 72.0), shortcut_slot);
        assert_eq!(shortcut_content(&shortcut_narrow).max_name_lines, 1);
        assert!(!shortcut_content(&shortcut_narrow).show_badge_status);
        let shortcut_wide = DESKTOP_SHORTCUT.allocate(size(96.0, 72.0), shortcut_slot);
        assert_eq!(shortcut_content(&shortcut_wide).max_name_lines, 2);
        assert!(!shortcut_content(&shortcut_wide).show_badge_status);
        let shortcut_tall = DESKTOP_SHORTCUT.allocate(size(96.0, 80.0), shortcut_slot);
        assert!(shortcut_content(&shortcut_tall).show_badge_status);

        let preview_slot = size(400.0, 280.0);
        let preview_narrow = WORKSPACE_PREVIEW.allocate(size(232.0, 152.0), preview_slot);
        assert!(!workspace_preview_content(&preview_narrow).show_status_actions);
        assert!(workspace_preview_content(&preview_narrow).preview_scrolls);
        let preview_wide = WORKSPACE_PREVIEW.allocate(size(240.0, 160.0), preview_slot);
        assert!(workspace_preview_content(&preview_wide).show_status_actions);
        assert!(!workspace_preview_content(&preview_wide).preview_scrolls);
    }

    #[test]
    fn settings_editor_and_playground_switch_layout_from_actual_frames() {
        let editor_slot = size(1920.0, 1200.0);
        let editor_narrow_short = SETTINGS_EDITOR.allocate(size(1112.0, 712.0), editor_slot);
        let narrow = settings_editor_content(&editor_narrow_short);
        assert_eq!(narrow.nav_rail_width, 64.0);
        assert!(!narrow.nav_text);
        assert!(narrow.panes_stacked);

        let editor_narrow_tall = SETTINGS_EDITOR.allocate(size(1112.0, 720.0), editor_slot);
        let narrow_tall = settings_editor_content(&editor_narrow_tall);
        assert_eq!(narrow_tall.nav_rail_width, 64.0);
        assert!(!narrow_tall.nav_text);
        assert!(!narrow_tall.panes_stacked);

        let editor_wide_short = SETTINGS_EDITOR.allocate(size(1120.0, 712.0), editor_slot);
        let wide_short = settings_editor_content(&editor_wide_short);
        assert_eq!(wide_short.nav_rail_width, 240.0);
        assert!(wide_short.nav_text);
        assert!(wide_short.panes_stacked);

        let editor_wide_tall = SETTINGS_EDITOR.allocate(size(1120.0, 720.0), editor_slot);
        let wide_tall = settings_editor_content(&editor_wide_tall);
        assert_eq!(wide_tall.nav_rail_width, 240.0);
        assert!(wide_tall.nav_text);
        assert!(!wide_tall.panes_stacked);
        assert_eq!(
            SETTINGS_EDITOR
                .allocate(size(960.0, 640.0), editor_slot)
                .logical,
            size(960.0, 640.0)
        );

        let playground_slot = size(1920.0, 1200.0);
        let playground_narrow_short = PLAYGROUND.allocate(size(952.0, 632.0), playground_slot);
        let p_narrow_short = playground_content(&playground_narrow_short);
        assert_eq!(p_narrow_short.control_rail_width, 64.0);
        assert!(!p_narrow_short.control_text);
        assert!(p_narrow_short.tool_column_scrolls);
        assert!(!p_narrow_short.tools_and_preview_same_screen);

        let playground_narrow_tall = PLAYGROUND.allocate(size(952.0, 640.0), playground_slot);
        let p_narrow_tall = playground_content(&playground_narrow_tall);
        assert_eq!(p_narrow_tall.control_rail_width, 64.0);
        assert!(!p_narrow_tall.tool_column_scrolls);
        assert!(p_narrow_tall.tools_and_preview_same_screen);

        let playground_wide_short = PLAYGROUND.allocate(size(960.0, 632.0), playground_slot);
        let p_wide_short = playground_content(&playground_wide_short);
        assert_eq!(p_wide_short.control_rail_width, 240.0);
        assert!(p_wide_short.control_text);
        assert!(p_wide_short.tool_column_scrolls);
        assert!(!p_wide_short.tools_and_preview_same_screen);

        let playground_wide_tall = PLAYGROUND.allocate(size(960.0, 640.0), playground_slot);
        let p_wide_tall = playground_content(&playground_wide_tall);
        assert_eq!(p_wide_tall.control_rail_width, 240.0);
        assert!(p_wide_tall.control_text);
        assert!(!p_wide_tall.tool_column_scrolls);
        assert!(p_wide_tall.tools_and_preview_same_screen);
        assert_eq!(
            PLAYGROUND
                .allocate(size(800.0, 560.0), playground_slot)
                .logical,
            size(800.0, 560.0)
        );
    }

    #[test]
    fn failure_placeholder_reveals_recovery_by_scroll_or_focus_until_both_axes_fit() {
        let slot = size(320.0, 160.0);
        let minimum = FAILURE_PLACEHOLDER.allocate(size(80.0, 40.0), slot);
        assert_eq!(minimum.logical, size(80.0, 40.0));
        let maximum = FAILURE_PLACEHOLDER.allocate(size(320.0, 160.0), slot);
        assert_eq!(maximum.logical, size(320.0, 160.0));

        for request in [size(152.0, 80.0), size(160.0, 72.0)] {
            let allocation = FAILURE_PLACEHOLDER.allocate(request, slot);
            assert_eq!(allocation.logical, request);
            let content = failure_placeholder_content(&allocation);
            assert!(content.show_icon && content.show_reason_first_line);
            assert!(!content.recovery_entry_on_first_screen);
            assert!(content.scroll_reveals_recovery);
            assert!(content.focus_move_reveals_recovery);
            assert!(content.screen_reader_full_reason);
            assert!(!content.focus_retries_automatically);
        }

        let both = FAILURE_PLACEHOLDER.allocate(size(160.0, 80.0), slot);
        assert_eq!(both.logical, size(160.0, 80.0));
        let content = failure_placeholder_content(&both);
        assert!(content.recovery_entry_on_first_screen);
        assert!(!content.scroll_reveals_recovery);
        assert!(!content.focus_move_reveals_recovery);
    }

    #[test]
    fn failed_instance_retains_last_frame_and_switches_layout_without_stale_rect() {
        let neighbours = vec![
            NeighbourPlacement {
                id: "widget.left".into(),
                frame: size(48.0, 48.0),
            },
            NeighbourPlacement {
                id: "widget.right".into(),
                frame: size(96.0, 80.0),
            },
        ];
        let available = size(320.0, 160.0);
        let first_failure = place_failed_instance(None, available, true, &neighbours);
        assert_eq!(first_failure.frame, size(160.0, 80.0));
        assert!(!first_failure.retained_last_frame);

        let retained = place_failed_instance(Some(size(152.0, 80.0)), available, true, &neighbours);
        assert_eq!(retained.frame, size(152.0, 80.0));
        assert!(retained.retained_last_frame);
        assert_eq!(retained.neighbours, neighbours);
        assert!(!retained.content.recovery_entry_on_first_screen);
        assert!(retained.content.scroll_reveals_recovery);
        assert!(!retained.content.focus_retries_automatically);

        let retained_176 =
            place_failed_instance(Some(size(176.0, 88.0)), available, true, &neighbours);
        assert_eq!(retained_176.frame, size(176.0, 88.0));
        assert_eq!(retained_176.neighbours, neighbours);

        let recovered = recover_instance_in_place(&retained);
        assert_eq!(recovered.frame, retained.frame);
        assert_eq!(recovered.neighbours, neighbours);

        let reassigned =
            reassign_station_for_layout(&retained, Some(size(160.0, 80.0)), available, true);
        assert_eq!(reassigned.frame, size(160.0, 80.0));
        assert_ne!(reassigned.frame, retained.frame);
        assert!(!reassigned.retained_last_frame);
        assert_eq!(reassigned.neighbours, neighbours);
        assert!(reassigned.content.recovery_entry_on_first_screen);
    }

    #[test]
    fn scale_changes_only_physical_pixels_not_content_tier() {
        let allocation = TASK_ITEM.allocate(size(80.0, 40.0), size(240.0, 40.0));
        assert!(!allocation.wide);
        let physical = UnitCapability::physical(allocation.logical, 1.5);
        assert_eq!(physical, size(120.0, 60.0));
        assert!(!allocation.wide);

        let span = crate::architecture::geometry::WidgetSpan::new(6, 6);
        assert_eq!(span.logical_size(), size(48.0, 48.0));
        assert_eq!(span.physical_size(1.5), size(72.0, 72.0));
    }
}
