pub mod controls;
pub mod overlays;
pub mod widgets;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    AccessibleRole, Align, Application, ApplicationWindow, Box as GtkBox, Button,
    EventControllerKey, Label, Orientation, Overlay, PropagationPhase, Widget,
};
use luwe_sdk_controls::{
    ActionId, ActionSpec, Availability, ControlId, ControlModel, Direction, MessageBar,
    MessageSeverity,
};
use luwe_shell_core::format::{self, FormattedClock};
use luwe_shell_core::ids::AppId;
use luwe_shell_core::model::{DisplayPreferences, PanelEdge, SharingMode, ThemeMode};
use luwe_shell_core::panel::{self, TaskGroup};
use luwe_shell_core::quick;
use luwe_shell_core::shell::{FocusRequest, FocusSource, Overlay as ShellOverlay, ShellController};

use crate::config::{Scenario, UiConfig};
use crate::demo;
use crate::theme;
use controls::{SdkBinding, SdkKind};
use widgets::*;

pub struct AppState {
    pub config: UiConfig,
    pub scenario: Scenario,
    pub controller: ShellController,
    pub theme: ThemeMode,
    pub sdk: Vec<SdkBinding>,
    pub root: GtkBox,
    pub window: ApplicationWindow,
    pub pending_focus: Vec<String>,
    pub local_error: Option<String>,
    pub name_input: String,
    pub calendar_year: i32,
    pub calendar_month: u32,
    pub grid_columns: usize,
    pub refresh_queued: bool,
    pub recovery_notice: bool,
    pub captured: bool,
    pub started_at: Instant,
    pub base_now: chrono::DateTime<chrono::Utc>,
}

pub fn run() -> Result<(), String> {
    if std::env::args().any(|arg| arg == "--self-check") {
        return self_check();
    }
    if std::env::args().any(|arg| arg == "--list-scenarios") {
        for scenario in Scenario::ALL {
            println!("{}", scenario.name());
        }
        return Ok(());
    }
    let config = UiConfig::from_args()?;
    gtk4::init().map_err(|error| format!("GTK 4 初始化失败：{error}"))?;
    let config = Rc::new(config);
    let application = Application::builder()
        .application_id("top.tsic.LuweShell")
        .build();
    let activate_config = Rc::clone(&config);
    application.connect_activate(move |application| {
        if let Err(error) = build_window(application, &activate_config) {
            eprintln!("luwe-shell: {error}");
            application.quit();
        }
    });
    application.run_with_args(&["luwe-shell"]);
    Ok(())
}

fn build_window(application: &Application, config: &Rc<UiConfig>) -> Result<(), String> {
    let mut controller = ShellController::new();
    let (snapshot_theme, recovery) = demo::configure(&mut controller, config.scenario);
    let effective_theme = config.theme_override.unwrap_or(snapshot_theme);
    if let Some(theme_override) = config.theme_override {
        if let Some(snapshot) = controller.snapshot().cloned() {
            let mut snapshot = snapshot;
            snapshot.display.theme = theme_override;
            controller.apply_snapshot(snapshot);
        }
    }

    let display = gdk::Display::default().ok_or_else(|| "没有可用的显示连接".to_string())?;
    let mut display_prefs = controller
        .display()
        .cloned()
        .unwrap_or_else(DisplayPreferences::default);
    display_prefs.theme = effective_theme;
    let provider = gtk4::CssProvider::new();
    provider.load_from_data(&theme::stylesheet(&display_prefs));
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let window = ApplicationWindow::builder()
        .application(application)
        .title("LUWE Shell")
        .default_width(config.width)
        .default_height(config.height)
        .build();
    if config.screenshot_dir.is_some() {
        window.set_size_request(config.width, config.height);
    }
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("shell-root");
    root.set_hexpand(true);
    root.set_vexpand(true);
    if config.reduced_motion {
        root.add_css_class("reduced-motion");
    }
    window.set_child(Some(&root));

    let (calendar_year, calendar_month) = current_calendar_month(&controller);
    let base_now = controller.now();
    let state = Rc::new(RefCell::new(AppState {
        config: Rc::clone(config).as_ref().clone(),
        scenario: config.scenario,
        controller,
        theme: effective_theme,
        sdk: Vec::new(),
        root,
        window: window.clone(),
        pending_focus: Vec::new(),
        local_error: None,
        name_input: String::new(),
        calendar_year,
        calendar_month,
        grid_columns: 1,
        refresh_queued: false,
        recovery_notice: false,
        captured: false,
        started_at: Instant::now(),
        base_now,
    }));

    install_key_controller(&window, &state);
    install_map_focus(&window, &state);
    refresh(&state);
    window.present();

    if recovery {
        let state = Rc::clone(&state);
        glib::timeout_add_local_once(Duration::from_millis(800), move || {
            {
                let mut app = state.borrow_mut();
                demo::recover(&mut app.controller);
                app.theme = app
                    .controller
                    .display()
                    .map(|display| display.theme)
                    .unwrap_or(ThemeMode::Light);
                app.controller.push_toast("已恢复当前状态", true);
                app.recovery_notice = true;
                app.local_error = None;
            }
            queue_refresh(&state);
        });
    }

    let timer_state = Rc::clone(&state);
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let sdk_changed = controls::poll(&timer_state);
        let changed = {
            let mut app = timer_state.borrow_mut();
            let elapsed = app.started_at.elapsed().as_millis() as i64;
            let now = app.base_now + chrono::Duration::milliseconds(elapsed);
            let before_toasts = app.controller.active_toasts().len();
            let expired = app.controller.tick(now);
            let after_toasts = app.controller.active_toasts().len();
            !expired.is_empty() || before_toasts != after_toasts
        };
        if sdk_changed || changed {
            queue_refresh(&timer_state);
        }
        glib::ControlFlow::Continue
    });

    if let Some(script) = &config.script {
        let steps: Vec<String> = script
            .split(',')
            .map(str::trim)
            .filter(|step| !step.is_empty())
            .map(str::to_string)
            .collect();
        schedule_script(&state, steps, 0);
    } else if config.screenshot_dir.is_some() {
        let state = Rc::clone(&state);
        let delay = if recovery { 1700 } else { 800 };
        glib::timeout_add_local_once(Duration::from_millis(delay), move || {
            capture_and_finish(&state);
        });
    }

    Ok(())
}

pub fn queue_refresh(state: &Rc<RefCell<AppState>>) {
    let should_schedule = {
        let mut app = state.borrow_mut();
        if app.refresh_queued {
            false
        } else {
            app.refresh_queued = true;
            true
        }
    };
    if should_schedule {
        let state = Rc::clone(state);
        glib::idle_add_local_once(move || {
            state.borrow_mut().refresh_queued = false;
            refresh(&state);
        });
    }
}

fn refresh(state: &Rc<RefCell<AppState>>) {
    let root = {
        let mut app = state.borrow_mut();
        let request = app.controller.take_focus_request();
        let previous = focused_key(app.root.upcast_ref());
        let mut sdk = Vec::new();
        let mut grid_columns = 1usize;
        let content = {
            let app_ref: &AppState = &app;
            build_root(app_ref, state, &mut sdk, &mut grid_columns)
        };
        let caption = if app.config.caption {
            Some(caption_bar(&app))
        } else {
            None
        };
        let candidates = focus_candidates(&app, &request, previous);
        while let Some(child) = app.root.first_child() {
            app.root.remove(&child);
        }
        if let Some(caption) = caption {
            app.root.append(&caption);
        }
        app.root.append(&content);
        app.sdk = sdk;
        app.grid_columns = grid_columns;
        app.pending_focus = candidates;
        app.root.clone()
    };
    let state = Rc::clone(state);
    glib::idle_add_local_once(move || {
        apply_pending_focus(&root, &state);
    });
}

fn apply_pending_focus(root: &GtkBox, state: &Rc<RefCell<AppState>>) {
    let candidates = state.borrow().pending_focus.clone();
    for key in candidates {
        if let Some(widget) = find_focusable(root.upcast_ref(), &key) {
            if widget.is_sensitive() && widget.is_focusable() {
                if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
                    entry.set_position(entry.text().chars().count() as i32);
                }
                widget.grab_focus();
                break;
            }
        }
    }
}

fn install_map_focus(window: &ApplicationWindow, state: &Rc<RefCell<AppState>>) {
    let state = Rc::clone(state);
    window.connect_map(move |_| {
        let state = Rc::clone(&state);
        glib::idle_add_local_once(move || {
            let root = state.borrow().root.clone();
            apply_pending_focus(&root, &state);
        });
    });
}

fn caption_bar(app: &AppState) -> GtkBox {
    let bar = GtkBox::new(Orientation::Horizontal, 0);
    let theme_name = match app.theme {
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
        ThemeMode::HighContrast => "high-contrast",
    };
    let compact = app.config.width < 640;
    bar.add_css_class("caption-bar");
    if compact {
        bar.add_css_class("caption-bar-compact");
    }
    let text = if compact {
        format!(
            "LUWE · {} · {}×{} · {} · {}",
            app.scenario.name(),
            app.config.width,
            app.config.height,
            theme_name,
            app.config.head_sha
        )
    } else {
        format!(
            "LUWE Shell · {} · {}×{} · {} · head {}",
            app.scenario.name(),
            app.config.width,
            app.config.height,
            theme_name,
            app.config.head_sha
        )
    };
    let label = Label::new(Some(&text));
    label.set_xalign(0.0);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    bar.append(&label);
    bar
}

fn build_root(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
    grid_columns: &mut usize,
) -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    if !app.controller.is_ready() {
        root.append(&status_page(app, state, sdk));
        return root;
    }
    let overlay_open = app.controller.overlay().is_some();
    let feedback = build_feedback(app, state);
    if let Some(feedback) = feedback {
        if overlay_open {
            feedback.set_sensitive(false);
        }
        root.append(&feedback);
    }
    let main = build_main(app, state, sdk, grid_columns);
    main.set_vexpand(true);
    root.append(&main);
    root
}

fn status_page(app: &AppState, state: &Rc<RefCell<AppState>>, sdk: &mut Vec<SdkBinding>) -> GtkBox {
    let page = GtkBox::new(Orientation::Vertical, 0);
    page.set_hexpand(true);
    page.set_vexpand(true);
    page.add_css_class("desktop-bg");
    page.set_valign(Align::Center);
    page.set_halign(Align::Center);
    let card = card(10);
    card.set_width_request((app.config.width - 64).clamp(280, 520));
    card.set_halign(Align::Center);
    card.set_valign(Align::Center);
    card.set_margin_top(24);
    card.set_margin_bottom(24);

    match app.controller.status() {
        luwe_shell_core::model::ReadStatus::Loading => {
            card.set_accessible_role(AccessibleRole::Status);
            card.update_property(&[Property::Label("正在读取当前状态")]);
            card.update_state(&[State::Busy(true)]);
            card.append(&title("正在读取当前状态"));
            card.append(&message("● 正在读取…", "progress-dot"));
            card.append(&secondary(
                "等待本登录合成器确认窗口、输出与设备；旧弹层和旧值不会作为现态显示。",
            ));
            let retry = button(
                state,
                "重新读取",
                "重新读取",
                "正在读取当前状态",
                "status-retry",
                &["plain-button"],
                false,
                Some("正在读取当前状态"),
                |_| {},
            );
            card.append(&retry);
        }
        luwe_shell_core::model::ReadStatus::Error(reason) => {
            card.set_accessible_role(AccessibleRole::Alert);
            card.update_property(&[
                Property::Label("无法读取当前状态"),
                Property::Description(reason),
            ]);
            card.append(&title("无法读取当前状态"));
            card.append(&message(reason, "error"));
            let model = ControlModel::MessageBar(MessageBar {
                control_id: ControlId::new("status-error"),
                status_title: "读取失败".into(),
                body: "可以重试读取本登录的当前状态；旧弹层与旧回执不会恢复。".into(),
                severity: MessageSeverity::Error,
                action: Some(ActionSpec {
                    id: ActionId::new("retry"),
                    label: "重试".into(),
                    primary: true,
                    availability: Availability::Enabled,
                }),
                direction: Direction::Ltr,
            });
            if let Some(widget) = controls::bind(
                sdk,
                SdkKind::Retry,
                model,
                controls::sdk_theme(app.theme),
                app.config.reduced_motion,
            ) {
                card.append(&widget);
            } else {
                card.append(&button(
                    state,
                    "重试",
                    "重试",
                    "重新读取当前状态",
                    "status-retry",
                    &["action-button"],
                    true,
                    None,
                    |app| {
                        let (theme, _) = demo::configure(&mut app.controller, Scenario::Ready);
                        app.theme = theme;
                        app.local_error = None;
                    },
                ));
            }
        }
        luwe_shell_core::model::ReadStatus::Ready => {}
    }
    page.append(&card);
    page
}

fn build_feedback(app: &AppState, state: &Rc<RefCell<AppState>>) -> Option<GtkBox> {
    let banners = app.controller.active_banners();
    let toasts = app.controller.active_toasts();
    if banners.is_empty() && toasts.is_empty() && app.local_error.is_none() {
        return None;
    }
    let stack = GtkBox::new(Orientation::Vertical, 6);
    stack.set_halign(Align::Center);
    stack.set_valign(Align::Start);
    stack.set_margin_top(6);
    stack.set_margin_bottom(4);
    stack.set_width_request((app.config.width - 48).clamp(260, 680));
    if let Some(error) = &app.local_error {
        let label = message(error, "error");
        label.set_accessible_role(AccessibleRole::Alert);
        stack.append(&label);
    }
    for record in banners {
        let banner = GtkBox::new(Orientation::Vertical, 4);
        banner.add_css_class("banner");
        banner.set_accessible_role(AccessibleRole::Group);
        banner.update_property(&[
            Property::Label(&format!(
                "通知横幅，{}，{}",
                record.app_name, record.summary
            )),
            Property::Description(&record.body),
        ]);
        let header = horizontal(8);
        header.append(&section_title(&record.app_name));
        if let Some(clock) = formatted_clock(app.controller.now(), app.controller.formatting()) {
            header.append(&secondary(&clock.time));
        }
        header.append(&spacer());
        let id = record.id;
        header.append(&button(
            state,
            "收起横幅",
            &format!("收起 {} 的通知横幅", record.app_name),
            "只收起横幅，不标已读也不清除通知",
            &format!("banner-dismiss:{id}"),
            &["plain-button"],
            true,
            None,
            move |app| {
                app.controller.dismiss_banner(id);
            },
        ));
        if !record.read {
            header.append(&button(
                state,
                "标为已读",
                &format!("将 {} 的通知标为已读", record.app_name),
                "",
                &format!("banner-read:{id}"),
                &["plain-button"],
                true,
                None,
                move |app| {
                    app.controller.mark_read(id);
                },
            ));
        }
        header.append(&button(
            state,
            "清除",
            &format!("清除 {} 的通知", record.app_name),
            "",
            &format!("banner-clear:{id}"),
            &["plain-button"],
            true,
            None,
            move |app| {
                app.controller.clear_notification(id);
            },
        ));
        banner.append(&header);
        banner.append(&section_title(&record.summary));
        banner.append(&body(&record.body));
        let actions = record.valid_actions();
        if !actions.is_empty() {
            let row = horizontal(6);
            for action in actions {
                let id = record.id;
                let key = action.key.clone();
                row.append(&button(
                    state,
                    &action.label,
                    &format!("{}：{}", record.app_name, action.label),
                    "将动作回传给原通知发送方",
                    &format!("banner-action:{id}:{key}"),
                    &["plain-button"],
                    true,
                    None,
                    move |app| {
                        if let Err(reason) = app.controller.invoke_notification_action(id, &key) {
                            app.local_error = Some(reason);
                        }
                    },
                ));
            }
            banner.append(&row);
        }
        stack.append(&banner);
    }
    for toast in toasts {
        let label = label(&toast.text, &["toast"], true);
        label.set_accessible_role(AccessibleRole::Status);
        label.update_property(&[Property::Label(&format!("即时提示：{}", toast.text))]);
        stack.append(&label);
    }
    Some(stack)
}

fn build_main(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
    grid_columns: &mut usize,
) -> Overlay {
    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    let base = build_shell_base(app, state);
    if app.controller.overlay().is_some() {
        base.set_sensitive(false);
    }
    overlay.set_child(Some(&base));
    if let Some(shell_overlay) = app.controller.overlay().cloned() {
        let scrim = GtkBox::new(Orientation::Vertical, 0);
        scrim.add_css_class("scrim");
        scrim.set_hexpand(true);
        scrim.set_vexpand(true);
        overlay.add_overlay(&scrim);
        let card = build_overlay_card(app, state, &shell_overlay, sdk, grid_columns);
        overlay.add_overlay(&card);
    }
    overlay
}

fn build_shell_base(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let prefs = app.controller.active_panel_preferences();
    let has_panel =
        !app.controller.panel_placements().is_empty() || !app.controller.outputs().is_empty();
    let desktop = build_desktop(app, state);
    if !has_panel || app.controller.panel_hidden() {
        desktop.set_hexpand(true);
        desktop.set_vexpand(true);
        return desktop;
    }
    let thickness = panel::thickness_px(prefs.thickness);
    let horizontal_edge = matches!(prefs.edge, PanelEdge::Bottom | PanelEdge::Top);
    let panel = if horizontal_edge {
        build_panel_horizontal(app, state, prefs.edge, thickness)
    } else {
        build_panel_vertical(app, state, prefs.edge, thickness)
    };
    if horizontal_edge {
        let container = GtkBox::new(Orientation::Vertical, 0);
        desktop.set_vexpand(true);
        if prefs.edge == PanelEdge::Top {
            container.append(&panel);
            container.append(&desktop);
        } else {
            container.append(&desktop);
            container.append(&panel);
        }
        container.set_hexpand(true);
        container.set_vexpand(true);
        container
    } else {
        let container = GtkBox::new(Orientation::Horizontal, 0);
        desktop.set_hexpand(true);
        if prefs.edge == PanelEdge::Left {
            container.append(&panel);
            container.append(&desktop);
        } else {
            container.append(&desktop);
            container.append(&panel);
        }
        container.set_hexpand(true);
        container.set_vexpand(true);
        container
    }
}

fn build_panel_horizontal(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    edge: PanelEdge,
    thickness: f64,
) -> GtkBox {
    let panel = GtkBox::new(Orientation::Vertical, 0);
    panel.add_css_class("panel");
    panel.add_css_class(match edge {
        PanelEdge::Top => "panel-top",
        PanelEdge::Bottom => "panel-bottom",
        PanelEdge::Left => "panel-left",
        PanelEdge::Right => "panel-right",
    });
    let output_width = app.config.width as f64;
    panel.set_size_request(app.config.width, thickness as i32);
    let fixed = gtk4::Fixed::new();
    fixed.set_size_request(app.config.width, thickness as i32);
    let y = ((thickness - 40.0) / 2.0).max(0.0);

    let layout = app
        .controller
        .taskbar_layout(output_width)
        .unwrap_or_else(|| {
            panel::compute_taskbar_layout(&panel::TaskbarLayoutInput {
                output_width,
                metrics: ShellController::taskbar_metrics(),
                has_shared_status: false,
                groups: Vec::new(),
                minimum_collapse: 0,
            })
        });

    let launch_width = if layout.launch_text_visible {
        112.0
    } else {
        40.0
    };
    let launch = build_launch_button(app, state, layout.launch_text_visible, launch_width);
    launch.set_size_request(launch_width as i32, 40);
    fixed.put(&launch, 8.0, y);

    let workspace_x = 8.0 + launch_width + 4.0;
    let workspace_width = (layout.left_width - launch_width - 4.0).max(24.0);
    let workspace =
        build_workspace_button(app, state, layout.workspace_name_visible, workspace_width);
    workspace.set_size_request(workspace_width as i32, 40);
    fixed.put(&workspace, workspace_x, y);

    for (index, group) in layout.in_bar.iter().enumerate() {
        if let Some(rect) = layout.task_rects.get(index) {
            let button = build_task_button(app, state, group);
            button.set_size_request(40, 40);
            fixed.put(&button, rect.x, y);
        }
    }
    if let Some(rect) = layout.more_rect {
        let source_app = layout
            .in_bar
            .first()
            .map(|group| group.app_id.clone())
            .unwrap_or_else(|| AppId::from(""));
        let more = panel_button(
            state,
            "…",
            None,
            "更多应用",
            "展开未放入任务栏的应用",
            "task-more",
            &["panel-button"],
            true,
            None,
            move |app| {
                app.local_error = None;
                app.controller
                    .open_task_overflow(FocusSource::PanelTaskGroup(source_app.clone()));
            },
        );
        more.set_size_request(40, 40);
        fixed.put(&more, rect.x, y);
    }

    let right_x = output_width - 8.0 - layout.right_width;
    let mut cursor = layout.right_width;
    let bell_width = 40.0;
    cursor -= bell_width;
    let bell = build_bell_button(app, state);
    bell.set_size_request(40, 40);
    fixed.put(&bell, right_x + cursor, y);

    let clock_width = if layout.clock_date_visible {
        160.0
    } else {
        56.0
    };
    cursor -= 4.0 + clock_width;
    let clock = build_clock_button(app, state, layout.clock_date_visible);
    clock.set_size_request(clock_width as i32, 40);
    fixed.put(&clock, right_x + cursor, y);

    let quick_width = 40.0;
    cursor -= 4.0 + quick_width;
    let quick = build_quick_button(app, state);
    quick.set_size_request(40, 40);
    fixed.put(&quick, right_x + cursor, y);

    if let Some(summary) = app.controller.sharing_summary() {
        cursor -= 8.0 + 40.0;
        let glyph = match summary.icon {
            quick::SharingIcon::CoControl => "◉",
            quick::SharingIcon::ViewOnly => "◎",
            quick::SharingIcon::PendingStop => "◌",
            quick::SharingIcon::Multiple => "◍",
        };
        let description = summary.description();
        let share = panel_button(
            state,
            glyph,
            None,
            "共享状态",
            &description,
            "panel-share",
            &["panel-button"],
            true,
            None,
            |app| {
                app.local_error = None;
                app.controller
                    .open_sharing_details(FocusSource::PanelSharing);
            },
        );
        share.set_size_request(40, 40);
        share.update_property(&[
            Property::Label("共享状态"),
            Property::Description(&description),
        ]);
        fixed.put(&share, right_x + cursor, y);
    }

    panel.append(&fixed);
    panel
}

fn build_panel_vertical(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    edge: PanelEdge,
    thickness: f64,
) -> GtkBox {
    let panel = GtkBox::new(Orientation::Vertical, 4);
    panel.add_css_class("panel");
    panel.add_css_class(if edge == PanelEdge::Left {
        "panel-left"
    } else {
        "panel-right"
    });
    panel.set_size_request(thickness as i32, -1);
    panel.set_halign(Align::Center);
    panel.set_valign(Align::Fill);
    panel.set_vexpand(true);

    let button_width = thickness.max(40.0) as i32;
    let launch = build_launch_button(app, state, false, thickness);
    launch.set_size_request(button_width, 40);
    panel.append(&launch);
    let workspace = build_workspace_button(app, state, false, thickness);
    workspace.set_size_request(button_width, 40);
    panel.append(&workspace);
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .build();
    let tasks = GtkBox::new(Orientation::Vertical, 4);
    for group in app.controller.task_groups() {
        let task = build_task_button(app, state, &group);
        task.set_size_request(button_width, 40);
        tasks.append(&task);
    }
    scroll.set_child(Some(&tasks));
    scroll.set_vexpand(true);
    panel.append(&scroll);
    let share_slot = app.controller.sharing_summary().is_some();
    if share_slot {
        let share = panel_button(
            state,
            "◉",
            None,
            "共享状态",
            "",
            "panel-share",
            &["panel-button"],
            true,
            None,
            |app| {
                app.controller
                    .open_sharing_details(FocusSource::PanelSharing);
            },
        );
        share.set_size_request(button_width, 40);
        panel.append(&share);
    }
    panel.append(&build_quick_button(app, state));
    let clock = build_clock_button(app, state, false);
    clock.set_size_request(button_width, 40);
    panel.append(&clock);
    let bell = build_bell_button(app, state);
    bell.set_size_request(button_width, 40);
    panel.append(&bell);
    panel
}

fn build_launch_button(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    show_text: bool,
    width: f64,
) -> Button {
    let hotkey_problem = app
        .controller
        .launcher_view()
        .and_then(|view| view.hotkey.problem())
        .map(str::to_string);
    let content = horizontal(4);
    content.set_halign(Align::Center);
    let glyph = label("芦", &["panel-icon"], false);
    content.append(&glyph);
    if show_text {
        let text = vertical(0);
        text.append(&label("启动", &[], false));
        if hotkey_problem.is_some() {
            text.append(&label("快捷键不可用", &["panel-secondary"], false));
        }
        content.append(&text);
    } else if hotkey_problem.is_some() {
        content.append(&label("!", &["badge"], false));
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    widget.set_halign(Align::Center);
    let description = match &hotkey_problem {
        Some(reason) => format!("打开启动器；快捷键不可用：{reason}"),
        None => "打开启动器，聚焦应用搜索".to_string(),
    };
    wire_button(
        state,
        &widget,
        "启动",
        &description,
        "panel-launch",
        &["panel-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.open_launcher(FocusSource::PanelLaunch);
        },
    );
    if width >= 100.0 {
        widget.set_size_request(width as i32, 40);
    }
    widget
}

fn build_workspace_button(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    show_name: bool,
    width: f64,
) -> Button {
    let layout = app.controller.layout();
    let current = layout.and_then(|layout| {
        layout
            .workspaces
            .iter()
            .find(|workspace| workspace.active)
            .or_else(|| {
                layout
                    .current_workspace
                    .as_ref()
                    .and_then(|id| layout.workspace(id.as_str()))
            })
    });
    let name = current
        .map(|workspace| workspace.name.clone())
        .unwrap_or_else(|| "工作区".into());
    let markers = layout
        .map(|layout| {
            layout
                .workspaces
                .iter()
                .map(|workspace| workspace.short_marker.as_str())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let content = if show_name {
        let row = horizontal(6);
        row.set_halign(Align::Center);
        row.append(&label(&name, &[], false));
        if !markers.is_empty() {
            row.append(&label(&markers, &["panel-secondary"], false));
        }
        row
    } else {
        let row = horizontal(0);
        row.set_halign(Align::Center);
        let current_marker = current
            .map(|workspace| workspace.short_marker.clone())
            .unwrap_or_else(|| "•".into());
        row.append(&label(&current_marker, &["panel-icon"], false));
        row
    };
    let widget = Button::new();
    widget.set_child(Some(&content));
    let a11y = format!("工作区，当前{name}");
    let description = if markers.is_empty() {
        "打开工作区概览".to_string()
    } else {
        format!("工作区标记：{markers}；打开工作区概览")
    };
    wire_button(
        state,
        &widget,
        &a11y,
        &description,
        "panel-workspace",
        &["panel-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller
                .open_workspace_overview(FocusSource::PanelWorkspace);
        },
    );
    if width >= 100.0 {
        widget.set_size_request(width as i32, 40);
    }
    widget
}

fn build_quick_button(app: &AppState, state: &Rc<RefCell<AppState>>) -> Button {
    let quick = app.controller.quick_snapshot();
    let description = match quick {
        Some(quick) => format!(
            "网络：{}，会话音量：{}，电量：{}",
            quick.network_label,
            quick
                .session_volume_percent
                .map(|value| format!("{value}%"))
                .unwrap_or_else(|| "未知".into()),
            quick
                .battery_percent
                .map(|value| format!("{value}%"))
                .unwrap_or_else(|| "未知".into()),
        ),
        None => "打开快捷设置".into(),
    };
    let widget = panel_button(
        state,
        "⚙",
        None,
        "快捷设置（网络、音量、电源）",
        &description,
        "panel-quick",
        &["panel-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller
                .open_quick_settings(FocusSource::PanelQuickSettings);
        },
    );
    widget.set_size_request(40, 40);
    widget
}

fn build_clock_button(app: &AppState, state: &Rc<RefCell<AppState>>, show_date: bool) -> Button {
    let clock = formatted_clock(app.controller.now(), app.controller.formatting());
    let time = clock
        .as_ref()
        .map(|clock| clock.time.clone())
        .unwrap_or_else(|| "--:--".into());
    let date = clock
        .as_ref()
        .map(|clock| clock.date.clone())
        .unwrap_or_default();
    let content = vertical(0);
    content.set_halign(Align::Center);
    content.append(&label(&time, &[], false));
    if show_date && !date.is_empty() {
        content.append(&label(&date, &["panel-secondary"], false));
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    let a11y = if show_date && !date.is_empty() {
        format!("时钟，{time}，{date}")
    } else {
        format!("时钟，{time}")
    };
    wire_button(
        state,
        &widget,
        &a11y,
        "打开日历",
        "panel-clock",
        &["panel-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.open_calendar(FocusSource::PanelClock);
        },
    );
    widget
}

fn build_bell_button(app: &AppState, state: &Rc<RefCell<AppState>>) -> Button {
    let unread = app.controller.unread_count();
    let content = Overlay::new();
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    let glyph = label("◉", &["panel-icon"], false);
    glyph.set_halign(Align::Center);
    glyph.set_valign(Align::Center);
    content.set_child(Some(&glyph));
    if unread > 0 {
        let badge = label(&unread.to_string(), &["badge"], false);
        badge.set_halign(Align::End);
        badge.set_valign(Align::Start);
        badge.set_margin_top(2);
        badge.set_margin_end(2);
        content.add_overlay(&badge);
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    let description = if unread > 0 {
        format!("{unread} 条未读通知")
    } else {
        "无未读通知".into()
    };
    wire_button(
        state,
        &widget,
        "通知中心",
        &description,
        "panel-bell",
        &["panel-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.open_notifications(FocusSource::PanelBell);
        },
    );
    widget
}

fn build_task_button(app: &AppState, state: &Rc<RefCell<AppState>>, group: &TaskGroup) -> Button {
    let windows: Vec<_> = app
        .controller
        .window_entries()
        .into_iter()
        .filter(|entry| entry.app_id == group.app_id)
        .collect();
    let launch_label = group.launch.as_ref().map(|feedback| {
        match &feedback.state {
            panel::LaunchState::Submitted => "启动中",
            panel::LaunchState::ProcessStarted => "已启动",
            panel::LaunchState::FirstWindowConfirmed => "首窗",
            panel::LaunchState::FirstWindowFocused => "获焦",
            panel::LaunchState::Failed(_) => "失败",
            panel::LaunchState::UnconfirmedTimeout => "未确认",
        }
        .to_string()
    });
    let content = vertical(1);
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    let top = horizontal(2);
    top.set_halign(Align::Center);
    let glyph: String = group.app_name.chars().take(1).collect();
    top.append(&label(&glyph, &["panel-icon"], false));
    if windows.len() > 1 {
        top.append(&label(&windows.len().to_string(), &["badge"], false));
    }
    content.append(&top);
    if let Some(label_text) = &launch_label {
        content.append(&label(label_text, &["panel-secondary"], false));
    }
    if group.active {
        let underline = GtkBox::new(Orientation::Horizontal, 0);
        underline.add_css_class("underline-active");
        underline.set_halign(Align::Center);
        underline.set_size_request(16, 3);
        content.append(&underline);
    } else if group.is_running() {
        let underline = GtkBox::new(Orientation::Horizontal, 0);
        underline.add_css_class("underline-running");
        underline.set_halign(Align::Center);
        underline.set_size_request(8, 2);
        content.append(&underline);
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    let mut description = if windows.is_empty() {
        if group.pinned {
            "固定应用，未运行".to_string()
        } else {
            "未运行".to_string()
        }
    } else {
        let parts: Vec<String> = windows
            .iter()
            .map(|entry| {
                format!(
                    "{}（{}，{}）",
                    entry.title, entry.workspace_name, entry.output_name
                )
            })
            .collect();
        format!("{} 个窗口：{}", windows.len(), parts.join("；"))
    };
    if let Some(feedback) = &group.launch {
        description.push_str("；启动状态：");
        description.push_str(feedback.state.label());
        if let panel::LaunchState::Failed(reason) = &feedback.state {
            if !reason.trim().is_empty() {
                description.push('（');
                description.push_str(reason);
                description.push('）');
            }
        }
    }
    let a11y = format!(
        "{}{}{}",
        group.app_name,
        if group.active {
            "，当前活动"
        } else if group.is_running() {
            "，已运行"
        } else {
            "，固定未运行"
        },
        launch_label
            .as_ref()
            .map(|label| format!("，{label}"))
            .unwrap_or_default()
    );
    wire_button(
        state,
        &widget,
        &a11y,
        &description,
        &format!("task:{}", group.app_id),
        &[
            "panel-button",
            if group.active {
                "panel-button-active"
            } else {
                "panel-button"
            },
        ],
        true,
        None,
        {
            let app_id = group.app_id.clone();
            let window_ids: Vec<_> = windows
                .iter()
                .map(|entry| entry.window_id.clone())
                .collect();
            let pinned = group.pinned;
            move |app| {
                app.local_error = None;
                if window_ids.is_empty() {
                    if pinned {
                        if let Err(reason) = app.controller.launch_app(&app_id) {
                            app.local_error = Some(reason);
                        }
                    }
                } else if window_ids.len() == 1 {
                    if let Some(entry) = app
                        .controller
                        .window_entries()
                        .into_iter()
                        .find(|entry| entry.window_id == window_ids[0])
                    {
                        app.controller.preselect_window(&entry);
                        if let Err(reason) = app.controller.confirm_window(&entry) {
                            app.local_error = Some(reason);
                        }
                    }
                } else {
                    app.controller.open_task_group(
                        app_id.clone(),
                        FocusSource::PanelTaskGroup(app_id.clone()),
                    );
                }
            }
        },
    );
    if group.active {
        widget.update_state(&[State::Selected(Some(true))]);
    }
    if group
        .launch
        .as_ref()
        .is_some_and(|feedback| feedback.state.busy())
    {
        widget.update_state(&[State::Busy(true)]);
    }
    let right_app_id = group.app_id.clone();
    on_right_click(&widget, state, move |app| {
        app.local_error = None;
        app.controller.open_task_group(
            right_app_id.clone(),
            FocusSource::PanelTaskGroup(right_app_id.clone()),
        );
    });
    widget
}

fn build_desktop(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let desktop = GtkBox::new(Orientation::Vertical, 8);
    desktop.set_hexpand(true);
    desktop.set_vexpand(true);
    let wallpaper_readable = app
        .controller
        .desktop_snapshot()
        .map(|desktop| desktop.wallpaper.readable)
        .unwrap_or(true);
    desktop.add_css_class(if wallpaper_readable {
        "desktop-bg"
    } else {
        "desktop-solid"
    });
    margins(&desktop, 12, 12, 12, 12);
    on_right_click(&desktop, state, |app| {
        app.local_error = None;
        app.controller.open_desktop_menu(FocusSource::Desktop);
    });

    let columns = GtkBox::new(Orientation::Horizontal, 12);
    columns.set_hexpand(true);
    columns.set_vexpand(true);
    let left = GtkBox::new(Orientation::Vertical, 8);
    left.set_valign(Align::Start);
    let right = GtkBox::new(Orientation::Vertical, 8);
    right.set_valign(Align::Start);
    right.set_width_request(280);

    let icons = GtkBox::new(Orientation::Vertical, 6);
    icons.append(&desktop_icon_button(
        state,
        "家",
        "主目录",
        "desktop-home",
        "打开主目录",
        true,
        None,
        |app| {
            app.local_error = None;
            if !app.controller.open_home() {
                app.local_error = Some("当前不能打开主目录".into());
            }
        },
    ));
    icons.append(&desktop_icon_button(
        state,
        "废",
        "回收站",
        "desktop-trash",
        "打开回收站",
        true,
        None,
        |app| {
            app.local_error = None;
            if !app.controller.open_trash() {
                app.local_error = Some("当前不能打开回收站".into());
            }
        },
    ));
    for (volume, availability) in app.controller.desktop_volumes() {
        let reason = availability.as_ref().err().cloned();
        let id = volume.id.clone();
        let name = volume.name.clone();
        icons.append(&desktop_icon_button(
            state,
            "盘",
            &name,
            &format!("desktop-volume:{id}"),
            &format!("打开卷 {name}"),
            reason.is_none(),
            reason.as_deref(),
            move |app| {
                app.local_error = None;
                if let Err(error) = app.controller.open_volume(&id) {
                    app.local_error = Some(error);
                }
            },
        ));
    }
    for item in app.controller.sorted_desktop_items() {
        let glyph = match item.kind {
            luwe_shell_core::model::DesktopItemKind::Folder => "夹",
            luwe_shell_core::model::DesktopItemKind::File => "件",
            luwe_shell_core::model::DesktopItemKind::Other => "项",
        };
        let id = item.id.clone();
        let name = item.name.clone();
        icons.append(&desktop_icon_button(
            state,
            glyph,
            &name,
            &format!("desktop-item:{id}"),
            &format!("打开桌面项目 {name}"),
            true,
            None,
            move |app| {
                app.local_error = None;
                if let Err(error) = app.controller.open_desktop_item(&id) {
                    app.local_error = Some(error);
                }
            },
        ));
    }
    left.append(&icons);

    if let Some(desktop_view) = app.controller.desktop_snapshot() {
        if !desktop_view.wallpaper.readable {
            if let Some(reason) = &desktop_view.wallpaper.reason {
                left.append(&message(
                    &format!("壁纸不可读：{reason}；已改用主题纯色背景。"),
                    "warning",
                ));
            }
        }
        if !desktop_view.directory.writable {
            if let Some(reason) = &desktop_view.directory.read_only_reason {
                left.append(&message(&format!("桌面目录只读：{reason}"), "info"));
            }
        }
        if desktop_view.directory.items.is_empty()
            && app
                .controller
                .layout()
                .is_some_and(|layout| layout.windows.is_empty())
            && app
                .controller
                .launcher_view()
                .is_some_and(|view| view.apps.is_empty())
        {
            left.append(&message(
                "当前登录没有可显示的窗口、应用或桌面项目。",
                "info",
            ));
        }
    }
    if let Some(notice) = app.controller.desktop_notice() {
        left.append(&message(notice, "success"));
    }
    if let Some(error) = app.controller.desktop_error() {
        left.append(&message(error, "error"));
    }
    if app.controller.panel_hidden() {
        let reveal = button(
            state,
            "显示面板",
            "显示面板",
            "唤回已自动隐藏的面板",
            "reveal-panel",
            &["action-button"],
            true,
            None,
            |app| {
                app.controller.reveal_panel();
            },
        );
        left.append(&reveal);
    }
    let left_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .propagate_natural_height(false)
        .propagate_natural_width(true)
        .build();
    left_scroll.set_child(Some(&left));
    left_scroll.set_vexpand(true);
    left_scroll.set_halign(Align::Start);
    columns.append(&left_scroll);
    columns.append(&spacer());

    let menu = button(
        state,
        "桌面菜单",
        "桌面菜单",
        "打开桌面空白区菜单",
        "desktop-menu",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.open_desktop_menu(FocusSource::Desktop);
        },
    );
    menu.set_halign(Align::End);
    right.append(&menu);
    let issues = partial_issues(app);
    if !issues.is_empty() {
        let card = elevated(4);
        card.set_width_request(280);
        card.append(&section_title("部分能力不可用"));
        card.append(&secondary("以下入口仍可操作，原因就地显示。"));
        for issue in issues.iter().take(10) {
            card.append(&secondary(&format!("• {issue}")));
        }
        if issues.len() > 10 {
            card.append(&secondary(&format!("…另有 {} 项", issues.len() - 10)));
        }
        right.append(&card);
    }
    columns.append(&right);
    desktop.append(&columns);
    desktop
}

#[allow(clippy::too_many_arguments)]
fn desktop_icon_button<F>(
    state: &Rc<RefCell<AppState>>,
    glyph: &str,
    name: &str,
    focus_name: &str,
    description: &str,
    enabled: bool,
    disabled_reason: Option<&str>,
    on_click: F,
) -> Button
where
    F: Fn(&mut AppState) + 'static,
{
    let content = vertical(2);
    content.set_halign(Align::Center);
    let glyph_label = label(glyph, &["panel-icon"], false);
    glyph_label.set_halign(Align::Center);
    content.append(&glyph_label);
    let name_label = label(name, &[], true);
    name_label.set_halign(Align::Center);
    name_label.set_max_width_chars(12);
    content.append(&name_label);
    let widget = Button::new();
    widget.set_child(Some(&content));
    widget.set_width_request(132);
    wire_button(
        state,
        &widget,
        name,
        description,
        focus_name,
        &["desktop-icon"],
        enabled,
        disabled_reason,
        on_click,
    );
    widget
}

fn build_overlay_card(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    overlay: &ShellOverlay,
    sdk: &mut Vec<SdkBinding>,
    grid_columns: &mut usize,
) -> GtkBox {
    let (title_text, body_widget) = overlays::build(app, state, overlay, sdk, grid_columns);
    let card = card(10);
    card.set_accessible_role(AccessibleRole::Dialog);
    card.update_property(&[Property::Label(&title_text), Property::Modal(true)]);
    card.set_width_request((app.config.width - 32).clamp(280, 620));

    let header = horizontal(8);
    let back = button(
        state,
        "← 返回",
        "返回",
        "返回上一级或关闭当前弹层",
        "overlay-back",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.back();
        },
    );
    header.append(&back);
    header.append(&title(&title_text));
    card.append(&header);
    card.append(&separator());

    let max_height = (app.config.height - 150).max(160);
    let scrolled = scroll(&body_widget, max_height);
    scrolled.set_vexpand(false);
    card.append(&scrolled);

    let (align, valign) = match overlay {
        ShellOverlay::DesktopMenu
        | ShellOverlay::DesktopNamePrompt { .. }
        | ShellOverlay::EmptyTrashConfirm => (Align::Start, Align::Start),
        ShellOverlay::QuickSettings
        | ShellOverlay::Notifications
        | ShellOverlay::AudioDevices
        | ShellOverlay::SharingDetails
        | ShellOverlay::NotificationPrivacy => (Align::End, Align::Center),
        _ => (Align::Center, Align::Center),
    };
    card.set_halign(align);
    card.set_valign(valign);
    card.set_margin_top(12);
    card.set_margin_bottom(12);
    card.set_margin_start(12);
    card.set_margin_end(12);
    card
}

fn partial_issues(app: &AppState) -> Vec<String> {
    let Some(snapshot) = app.controller.snapshot() else {
        return Vec::new();
    };
    let mut issues = Vec::new();
    if !snapshot.desktop.wallpaper.readable {
        issues.push(format!(
            "壁纸不可读：{}",
            snapshot
                .desktop
                .wallpaper
                .reason
                .clone()
                .unwrap_or_else(|| "已用主题纯色".into())
        ));
    }
    if !snapshot.desktop.directory.writable {
        issues.push(format!(
            "桌面目录只读：{}",
            snapshot
                .desktop
                .directory
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "无法新建或粘贴".into())
        ));
    }
    for (volume, availability) in app.controller.desktop_volumes() {
        if let Err(reason) = availability {
            issues.push(format!("卷「{}」不可打开：{reason}", volume.name));
        }
    }
    if !snapshot.desktop.trash.manageable {
        issues.push(format!(
            "回收站不可管理：{}",
            snapshot
                .desktop
                .trash
                .unavailable_reason
                .clone()
                .unwrap_or_else(|| "未获确认".into())
        ));
    }
    if snapshot.quick.network_offline {
        issues.push(format!("网络：{}", snapshot.quick.network_label));
    }
    if let Some(brightness) = &snapshot.quick.brightness {
        if let Some(reason) = quick::brightness_write_reason(brightness) {
            if brightness.read_authorized {
                issues.push(format!("亮度：{reason}"));
            }
        }
    }
    if let luwe_shell_core::model::MediaView::Visible { players, .. } = &snapshot.quick.media {
        if let Some(player) = players.iter().find(|player| !player.controllable) {
            issues.push(format!(
                "媒体「{}」：{}",
                player.name,
                player
                    .read_only_reason
                    .clone()
                    .unwrap_or_else(|| "只读".into())
            ));
        }
    }
    if let luwe_shell_core::model::CaptureCapability::Disabled(reason) =
        &snapshot.quick.capture.screenshot_capability
    {
        issues.push(format!("截图不可用：{reason}"));
    }
    if let luwe_shell_core::model::CaptureCapability::Disabled(reason) =
        &snapshot.quick.capture.recording_capability
    {
        issues.push(format!("录屏不可用：{reason}"));
    }
    for sharing in &snapshot.quick.sharing {
        if sharing.mode == SharingMode::PendingStop {
            issues.push(format!("共享待核对：{}", sharing.source_name));
        }
    }
    for placement in &snapshot.panel_placements {
        if !placement.confirmed {
            let output_name = snapshot
                .layout
                .output(placement.output_id.as_str())
                .map(|output| output.name.clone())
                .unwrap_or_else(|| placement.output_id.to_string());
            issues.push(format!(
                "面板「{output_name}」未呈现：{}",
                placement
                    .rejection_reason
                    .clone()
                    .unwrap_or_else(|| "未获确认".into())
            ));
        }
    }
    if let luwe_shell_core::model::SettingsEntryState::Unavailable(reason) =
        &snapshot.notifications.privacy_entry
    {
        issues.push(format!("通知与隐私入口：{reason}"));
    }
    if let Some(reason) = snapshot.launcher.hotkey.problem() {
        issues.push(format!("启动器快捷键：{reason}"));
    }
    for app in &snapshot.launcher.apps {
        if app.visible && !app.launchable {
            issues.push(format!(
                "应用「{}」不可启动：{}",
                app.name,
                app.invalid_reason
                    .clone()
                    .unwrap_or_else(|| "已移除".into())
            ));
        }
    }
    if let Some(subpanels) = &snapshot.launcher.settings_subpanels {
        for subpanel in subpanels {
            if !subpanel.available {
                issues.push(format!(
                    "设置项「{}」不可用：{}",
                    subpanel.title,
                    subpanel
                        .invalid_reason
                        .clone()
                        .unwrap_or_else(|| "不可达".into())
                ));
            }
        }
    }
    issues.dedup();
    issues
}

fn current_calendar_month(controller: &ShellController) -> (i32, u32) {
    match formatted_clock(controller.now(), controller.formatting()) {
        Some(clock) => (clock.calendar.year, clock.calendar.month),
        None => (2026, 12),
    }
}

pub fn formatted_clock(
    now: chrono::DateTime<chrono::Utc>,
    formatting: Option<&luwe_shell_core::model::FormattingContext>,
) -> Option<FormattedClock> {
    let formatting = formatting?;
    Some(format::format_clock(now, formatting))
}

fn install_key_controller(window: &ApplicationWindow, state: &Rc<RefCell<AppState>>) {
    let controller = EventControllerKey::new();
    controller.set_propagation_phase(PropagationPhase::Capture);
    let key_state = Rc::clone(state);
    controller.connect_key_pressed(move |_, key, _code, modifiers| match key {
        gdk::Key::Escape => {
            let handled = {
                let mut app = key_state.borrow_mut();
                if app.controller.overlay().is_some() {
                    app.controller.back();
                    app.local_error = None;
                    true
                } else if app.controller.panel_hidden() {
                    app.controller.reveal_panel();
                    true
                } else {
                    false
                }
            };
            if handled {
                queue_refresh(&key_state);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
        gdk::Key::Up | gdk::Key::Down | gdk::Key::Left | gdk::Key::Right => {
            let (is_entry, inside_list) = {
                let app = key_state.borrow();
                let root = app.root.clone();
                (
                    focused_ancestor(root.upcast_ref(), |widget| widget.is::<gtk4::Entry>()),
                    focuses_listbox_row(root.upcast_ref()),
                )
            };
            if is_entry && matches!(key, gdk::Key::Left | gdk::Key::Right) {
                return glib::Propagation::Proceed;
            }
            if inside_list && matches!(key, gdk::Key::Up | gdk::Key::Down) {
                return glib::Propagation::Proceed;
            }
            if move_focus(&key_state, key) {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
        _ => {
            let _ = modifiers;
            glib::Propagation::Proceed
        }
    });
    window.add_controller(controller);
}

fn collect_focusables(widget: &Widget, out: &mut Vec<(String, Widget)>) {
    let name = widget.widget_name().to_string();
    if name.starts_with("focus:") && widget.is_sensitive() && widget.is_focusable() {
        out.push((name, widget.clone()));
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        collect_focusables(&candidate, out);
        child = candidate.next_sibling();
    }
}

fn find_focusable(root: &Widget, name: &str) -> Option<Widget> {
    let mut widgets = Vec::new();
    collect_focusables(root, &mut widgets);
    widgets
        .into_iter()
        .find(|(candidate, _)| candidate == name)
        .map(|(_, widget)| widget)
}

fn focused_widget(root: &Widget) -> Option<Widget> {
    if root.has_focus() {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = focused_widget(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

fn focused_key(root: &Widget) -> Option<String> {
    let mut current = focused_widget(root);
    while let Some(widget) = current {
        let name = widget.widget_name().to_string();
        if name.starts_with("focus:") {
            return Some(name);
        }
        current = widget.parent();
    }
    None
}

fn focused_ancestor(root: &Widget, predicate: impl Fn(&Widget) -> bool) -> bool {
    let mut current = focused_widget(root);
    while let Some(widget) = current {
        if predicate(&widget) {
            return true;
        }
        current = widget.parent();
    }
    false
}

fn focuses_listbox_row(root: &Widget) -> bool {
    focused_ancestor(root, |widget| widget.is::<gtk4::ListBox>())
}

fn move_focus(state: &Rc<RefCell<AppState>>, key: gdk::Key) -> bool {
    let (root, columns) = {
        let app = state.borrow();
        (app.root.clone(), app.grid_columns)
    };
    let mut widgets = Vec::new();
    collect_focusables(root.upcast_ref(), &mut widgets);
    if widgets.is_empty() {
        return false;
    }
    let current = widgets
        .iter()
        .position(|(_, widget)| focused_widget(widget.upcast_ref()).is_some());
    let index = current.unwrap_or(0);
    let step = match key {
        gdk::Key::Up if columns > 1 => -(columns as isize) * 2,
        gdk::Key::Down if columns > 1 => (columns as isize) * 2,
        gdk::Key::Up | gdk::Key::Left => -1,
        gdk::Key::Down | gdk::Key::Right => 1,
        _ => return false,
    };
    let next = if current.is_none() {
        0
    } else {
        (index as isize + step).clamp(0, widgets.len() as isize - 1) as usize
    };
    widgets[next].1.grab_focus();
    true
}

fn focus_candidates(
    app: &AppState,
    request: &FocusRequest,
    previous: Option<String>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(key) = request_key(app, request) {
        candidates.push(key);
    }
    if let Some(previous) = previous {
        if previous.starts_with("focus:") && !candidates.contains(&previous) {
            candidates.push(previous);
        }
    }
    let overlay = app.controller.overlay();
    let default = match overlay {
        Some(ShellOverlay::EmptyTrashConfirm) => "focus:cancel".to_string(),
        Some(ShellOverlay::DesktopNamePrompt { .. }) => "focus:name-entry".to_string(),
        Some(_) => "focus:overlay-back".to_string(),
        None => {
            if app.controller.panel_hidden() {
                "focus:reveal-panel".to_string()
            } else if app.controller.panel_placements().is_empty() {
                "focus:desktop-menu".to_string()
            } else {
                "focus:panel-launch".to_string()
            }
        }
    };
    if !candidates.contains(&default) {
        candidates.push(default);
    }
    candidates
}

fn request_key(app: &AppState, request: &FocusRequest) -> Option<String> {
    match request {
        FocusRequest::None => None,
        FocusRequest::LauncherSearch => Some("focus:launcher-search".into()),
        FocusRequest::LauncherWindowPicker => Some("focus:launcher-window-picker".into()),
        FocusRequest::OverlayBack => match app.controller.overlay() {
            Some(ShellOverlay::EmptyTrashConfirm) => Some("focus:cancel".into()),
            Some(ShellOverlay::DesktopNamePrompt { .. }) => Some("focus:name-entry".into()),
            _ => Some("focus:overlay-back".into()),
        },
        FocusRequest::Desktop => Some("focus:desktop-menu".into()),
        FocusRequest::Panel(source) => Some(match source {
            FocusSource::PanelLaunch => "focus:panel-launch".into(),
            FocusSource::PanelWorkspace => "focus:panel-workspace".into(),
            FocusSource::PanelTaskGroup(app_id) => format!("focus:task:{app_id}"),
            FocusSource::PanelSharing => "focus:panel-share".into(),
            FocusSource::PanelQuickSettings => "focus:panel-quick".into(),
            FocusSource::PanelClock => "focus:panel-clock".into(),
            FocusSource::PanelBell => "focus:panel-bell".into(),
            FocusSource::Desktop => "focus:desktop-menu".into(),
            FocusSource::LauncherWindowPicker => "focus:launcher-window-picker".into(),
        }),
    }
}

fn schedule_script(state: &Rc<RefCell<AppState>>, steps: Vec<String>, index: usize) {
    if index >= steps.len() {
        let state = Rc::clone(state);
        glib::timeout_add_local_once(Duration::from_millis(300), move || {
            capture_and_finish(&state);
        });
        return;
    }
    let state = Rc::clone(state);
    let delay = if index == 0 { 400 } else { 160 };
    glib::timeout_add_local_once(Duration::from_millis(delay), move || {
        run_script_step(&state, &steps[index]);
        schedule_script(&state, steps, index + 1);
    });
}

fn run_script_step(state: &Rc<RefCell<AppState>>, step: &str) {
    if let Some(value) = step.strip_prefix("search:") {
        {
            let mut app = state.borrow_mut();
            app.controller.set_launcher_query(value);
        }
        queue_refresh(state);
        return;
    }
    if let Some(value) = step.strip_prefix("calc:") {
        {
            let mut app = state.borrow_mut();
            app.controller.set_calculator_input(value);
        }
        queue_refresh(state);
        return;
    }
    if let Some(name) = step.strip_prefix("focus:") {
        let root = state.borrow().root.clone();
        if let Some(widget) = find_focusable(root.upcast_ref(), &format!("focus:{name}")) {
            widget.grab_focus();
        }
        return;
    }
    if let Some(name) = step.strip_prefix("click:") {
        let root = state.borrow().root.clone();
        if let Some(widget) = find_focusable(root.upcast_ref(), &format!("focus:{name}")) {
            if let Some(button) = widget.downcast_ref::<gtk4::Button>() {
                button.emit_clicked();
            }
        }
        return;
    }
    {
        let mut app = state.borrow_mut();
        app.local_error = None;
        match step {
            "esc" => {
                app.controller.back();
            }
            "open-launcher" => {
                app.controller.open_launcher(FocusSource::PanelLaunch);
            }
            "open-notifications" => {
                app.controller.open_notifications(FocusSource::PanelBell);
            }
            "open-quick" => {
                app.controller
                    .open_quick_settings(FocusSource::PanelQuickSettings);
            }
            "open-workspaces" => {
                app.controller
                    .open_workspace_overview(FocusSource::PanelWorkspace);
            }
            "open-calendar" => {
                app.controller.open_calendar(FocusSource::PanelClock);
            }
            "open-panel-settings" => {
                app.controller
                    .open_panel_settings(FocusSource::PanelQuickSettings);
            }
            "open-desktop-menu" => {
                app.controller.open_desktop_menu(FocusSource::Desktop);
            }
            "open-session-menu" => {
                app.controller.open_session_menu(FocusSource::PanelLaunch);
            }
            "open-task-overflow" => {
                app.controller
                    .open_task_overflow(FocusSource::PanelTaskGroup(AppId::from("")));
            }
            "dnd-on" => {
                app.controller.set_dnd_manual(true);
            }
            "dnd-off" => {
                app.controller.set_dnd_manual(false);
            }
            _ => {}
        }
    }
    queue_refresh(state);
}

fn capture_and_finish(state: &Rc<RefCell<AppState>>) {
    capture(state);
    let window = state.borrow().window.clone();
    if let Some(application) = window.application() {
        application.quit();
    } else {
        window.close();
    }
}

fn capture(state: &Rc<RefCell<AppState>>) {
    let (root, window, dir, scenario, config_width, config_height) = {
        let mut app = state.borrow_mut();
        if app.captured {
            return;
        }
        app.captured = true;
        (
            app.root.clone(),
            app.window.clone(),
            app.config.screenshot_dir.clone(),
            app.config.scenario.name(),
            app.config.width,
            app.config.height,
        )
    };
    let Some(dir) = dir else {
        return;
    };
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("luwe-shell: cannot create screenshot dir: {error}");
        return;
    }
    let width = if root.width() > 0 {
        root.width()
    } else {
        config_width
    };
    let height = if root.height() > 0 {
        root.height()
    } else {
        config_height
    };
    let paintable = gtk4::WidgetPaintable::new(Some(&root));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, width as f64, height as f64);
    let Some(node) = snapshot.to_node() else {
        eprintln!("luwe-shell: screenshot snapshot has no render node");
        return;
    };
    let Some(renderer) = window.renderer() else {
        eprintln!("luwe-shell: window has no renderer");
        return;
    };
    let rect = gtk4::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&rect));
    let path = dir.join(format!("{scenario}.png"));
    match texture.save_to_png(&path) {
        Ok(_) => println!("screenshot: {} ({width}x{height})", path.display()),
        Err(error) => eprintln!("luwe-shell: cannot save screenshot: {error}"),
    }
}

fn self_check() -> Result<(), String> {
    use luwe_shell_core::model::ReadStatus;
    use luwe_shell_core::shell::LauncherPane;
    for scenario in Scenario::ALL {
        let mut controller = ShellController::new();
        let (_, recovery) = demo::configure(&mut controller, scenario);
        match scenario {
            Scenario::Loading => {
                if controller.status() != &ReadStatus::Loading {
                    return Err(format!("{}: expected Loading", scenario.name()));
                }
            }
            Scenario::Error => {
                if !matches!(controller.status(), ReadStatus::Error(_)) {
                    return Err(format!("{}: expected Error", scenario.name()));
                }
            }
            Scenario::Recovery => {
                if !recovery || controller.status() != &ReadStatus::Loading {
                    return Err("recovery: expected Loading with recovery notice".into());
                }
                demo::recover(&mut controller);
                if !controller.is_ready() {
                    return Err("recovery: expected ready after recover".into());
                }
            }
            _ => {
                if !controller.is_ready() {
                    return Err(format!("{}: expected Ready", scenario.name()));
                }
            }
        }
        match scenario {
            Scenario::LauncherCalculator => {
                if controller.calculator_outcome().value() != Some("14") {
                    return Err("launcher-calculator: expected 14".into());
                }
            }
            Scenario::LauncherCalculatorError => {
                if controller.calculator_outcome().value().is_some() {
                    return Err("launcher-calculator-error: expected error".into());
                }
            }
            Scenario::LauncherAllApps => {
                if controller.launcher_pane() != Some(LauncherPane::AllApps) {
                    return Err("launcher-all-apps: expected AllApps pane".into());
                }
            }
            Scenario::TaskbarOverflow => {
                let layout = controller
                    .taskbar_layout(488.0)
                    .ok_or("taskbar-overflow: no layout")?;
                if !layout.show_more || layout.overflow.is_empty() {
                    return Err("taskbar-overflow: expected overflow".into());
                }
            }
            Scenario::Notifications => {
                if controller.history().len() != 2 {
                    return Err("notifications: expected 2 history records".into());
                }
            }
            Scenario::NotificationsDnd => {
                if !controller.dnd_status().effective {
                    return Err("notifications-dnd: expected DND active".into());
                }
            }
            Scenario::PanelSettingsPartial => {
                let results = controller.panel_apply_results();
                if results.len() < 2
                    || !results.iter().any(|result| result.applied)
                    || !results.iter().any(|result| !result.applied)
                {
                    return Err("panel-settings-partial: expected partial apply results".into());
                }
            }
            Scenario::EmptyTrash => {
                if controller.pending_trash().is_none() {
                    return Err("empty-trash: expected pending confirmation".into());
                }
            }
            Scenario::WorkspacesLost => {
                if controller
                    .workspace_entries()
                    .iter()
                    .any(|entry| entry.name == "阅读")
                {
                    return Err("workspaces-lost: stale workspace still listed".into());
                }
            }
            Scenario::TaskOverflow
                if !matches!(controller.overlay(), Some(ShellOverlay::TaskOverflow)) =>
            {
                return Err("task-overflow: expected TaskOverflow overlay".into());
            }
            _ => {}
        }
    }
    println!("self-check: {} scenarios ok", Scenario::ALL.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display_ready() -> bool {
        if gtk4::init().is_ok() {
            return true;
        }
        if std::env::var_os("LUWE_SHELL_REQUIRE_DISPLAY").is_some() {
            panic!("GTK 4 display is required for the luwe-shell UI test");
        }
        eprintln!(
            "skipping luwe-shell GTK UI test: no display (set LUWE_SHELL_REQUIRE_DISPLAY=1 to require one)"
        );
        false
    }

    fn pump_events(iterations: usize) {
        let context = glib::MainContext::default();
        for _ in 0..iterations {
            while context.pending() {
                let _ = context.iteration(false);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        while context.pending() {
            let _ = context.iteration(false);
        }
    }

    fn build_state_for_test(
        application: &Application,
        scenario: Scenario,
    ) -> Rc<RefCell<AppState>> {
        let (width, height) = scenario.default_size();
        let config = UiConfig {
            scenario,
            width,
            height,
            theme_override: None,
            reduced_motion: scenario == Scenario::ReducedMotion,
            screenshot_dir: None,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        };

        let mut controller = ShellController::new();
        let (snapshot_theme, _) = demo::configure(&mut controller, scenario);
        if scenario == Scenario::Recovery {
            demo::recover(&mut controller);
            controller.push_toast("已恢复当前状态", true);
        }

        let window = ApplicationWindow::builder()
            .application(application)
            .title("LUWE Shell test")
            .default_width(width)
            .default_height(height)
            .build();
        let root = GtkBox::new(Orientation::Vertical, 0);
        root.add_css_class("shell-root");
        root.set_hexpand(true);
        root.set_vexpand(true);
        if config.reduced_motion {
            root.add_css_class("reduced-motion");
        }
        window.set_child(Some(&root));

        let (calendar_year, calendar_month) = current_calendar_month(&controller);
        let base_now = controller.now();
        let state = Rc::new(RefCell::new(AppState {
            config,
            scenario,
            controller,
            theme: snapshot_theme,
            sdk: Vec::new(),
            root,
            window: window.clone(),
            pending_focus: Vec::new(),
            local_error: None,
            name_input: String::new(),
            calendar_year,
            calendar_month,
            grid_columns: 1,
            refresh_queued: false,
            recovery_notice: false,
            captured: false,
            started_at: Instant::now(),
            base_now,
        }));
        install_map_focus(&window, &state);
        window.present();
        refresh(&state);
        pump_events(6);
        state
    }

    fn collect_roles(widget: &Widget, out: &mut Vec<AccessibleRole>) {
        out.push(widget.accessible_role());
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            collect_roles(&candidate, out);
            child = candidate.next_sibling();
        }
    }

    fn collect_label_texts(widget: &Widget, out: &mut Vec<String>) {
        if let Some(label) = widget.downcast_ref::<Label>() {
            out.push(label.text().to_string());
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            collect_label_texts(&candidate, out);
            child = candidate.next_sibling();
        }
    }

    fn expected_label(scenario: Scenario) -> &'static str {
        match scenario {
            Scenario::Ready
            | Scenario::Dark
            | Scenario::HighContrast
            | Scenario::ReducedTransparency
            | Scenario::ReducedMotion => "主目录",
            Scenario::Loading => "正在读取当前状态",
            Scenario::Error => "无法读取当前状态",
            Scenario::Empty => "当前登录没有可显示的窗口、应用或桌面项目。",
            Scenario::Partial => "部分能力不可用",
            Scenario::Recovery => "已恢复当前状态",
            Scenario::Compact | Scenario::TaskbarOverflow | Scenario::TaskbarShared => "桌面菜单",
            Scenario::LauncherHome => "启动器",
            Scenario::LauncherSearch | Scenario::LauncherNoMatch => "搜索结果（",
            Scenario::LauncherAllApps => "全部应用",
            Scenario::LauncherCalculator => "计算",
            Scenario::LauncherCalculatorError => "除数不能为零",
            Scenario::LauncherSettings => "设置项",
            Scenario::LauncherSettingsUnavailable => "不可用",
            Scenario::WindowSwitcher => "本席窗口",
            Scenario::TaskGroup => "文件 · 窗口",
            Scenario::Workspaces | Scenario::WorkspacesLost => "工作区",
            Scenario::Notifications | Scenario::NotificationsDnd => "通知中心",
            Scenario::NotificationPrivacy => "通知与隐私",
            Scenario::BannerAndToast => "已复制路径",
            Scenario::QuickSettings => "快捷设置",
            Scenario::AudioDevices | Scenario::AudioOffline => "音频设备",
            Scenario::SharingDetails => "共享详情",
            Scenario::PanelSettings | Scenario::PanelSettingsPartial => "面板设置",
            Scenario::SessionMenu => "会话菜单",
            Scenario::Calendar => "日历",
            Scenario::DesktopMenu => "桌面菜单",
            Scenario::EmptyTrash => "清空回收站",
            Scenario::TaskOverflow => "更多应用",
        }
    }

    #[test]
    fn self_check_covers_all_scenarios() {
        self_check().expect("all demo scenarios pass self-check");
    }

    #[test]
    fn formatted_clock_needs_a_formatting_context() {
        let mut controller = ShellController::new();
        demo::configure(&mut controller, Scenario::Ready);
        assert!(formatted_clock(controller.now(), None).is_none());
        let clock = formatted_clock(controller.now(), controller.formatting())
            .expect("ready scenario has a formatting context");
        assert_eq!(clock.calendar.year, 2026);
        assert_eq!(clock.calendar.month, 12);
        assert_eq!(clock.time, "18:00");
    }

    #[test]
    fn gtk_surfaces_render_with_focus_keyboard_and_accessibility() {
        if !display_ready() {
            return;
        }
        let application = Application::builder()
            .application_id("top.tsic.LuweShell.Test")
            .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        application
            .register(None::<&gtk4::gio::Cancellable>)
            .expect("register GTK test application");

        for scenario in Scenario::ALL {
            let state = build_state_for_test(&application, scenario);
            let (root, window) = {
                let app = state.borrow();
                (app.root.clone(), app.window.clone())
            };
            let mut focusables = Vec::new();
            collect_focusables(root.upcast_ref(), &mut focusables);
            let names: Vec<String> = focusables.iter().map(|(name, _)| name.clone()).collect();
            let mut unique = std::collections::HashSet::new();
            for name in &names {
                if name == "focus:heading" {
                    continue;
                }
                assert!(
                    unique.insert(name.as_str()),
                    "{}: duplicate focus name: {name}",
                    scenario.name()
                );
            }

            for (name, widget) in &focusables {
                assert!(widget.is_sensitive(), "{name}: must be sensitive");
                assert!(widget.is_focusable(), "{name}: must be focusable");
                if widget.is::<Button>() {
                    assert_eq!(
                        widget.accessible_role(),
                        AccessibleRole::Button,
                        "{name}: button role"
                    );
                }
            }

            let focused = focused_key(root.upcast_ref());
            match scenario {
                Scenario::Loading | Scenario::Error => {
                    assert_eq!(focused, None, "{}: no active control", scenario.name());
                }
                Scenario::LauncherHome | Scenario::LauncherSearch | Scenario::LauncherNoMatch => {
                    assert_eq!(
                        focused.as_deref(),
                        Some("focus:launcher-search"),
                        "{}: focus starts in launcher search",
                        scenario.name()
                    );
                }
                Scenario::EmptyTrash => {
                    assert_eq!(
                        focused.as_deref(),
                        Some("focus:cancel"),
                        "empty-trash: focus starts on cancel"
                    );
                }
                _ if expected_overlay(scenario).is_some() => {
                    assert_eq!(
                        focused.as_deref(),
                        Some("focus:overlay-back"),
                        "{}: focus starts on overlay back",
                        scenario.name()
                    );
                }
                _ => {
                    assert_eq!(
                        focused.as_deref(),
                        Some("focus:panel-launch"),
                        "{}: focus starts on the launch entry",
                        scenario.name()
                    );
                }
            }

            if expected_overlay(scenario).is_some() {
                assert!(
                    !names.iter().any(|name| name == "focus:panel-launch"),
                    "{}: base panel must not stay in the focus chain behind an overlay",
                    scenario.name()
                );
            }

            let mut roles = Vec::new();
            collect_roles(root.upcast_ref(), &mut roles);
            match scenario {
                Scenario::Loading => assert!(roles.contains(&AccessibleRole::Status)),
                Scenario::Error => assert!(roles.contains(&AccessibleRole::Alert)),
                Scenario::BannerAndToast => {
                    assert!(roles.contains(&AccessibleRole::Group));
                    assert!(roles.contains(&AccessibleRole::Status));
                }
                _ if expected_overlay(scenario).is_some() => {
                    assert!(
                        roles.contains(&AccessibleRole::Dialog),
                        "{}: overlay must expose dialog semantics",
                        scenario.name()
                    );
                }
                _ => {}
            }

            let mut labels = Vec::new();
            collect_label_texts(root.upcast_ref(), &mut labels);
            assert!(
                labels
                    .iter()
                    .any(|text| text.contains(expected_label(scenario))),
                "{}: expected rendered text {:?}, got {labels:?}",
                scenario.name(),
                expected_label(scenario)
            );

            window.destroy();
            pump_events(1);
        }

        keyboard_focus_checks(&application);
    }

    fn keyboard_focus_checks(application: &Application) {
        let state = build_state_for_test(application, Scenario::Ready);
        let root = state.borrow().root.clone();
        assert_eq!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:panel-launch")
        );
        let mut focusables = Vec::new();
        collect_focusables(root.upcast_ref(), &mut focusables);
        assert!(focusables.len() >= 6);

        let initial = focused_key(root.upcast_ref()).expect("initial focus");
        assert!(move_focus(&state, gdk::Key::Right));
        let moved = focused_key(root.upcast_ref()).expect("focus after right");
        assert_ne!(initial, moved);
        for _ in 0..focusables.len() + 2 {
            let _ = move_focus(&state, gdk::Key::Right);
        }
        assert_eq!(
            focused_key(root.upcast_ref()).as_deref(),
            Some(focusables.last().expect("last focusable").0.as_str())
        );
        for _ in 0..focusables.len() + 2 {
            let _ = move_focus(&state, gdk::Key::Left);
        }
        assert_eq!(
            focused_key(root.upcast_ref()).as_deref(),
            Some(focusables.first().expect("first focusable").0.as_str())
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_for_test(application, Scenario::LauncherHome);
        assert_eq!(
            focused_key(state.borrow().root.upcast_ref()).as_deref(),
            Some("focus:launcher-search")
        );
        state.borrow_mut().controller.back();
        refresh(&state);
        pump_events(4);
        assert_eq!(
            focused_key(state.borrow().root.upcast_ref()).as_deref(),
            Some("focus:panel-launch")
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_for_test(application, Scenario::AudioDevices);
        let root = state.borrow().root.clone();
        let mut focusables = Vec::new();
        collect_focusables(root.upcast_ref(), &mut focusables);
        let option = focusables
            .iter()
            .find(|(name, _)| name.starts_with("focus:option:"))
            .expect("audio devices expose SDK selection rows");
        option.1.grab_focus();
        pump_events(2);
        assert!(
            focuses_listbox_row(root.upcast_ref()),
            "focused SDK rows must keep arrow keys for the list box"
        );
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn expected_overlay(scenario: Scenario) -> Option<&'static str> {
        match scenario {
            Scenario::DesktopMenu => Some("desktop-menu"),
            Scenario::LauncherHome
            | Scenario::LauncherSearch
            | Scenario::LauncherNoMatch
            | Scenario::LauncherAllApps
            | Scenario::LauncherCalculator
            | Scenario::LauncherCalculatorError
            | Scenario::LauncherSettings
            | Scenario::LauncherSettingsUnavailable => Some("launcher"),
            Scenario::Workspaces | Scenario::WorkspacesLost => Some("workspaces"),
            Scenario::WindowSwitcher => Some("window-switcher"),
            Scenario::TaskGroup => Some("task-group"),
            Scenario::TaskOverflow => Some("task-overflow"),
            Scenario::Notifications | Scenario::NotificationsDnd => Some("notifications"),
            Scenario::NotificationPrivacy => Some("notification-privacy"),
            Scenario::QuickSettings => Some("quick-settings"),
            Scenario::AudioDevices | Scenario::AudioOffline => Some("audio-devices"),
            Scenario::SharingDetails => Some("sharing-details"),
            Scenario::PanelSettings | Scenario::PanelSettingsPartial => Some("panel-settings"),
            Scenario::SessionMenu => Some("session-menu"),
            Scenario::Calendar => Some("calendar"),
            Scenario::EmptyTrash => Some("empty-trash"),
            _ => None,
        }
    }
}
