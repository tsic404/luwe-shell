use std::cell::RefCell;
use std::rc::Rc;

use gtk4::accessible::{AccessibleExtManual, Property, State};
use gtk4::prelude::*;
use gtk4::{
    AccessibleRole, Align, Box as GtkBox, Button, FlowBox, FlowBoxChild, Grid, Orientation,
};
use luwe_sdk_controls::{
    ActionId, Availability as SdkAvailability, BusinessStatus, ControlId, ControlModel, Direction,
    Field, SelectionList, SelectionOption, Switch,
};
use luwe_shell_core::contrast;
use luwe_shell_core::desktop::DesktopMenuAction;
use luwe_shell_core::format;
use luwe_shell_core::ids::{AppId, AudioDeviceId, OutputId};
use luwe_shell_core::intent::PanelApplyScope;
use luwe_shell_core::launcher::{self, SettingsSearchResult};
use luwe_shell_core::model::*;
use luwe_shell_core::panel;
use luwe_shell_core::quick;
use luwe_shell_core::schedule;
use luwe_shell_core::shell::{FocusSource, LauncherPane, Overlay as ShellOverlay};
use luwe_shell_core::window_switch::WindowEntry;

use crate::icons::{self, Icon};
use crate::ui::controls::{self, SdkBinding, SdkKind};
use crate::ui::widgets::*;
use crate::ui::AppState;
use crate::wallpaper;

pub fn build(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    overlay: &ShellOverlay,
    sdk: &mut Vec<SdkBinding>,
    grid_columns: &mut usize,
) -> (String, GtkBox) {
    match overlay {
        ShellOverlay::DesktopMenu => ("桌面菜单".into(), build_desktop_menu(app, state)),
        ShellOverlay::Launcher(pane) => {
            let title = match pane {
                LauncherPane::Home => "启动器",
                LauncherPane::AllApps => "全部应用",
                LauncherPane::Calculator => "计算",
                LauncherPane::Settings => "设置项",
            };
            (
                title.into(),
                build_launcher(app, state, *pane, grid_columns),
            )
        }
        ShellOverlay::WorkspaceOverview => ("工作区".into(), build_workspaces(app, state)),
        ShellOverlay::WindowSwitcher { .. } => {
            ("本席窗口".into(), build_window_switcher(app, state))
        }
        ShellOverlay::TaskGroup { app_id } => {
            let title = app
                .controller
                .task_groups()
                .into_iter()
                .find(|group| &group.app_id == app_id)
                .map(|group| format!("{} · 窗口", group.app_name))
                .unwrap_or_else(|| "应用窗口".into());
            (title, build_task_group(app, state, app_id))
        }
        ShellOverlay::TaskOverflow => ("更多应用".into(), build_task_overflow(app, state)),
        ShellOverlay::Notifications => ("通知中心".into(), build_notifications(app, state, sdk)),
        ShellOverlay::NotificationPrivacy => (
            "通知与隐私".into(),
            build_notification_privacy(app, state, sdk),
        ),
        ShellOverlay::QuickSettings => ("快捷设置".into(), build_quick_settings(app, state, sdk)),
        ShellOverlay::AudioDevices => ("音频设备".into(), build_audio_devices(app, state, sdk)),
        ShellOverlay::SharingDetails => ("共享详情".into(), build_sharing_details(app, state)),
        ShellOverlay::PanelSettings => ("面板设置".into(), build_panel_settings(app, state, sdk)),
        ShellOverlay::SessionMenu => ("会话菜单".into(), build_session_menu(app, state)),
        ShellOverlay::Calendar => ("日历".into(), build_calendar(app, state)),
        ShellOverlay::DesktopNamePrompt { kind } => {
            let title = match kind {
                luwe_shell_core::intent::DesktopCreateKind::File => "新建文件",
                luwe_shell_core::intent::DesktopCreateKind::Folder => "新建文件夹",
            };
            (title.into(), build_name_prompt(app, state, *kind))
        }
        ShellOverlay::EmptyTrashConfirm => ("清空回收站".into(), build_empty_trash(app, state)),
    }
}

fn launcher_columns_for_compact(app: &AppState) -> usize {
    if app.config.width <= 520 {
        2
    } else if app.config.width <= 760 {
        4
    } else {
        6
    }
}

fn search_entry(
    state: &Rc<RefCell<AppState>>,
    placeholder: &str,
    text: &str,
    focus_name: &str,
) -> gtk4::Entry {
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some(placeholder));
    entry.set_text(text);
    entry.add_css_class("entry");
    entry.set_focusable(true);
    entry.set_widget_name(&format!("focus:{focus_name}"));
    entry.update_property(&[Property::Label(placeholder)]);
    let state = Rc::clone(state);
    entry.connect_changed(move |entry| {
        let text = entry.text().to_string();
        {
            let mut app = state.borrow_mut();
            app.controller.set_launcher_query(text);
        }
        crate::ui::queue_refresh(&state);
    });
    entry
}

fn section_heading(icon: Icon, text: &str, palette: &contrast::ThemePalette) -> GtkBox {
    let row = horizontal(8);
    row.append(&icons::icon_widget(icon, 20, palette.text));
    row.append(&section_title(text));
    row
}

fn quick_tile(icon: Icon, text: &str, active: bool, palette: &contrast::ThemePalette) -> GtkBox {
    let tile = vertical(2);
    tile.set_hexpand(true);
    tile.add_css_class("quick-tile");
    if active {
        tile.add_css_class("quick-tile-active");
    }
    let icon_color = if active {
        palette.accent_text
    } else {
        palette.text
    };
    tile.append(&icons::icon_widget(icon, 22, icon_color));
    let text_label = label(text, &["quick-tile-label"], true);
    text_label.set_halign(Align::Center);
    text_label.set_xalign(0.5);
    text_label.set_justify(gtk4::Justification::Center);
    text_label.set_max_width_chars(12);
    tile.append(&text_label);
    tile
}

fn app_grid(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    apps: &[&AppEntry],
    columns: usize,
) -> Grid {
    let palette = contrast::palette(app.theme);
    let grid = Grid::new();
    grid.set_column_spacing(8);
    grid.set_row_spacing(10);
    grid.set_column_homogeneous(false);
    grid.set_halign(Align::Start);
    let pinned_ids = app.controller.effective_pinned();
    for (index, entry) in apps.iter().enumerate() {
        let col = (index % columns) as i32;
        let row = (index / columns) as i32;
        let cell = vertical(4);
        cell.set_halign(Align::Fill);
        cell.set_width_request(90);
        let availability = launcher::launch_availability(entry);
        let reason = availability.as_ref().err().cloned();
        let launch_id = entry.app_id.clone();
        let name = entry.name.clone();
        let launch = Button::new();
        let content = vertical(4);
        content.set_halign(Align::Center);
        content.append(&crate::ui::app_icon_widget(
            app,
            entry.app_id.as_str(),
            &entry.name,
            40,
            palette.text,
        ));
        let name_label = label(&name, &["app-label"], true);
        name_label.set_halign(Align::Center);
        name_label.set_xalign(0.5);
        name_label.set_justify(gtk4::Justification::Center);
        name_label.set_max_width_chars(12);
        content.append(&name_label);
        launch.set_child(Some(&content));
        wire_button(
            state,
            &launch,
            &name,
            reason.as_deref().unwrap_or("启动此应用"),
            &format!("launcher-app:{}", entry.app_id),
            &["app-card"],
            availability.is_ok(),
            reason.as_deref(),
            move |app| {
                app.local_error = None;
                if let Err(error) = app.controller.launch_app(&launch_id) {
                    app.local_error = Some(error);
                }
            },
        );
        launch.set_hexpand(true);
        cell.append(&launch);
        if let Some(phase) = app.controller.launch_phase(&entry.app_id) {
            let mut text = phase.label().to_string();
            if let Some(failure) = phase.failure_reason() {
                text = format!("{text}：{failure}");
            }
            if let Some(hint) = phase.launcher_hint() {
                if !text.contains(hint) {
                    text = format!("{text}（{hint}）");
                }
            }
            cell.append(&secondary(&text));
        }
        if let Some(reason) = &reason {
            cell.append(&secondary(&format!("不可启动：{reason}")));
        }
        let pinned = pinned_ids.contains(&entry.app_id);
        let pin_text = if pinned { "取消固定" } else { "固定" };
        let pin_id = entry.app_id.clone();
        let pin = Button::with_label(pin_text);
        wire_button(
            state,
            &pin,
            &format!("{pin_text} {name}"),
            "固定是独立操作，不启动应用",
            &format!("launcher-pin:{}", entry.app_id),
            &["pin-button"],
            true,
            None,
            move |app| {
                app.local_error = None;
                app.controller.toggle_pin(&pin_id);
            },
        );
        pin.set_halign(Align::Center);
        cell.append(&pin);
        grid.attach(&cell, col, row, 1, 1);
    }
    grid
}

fn recent_list(app: &AppState, state: &Rc<RefCell<AppState>>, apps: &[&AppEntry]) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let list = vertical(2);
    for entry in apps {
        let availability = launcher::launch_availability(entry);
        let reason = availability.as_ref().err().cloned();
        let launch_id = entry.app_id.clone();
        let name = entry.name.clone();
        let row = horizontal(12);
        row.set_margin_start(2);
        row.set_margin_end(2);
        row.append(&crate::ui::app_icon_widget(
            app,
            entry.app_id.as_str(),
            &entry.name,
            32,
            palette.text,
        ));
        let text = vertical(0);
        text.append(&label(&name, &["recent-name"], false));
        text.append(&label("本登录", &["recent-meta"], false));
        row.append(&text);
        let widget = Button::new();
        widget.set_child(Some(&row));
        widget.set_halign(Align::Fill);
        wire_button(
            state,
            &widget,
            &format!("打开 {name}"),
            reason.as_deref().unwrap_or("启动此应用"),
            &format!("launcher-recent:{}", entry.app_id),
            &["recent-row"],
            availability.is_ok(),
            reason.as_deref(),
            move |app| {
                app.local_error = None;
                if let Err(error) = app.controller.launch_app(&launch_id) {
                    app.local_error = Some(error);
                }
            },
        );
        list.append(&widget);
    }
    list
}

fn build_launcher(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    pane: LauncherPane,
    grid_columns: &mut usize,
) -> GtkBox {
    let columns = launcher_columns_for_compact(app);
    *grid_columns = columns;
    let root = vertical(10);
    match pane {
        LauncherPane::Home => build_launcher_home(app, state, columns, &root),
        LauncherPane::AllApps => build_launcher_all(app, state, columns, &root),
        LauncherPane::Calculator => build_launcher_calculator(app, state, &root),
        LauncherPane::Settings => build_launcher_settings(app, state, &root),
    }
    root
}

fn build_launcher_home(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    columns: usize,
    root: &GtkBox,
) {
    let query = app.controller.launcher_query().to_string();
    let entry = search_entry(state, "搜索应用名称或关键词", &query, "launcher-search");
    root.append(&entry);
    if let Some(view) = app.controller.launcher_view() {
        if let Some(problem) = view.hotkey.problem() {
            root.append(&message(
                &format!("快捷键不可用：{problem}。仍可从面板「启动」进入。"),
                "warning",
            ));
        }
    }
    if let Some(notice) = app.controller.launcher_notice() {
        root.append(&message(notice, "warning"));
    }
    if !query.trim().is_empty() {
        let results = app.controller.search_results();
        let header = horizontal(8);
        header.append(&section_title(&format!("搜索结果（{}）", results.len())));
        header.append(&spacer());
        header.append(&button(
            state,
            "清除",
            "清除搜索",
            "清空应用搜索词",
            "launcher-clear-search",
            &["plain-button"],
            true,
            None,
            |app| {
                app.controller.set_launcher_query("");
            },
        ));
        root.append(&header);
        if results.is_empty() {
            root.append(&message("没有符合名称或关键词的应用。", "info"));
            root.append(&button(
                state,
                "返回全部应用",
                "返回全部应用",
                "打开全部应用网格",
                "launcher-all-apps",
                &["action-button"],
                true,
                None,
                |app| {
                    app.controller.set_launcher_pane(LauncherPane::AllApps);
                    app.controller.set_launcher_query("");
                },
            ));
        } else {
            root.append(&app_grid(app, state, &results, columns));
        }
        return;
    }

    let pinned_ids = app.controller.effective_pinned();
    let pinned: Vec<&AppEntry> = pinned_ids
        .iter()
        .filter_map(|id| {
            app.controller.launcher_view().and_then(|view| {
                view.apps
                    .iter()
                    .find(|app| &app.app_id == id && app.visible)
            })
        })
        .collect();
    let pinned_header = horizontal(8);
    pinned_header.append(&section_title("已固定"));
    pinned_header.append(&spacer());
    pinned_header.append(&button(
        state,
        "全部应用",
        "打开全部应用",
        "打开全部应用网格",
        "launcher-all-apps",
        &["nav-button"],
        true,
        None,
        |app| {
            app.controller.set_launcher_pane(LauncherPane::AllApps);
            app.controller.set_launcher_query("");
        },
    ));
    pinned_header.append(&button(
        state,
        "切换窗口",
        "打开本席窗口选择器",
        "打开本席窗口选择器",
        "launcher-window-picker",
        &["nav-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.open_window_picker_from_launcher();
        },
    ));
    root.append(&pinned_header);
    if pinned.is_empty() {
        root.append(&secondary("固定区为空，可从全部应用固定。"));
    } else {
        root.append(&app_grid(app, state, &pinned, columns));
    }

    let recent = app.controller.recent_apps();
    if !recent.is_empty() {
        let header = horizontal(8);
        header.append(&section_title("最近打开"));
        header.append(&spacer());
        header.append(&button(
            state,
            "清除最近",
            "清除最近打开记录",
            "清除本登录的最近应用记录",
            "launcher-clear-recent",
            &["pin-button"],
            true,
            None,
            |app| {
                app.controller.clear_recent();
            },
        ));
        root.append(&header);
        root.append(&recent_list(app, state, &recent));
    }

    root.append(&separator());
    let nav = FlowBox::new();
    nav.set_selection_mode(gtk4::SelectionMode::None);
    nav.set_column_spacing(6);
    nav.set_row_spacing(6);
    nav.set_max_children_per_line(8);
    nav.insert(
        &flow_button(
            state,
            "计算",
            "打开内联计算",
            "launcher-calc",
            &["nav-button"],
            false,
            |app| {
                app.controller.set_launcher_pane(LauncherPane::Calculator);
                app.controller.set_launcher_query("");
            },
        ),
        -1,
    );
    nav.insert(
        &flow_button(
            state,
            "设置项",
            "搜索并打开设置子面板",
            "launcher-settings",
            &["nav-button"],
            false,
            |app| {
                app.controller.set_launcher_pane(LauncherPane::Settings);
                app.controller.set_launcher_query("");
            },
        ),
        -1,
    );
    nav.insert(
        &flow_button(
            state,
            "会话菜单",
            "打开锁屏与退出登录菜单",
            "launcher-session",
            &["nav-button"],
            false,
            |app| {
                app.local_error = None;
                app.controller.open_session_menu(FocusSource::PanelLaunch);
            },
        ),
        -1,
    );
    let nav_row = horizontal(8);
    nav_row.append(&spacer());
    nav_row.append(&nav);
    root.append(&nav_row);
}

fn flow_button<F>(
    state: &Rc<RefCell<AppState>>,
    text: &str,
    description: &str,
    focus_name: &str,
    css: &[&str],
    selected: bool,
    on_click: F,
) -> FlowBoxChild
where
    F: Fn(&mut AppState) + 'static,
{
    let widget = button(
        state,
        text,
        text,
        description,
        focus_name,
        css,
        true,
        None,
        on_click,
    );
    if selected {
        widget.update_state(&[State::Selected(Some(true))]);
    }
    let child = FlowBoxChild::new();
    child.set_child(Some(&widget));
    child.set_focusable(false);
    child
}

fn build_launcher_all(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    columns: usize,
    root: &GtkBox,
) {
    let query = app.controller.launcher_query().to_string();
    let entry = search_entry(state, "搜索应用名称或关键词", &query, "launcher-search");
    root.append(&entry);
    let categories = launcher::available_categories(
        app.controller
            .launcher_view()
            .expect("ready snapshot has launcher view"),
    );
    let current = app.controller.launcher_category();
    let flow = FlowBox::new();
    flow.set_selection_mode(gtk4::SelectionMode::None);
    flow.set_column_spacing(4);
    flow.set_row_spacing(4);
    flow.set_max_children_per_line(8);
    flow.insert(
        &flow_button(
            state,
            "全部",
            "显示全部类别",
            "launcher-category:all",
            &["nav-button"],
            current.is_none(),
            |app| {
                app.controller.set_launcher_category(None);
            },
        ),
        -1,
    );
    for category in categories {
        let label = launcher::category_label(category);
        flow.insert(
            &flow_button(
                state,
                label,
                &format!("按类别浏览：{label}"),
                &format!("launcher-category:{category:?}"),
                &["nav-button"],
                current == Some(category),
                move |app| {
                    app.controller.set_launcher_category(Some(category));
                },
            ),
            -1,
        );
    }
    root.append(&flow);

    let searching = !query.trim().is_empty();
    let apps = if searching {
        app.controller.search_results()
    } else {
        app.controller.category_apps()
    };
    let header = horizontal(8);
    header.append(&section_title(&format!("应用（{}）", apps.len())));
    header.append(&spacer());
    if !searching && current.is_some() {
        header.append(&button(
            state,
            "返回全部",
            "返回全部类别",
            "清除类别筛选",
            "launcher-category:reset",
            &["plain-button"],
            true,
            None,
            |app| {
                app.controller.set_launcher_category(None);
            },
        ));
    }
    root.append(&header);
    if apps.is_empty() {
        let text = if searching {
            "没有符合名称或关键词的应用。"
        } else {
            "该类别没有可见应用。"
        };
        root.append(&message(text, "info"));
        root.append(&button(
            state,
            "返回全部应用",
            "返回全部应用",
            "清除筛选并显示全部应用",
            "launcher-all-apps",
            &["action-button"],
            true,
            None,
            |app| {
                app.controller.set_launcher_category(None);
                app.controller.set_launcher_query("");
            },
        ));
    } else {
        root.append(&app_grid(app, state, &apps, columns));
    }
    root.append(&secondary("类别只影响浏览；应用搜索始终覆盖全部可见应用。"));
}

fn build_launcher_calculator(app: &AppState, state: &Rc<RefCell<AppState>>, root: &GtkBox) {
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("输入算术表达式，例如 2*(3+4)"));
    entry.set_text(app.controller.calculator_input());
    entry.add_css_class("entry");
    entry.set_focusable(true);
    entry.set_widget_name("focus:calculator-input");
    entry.update_property(&[Property::Label("算术表达式")]);
    let entry_state = Rc::clone(state);
    entry.connect_changed(move |entry| {
        let text = entry.text().to_string();
        {
            let mut app = entry_state.borrow_mut();
            app.controller.set_calculator_input(text);
        }
        crate::ui::queue_refresh(&entry_state);
    });
    root.append(&entry);
    match app.controller.calculator_outcome() {
        luwe_shell_core::calculator::CalcOutcome::Hint(text) => {
            root.append(&message(text, "info"));
        }
        luwe_shell_core::calculator::CalcOutcome::Value(value) => {
            let result = elevated(4);
            result.append(&section_title("结果"));
            let value_label = label(&value, &["overlay-title"], false);
            value_label.set_widget_name("calc-result");
            result.append(&value_label);
            let copy = button(
                state,
                "复制结果",
                "复制结果",
                "仅选择此操作才写入本登录剪贴板",
                "calc-copy",
                &["action-button"],
                true,
                None,
                |app| {
                    app.local_error = None;
                    if app.controller.copy_calculator_result().is_none() {
                        app.local_error = Some("当前没有可复制的结果".into());
                    }
                },
            );
            result.append(&copy);
            root.append(&result);
        }
        luwe_shell_core::calculator::CalcOutcome::Error(error) => {
            root.append(&message(error.label(), "error"));
        }
    }
    if let Some(copied) = app.controller.last_copied() {
        root.append(&message(
            &format!("已复制到本登录剪贴板：{copied}"),
            "success",
        ));
    }
    root.append(&secondary(
        "仅接受十进制数字、小数点和括号以及 + - * /；乘法须写明 *，不会执行或转发输入。",
    ));
    root.append(&secondary(
        "输入至多 128 字符、括号深度 16、数值绝对值不超过 10¹²；结果最多 8 位小数。",
    ));
}

fn build_launcher_settings(app: &AppState, state: &Rc<RefCell<AppState>>, root: &GtkBox) {
    let query = app.controller.launcher_query().to_string();
    let entry = search_entry(
        state,
        "搜索设置子面板（名称或关键词）",
        &query,
        "settings-search",
    );
    root.append(&entry);
    if let Some(notice) = app.controller.launcher_notice() {
        root.append(&message(notice, "warning"));
    }
    match app.controller.settings_search() {
        None => {
            root.append(&message("正在读取设置清单。", "info"));
        }
        Some(SettingsSearchResult::Unavailable(reason)) => {
            root.append(&message(&format!("设置入口不可用：{reason}"), "warning"));
            root.append(&secondary("应用搜索和全部应用仍可用。"));
            root.append(&button(
                state,
                "返回应用搜索",
                "返回应用搜索",
                "返回启动器应用入口",
                "launcher-settings-back",
                &["plain-button"],
                true,
                None,
                |app| {
                    app.controller.set_launcher_pane(LauncherPane::Home);
                    app.controller.set_launcher_query("");
                },
            ));
        }
        Some(SettingsSearchResult::Empty) => {
            root.append(&message("没有匹配的设置项。", "info"));
            root.append(&secondary("保留当前查询，应用搜索和全部应用仍可用。"));
            root.append(&button(
                state,
                "返回应用搜索",
                "返回应用搜索",
                "返回启动器应用入口",
                "launcher-settings-back",
                &["plain-button"],
                true,
                None,
                |app| {
                    app.controller.set_launcher_pane(LauncherPane::Home);
                    app.controller.set_launcher_query("");
                },
            ));
        }
        Some(SettingsSearchResult::Matches(matches)) => {
            root.append(&section_title(&format!("设置项（{}）", matches.len())));
            for subpanel in matches {
                let availability = launcher::settings_availability(subpanel);
                let reason = availability.as_ref().err().cloned();
                let row = elevated(4);
                let header = horizontal(8);
                header.append(&section_title(&subpanel.title));
                header.append(&spacer());
                let id = subpanel.id.clone();
                let title = subpanel.title.clone();
                let open = button(
                    state,
                    "打开",
                    &format!("打开设置项 {}", subpanel.title),
                    reason
                        .as_deref()
                        .unwrap_or("向 Settings 提交此子面板的导航意愿"),
                    &format!("settings-open:{}", subpanel.id),
                    &["plain-button"],
                    availability.is_ok(),
                    reason.as_deref(),
                    move |app| {
                        app.local_error = None;
                        if let Err(error) = app.controller.open_settings_subpanel(&id) {
                            app.local_error = Some(error);
                        } else {
                            app.controller
                                .push_toast(format!("已请求打开设置项：{title}"), true);
                        }
                    },
                );
                header.append(&open);
                row.append(&header);
                if !subpanel.keywords.is_empty() {
                    row.append(&secondary(&subpanel.keywords.join("、")));
                }
                if let Some(reason) = reason {
                    row.append(&secondary(&format!("不可用：{reason}")));
                }
                root.append(&row);
            }
        }
    }
    root.append(&secondary(
        "只打开 Settings 为当前登录发布的子面板，不写入偏好，也不把输入当作地址或命令。",
    ));
}

fn build_window_switcher(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(8);
    let entries = app.controller.window_entries();
    if app.controller.launcher_query().trim().is_empty() {
        // No query to retain; the picker still keeps the launcher return path.
    } else {
        root.append(&secondary(&format!(
            "返回启动器时保留本次查询：{}",
            app.controller.launcher_query()
        )));
    }
    root.append(&window_entries_list(app, state, &entries));
    root
}

fn window_entries_list(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    entries: &[WindowEntry],
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(6);
    if let Some(notice) = app.controller.window_selection().notice() {
        root.append(&message(notice, "warning"));
    }
    if let Some(awaiting) = app.controller.window_selection().awaiting() {
        if let Some(entry) = entries.iter().find(|entry| &entry.window_id == awaiting) {
            root.append(&message(&format!("等待窗口确认：{}", entry.title), "info"));
        }
    }
    if entries.is_empty() {
        root.append(&message("暂无可切换的窗口。", "info"));
        root.append(&secondary(
            "仅列出本登录、本席获准读取的窗口；读失败不当作空列表。",
        ));
        return root;
    }
    let selected = app.controller.window_selection().selected().cloned();
    let awaiting = app.controller.window_selection().awaiting().cloned();
    for entry in entries {
        let content = vertical(2);
        let header = horizontal(6);
        header.append(&crate::ui::app_icon_widget(
            app,
            entry.app_id.as_str(),
            &entry.app_name,
            20,
            palette.text,
        ));
        header.append(&section_title(&entry.title));
        if entry.focused {
            header.append(&label("当前", &["badge"], false));
        }
        if selected.as_ref() == Some(&entry.window_id) {
            header.append(&label("预选", &["badge"], false));
        }
        if awaiting.as_ref() == Some(&entry.window_id) {
            header.append(&label("等待确认", &["badge"], false));
        }
        content.append(&header);
        content.append(&secondary(&format!(
            "{} · 工作区：{} · 输出：{}",
            entry.app_name, entry.workspace_name, entry.output_name
        )));
        if let Some(reason) = entry.eligibility.reason() {
            content.append(&secondary(&format!("只读：{reason}")));
        }
        let description = entry.accessible_label();
        let target_id = entry.window_id.clone();
        let target_generation = entry.generation;
        let row = list_row_button(
            state,
            &content,
            &description,
            &description,
            &format!("window:{}", entry.window_id),
            selected.as_ref() == Some(&entry.window_id),
            entry.eligibility.reason(),
            move |app| {
                app.local_error = None;
                let fresh = app
                    .controller
                    .window_entries()
                    .into_iter()
                    .find(|candidate| {
                        candidate.window_id == target_id
                            && candidate.generation == target_generation
                    });
                let Some(fresh) = fresh else {
                    app.local_error = Some("目标窗口已失效，请重新选择".into());
                    return;
                };
                app.controller.preselect_window(&fresh);
                if let Err(reason) = app.controller.confirm_window(&fresh) {
                    if fresh.eligibility.reason().is_none() {
                        app.local_error = Some(reason);
                    }
                }
            },
        );
        root.append(&row);
    }
    root.append(&secondary(
        "预选不改变活动窗口；确认后等待当前视图确认焦点才完成。",
    ));
    root
}

fn build_task_group(app: &AppState, state: &Rc<RefCell<AppState>>, app_id: &AppId) -> GtkBox {
    let root = vertical(8);
    let group = app
        .controller
        .task_groups()
        .into_iter()
        .find(|group| &group.app_id == app_id);
    if let Some(group) = &group {
        let pinned = app.controller.effective_pinned().contains(&group.app_id);
        let pin_text = if pinned {
            "取消固定"
        } else {
            "固定到任务栏"
        };
        let pin_id = group.app_id.clone();
        let name = group.app_name.clone();
        let pin_row = horizontal(8);
        pin_row.append(&button(
            state,
            pin_text,
            &format!("{pin_text} {name}"),
            "取消固定不关闭应用",
            &format!("task-pin:{}", group.app_id),
            &["plain-button"],
            true,
            None,
            move |app| {
                app.local_error = None;
                app.controller.toggle_pin(&pin_id);
            },
        ));
        pin_row.append(&secondary(&format!("{} 个已确认窗口", group.windows.len())));
        root.append(&pin_row);
    }
    let entries = app.controller.task_group_windows(app_id);
    root.append(&window_entries_list(app, state, &entries));
    root
}

fn build_task_overflow(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(6);
    let layout = app.controller.taskbar_layout(app.config.width as f64);
    let overflow = layout.map(|layout| layout.overflow).unwrap_or_default();
    if overflow.is_empty() {
        root.append(&message("没有更多应用。", "info"));
        root.append(&secondary(
            "任务栏已能容纳全部任务；恢复宽度后入口会从任务栏移除。",
        ));
        return root;
    }
    let entries = app.controller.window_entries();
    for group in overflow {
        let content = vertical(2);
        let header = horizontal(6);
        let palette = contrast::palette(app.theme);
        header.append(&crate::ui::app_icon_widget(
            app,
            group.app_id.as_str(),
            &group.app_name,
            20,
            palette.text,
        ));
        header.append(&section_title(&group.app_name));
        if group.active {
            header.append(&label("当前", &["badge"], false));
        }
        content.append(&header);
        let status = if group.windows.is_empty() {
            if group.pinned {
                "固定未运行".to_string()
            } else {
                "未运行".to_string()
            }
        } else {
            format!("{} 个窗口", group.windows.len())
        };
        let status = match &group.launch {
            Some(feedback) => format!("{status} · {}", feedback.state.label()),
            None => status,
        };
        content.append(&secondary(&status));
        let app_id = group.app_id.clone();
        let windows = group.windows.clone();
        let pinned = group.pinned;
        let entries = entries.clone();
        let row = list_row_button(
            state,
            &content,
            &format!("{}，{}", group.app_name, status),
            &status,
            &format!("overflow:{}", group.app_id),
            false,
            None,
            move |app| {
                app.local_error = None;
                if windows.is_empty() {
                    if pinned {
                        if let Err(reason) = app.controller.launch_app(&app_id) {
                            app.local_error = Some(reason);
                        }
                    }
                } else if windows.len() == 1 {
                    if let Some(entry) = entries.iter().find(|entry| entry.window_id == windows[0])
                    {
                        let entry = entry.clone();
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
            },
        );
        root.append(&row);
    }
    root.append(&secondary(
        "溢出顺序：当前活动组、固定偏好顺序，再其余运行项。",
    ));
    root
}

fn build_workspaces(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(8);
    if let Some(notice) = app.controller.workspace_selection().notice() {
        root.append(&message(notice, "warning"));
    }
    if let Some(awaiting) = app.controller.workspace_selection().awaiting() {
        root.append(&message(&format!("等待工作区确认：{}", awaiting), "info"));
    }
    let entries = app.controller.workspace_entries();
    if entries.is_empty() {
        root.append(&message("没有可切换的工作区。", "info"));
        return root;
    }
    let selected = app.controller.workspace_selection().selected().cloned();
    let awaiting = app.controller.workspace_selection().awaiting().cloned();
    let flow = FlowBox::new();
    flow.set_selection_mode(gtk4::SelectionMode::None);
    flow.set_column_spacing(16);
    flow.set_row_spacing(12);
    flow.set_max_children_per_line(if app.config.width < 760 { 1 } else { 2 });
    flow.set_halign(Align::Start);
    for entry in &entries {
        let content = vertical(6);
        content.set_halign(Align::Fill);
        let thumb_width = if app.config.width < 760 { 180 } else { 232 };
        content.append(&wallpaper::thumbnail_widget(
            app.theme,
            thumb_width,
            144,
            5.0,
        ));
        let header = horizontal(6);
        let name_label = label(&entry.name, &["workspace-name"], false);
        name_label.set_hexpand(true);
        name_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        header.append(&name_label);
        if entry.active {
            header.append(&label("当前", &["workspace-state"], false));
        }
        if selected.as_ref() == Some(&entry.workspace_id) {
            header.append(&label("预选", &["workspace-state"], false));
        }
        if awaiting.as_ref() == Some(&entry.workspace_id) {
            header.append(&label("等待切换", &["workspace-state"], false));
        }
        content.append(&header);
        let details = horizontal(6);
        if let Some(count) = entry.window_count {
            details.append(&label(
                &format!("{count} 个窗口"),
                &["workspace-count"],
                false,
            ));
        }
        details.append(&spacer());
        details.append(&label(&entry.scope_label, &["secondary"], false));
        content.append(&details);
        if let Some(reason) = entry.eligibility.reason() {
            content.append(&label(&format!("只读：{reason}"), &["secondary"], true));
        }
        if entry.active {
            let bar = GtkBox::new(Orientation::Horizontal, 0);
            bar.add_css_class("workspace-bar");
            bar.set_halign(Align::Center);
            content.append(&bar);
        }
        let target_id = entry.workspace_id.clone();
        let description = format!(
            "{}，标记{}，作用域{}，{}{}",
            entry.name,
            entry.short_marker,
            entry.scope_label,
            if entry.active {
                "当前工作区"
            } else {
                "可切换"
            },
            entry
                .window_count
                .map(|count| format!("，{count} 个窗口"))
                .unwrap_or_default()
        );
        let widget = Button::new();
        widget.set_child(Some(&content));
        widget.set_width_request(256);
        widget.set_halign(Align::Fill);
        let mut css = vec!["workspace-card"];
        let is_selected = selected.as_ref() == Some(&entry.workspace_id);
        if is_selected {
            css.push("workspace-card-selected");
        }
        wire_button(
            state,
            &widget,
            &description,
            &description,
            &format!("workspace:{}", entry.workspace_id),
            &css,
            entry.eligibility.reason().is_none(),
            entry.eligibility.reason(),
            move |app| {
                app.local_error = None;
                let fresh = app
                    .controller
                    .workspace_entries()
                    .into_iter()
                    .find(|candidate| candidate.workspace_id == target_id);
                let Some(fresh) = fresh else {
                    app.local_error = Some("目标工作区已失效，请重新读取".into());
                    return;
                };
                app.controller.preselect_workspace(&fresh);
                if let Err(reason) = app.controller.confirm_workspace(&fresh) {
                    if fresh.eligibility.reason().is_none() && !fresh.active {
                        app.local_error = Some(reason);
                    }
                }
            },
        );
        if is_selected {
            widget.update_state(&[State::Selected(Some(true))]);
        }
        let child = FlowBoxChild::new();
        child.set_child(Some(&widget));
        child.set_focusable(false);
        flow.insert(&child, -1);
    }
    root.append(&flow);
    root.append(&secondary(
        "当前区标记与窗口计数来自同一连贯视图；未知计数省略，不显示为零。",
    ));
    root
}

#[allow(clippy::too_many_arguments)]
fn list_row_button<F>(
    state: &Rc<RefCell<AppState>>,
    content: &GtkBox,
    a11y_label: &str,
    description: &str,
    focus_name: &str,
    selected: bool,
    read_only_reason: Option<&str>,
    on_click: F,
) -> Button
where
    F: Fn(&mut AppState) + 'static,
{
    let widget = Button::new();
    widget.set_child(Some(content));
    widget.set_hexpand(true);
    let mut css = vec!["list-row"];
    if selected {
        css.push("list-row-selected");
    }
    wire_button(
        state,
        &widget,
        a11y_label,
        description,
        focus_name,
        &css,
        true,
        None,
        on_click,
    );
    if selected {
        widget.update_state(&[State::Selected(Some(true))]);
    }
    if let Some(reason) = read_only_reason {
        widget.update_state(&[State::Disabled(true)]);
        widget.update_property(&[
            Property::Label(a11y_label),
            Property::Description(&format!("只读：{reason}")),
        ]);
        widget.set_tooltip_text(Some(&format!("只读：{reason}")));
    }
    widget
}

fn dnd_section(
    app: &AppState,
    _state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let section = elevated(6);
    let status = app.controller.dnd_status();
    let heading = horizontal(8);
    heading.append(&icons::icon_widget(Icon::Moon, 20, palette.text));
    heading.append(&section_title("勿扰"));
    section.append(&heading);
    section.append(&label(
        &format!("当前状态：{}", status.reason.label()),
        &["row-meta"],
        true,
    ));
    let snapshot = app.controller.snapshot();
    if let Some(snapshot) = snapshot {
        if let Some(instance) = status.active_instance {
            section.append(&secondary(&format!(
                "生效时段：{}",
                schedule::describe_instance(&instance)
            )));
        } else if let Some(plan) = &snapshot.notifications.dnd.schedule {
            if plan.enabled {
                section.append(&secondary(&format!(
                    "计划：{}（{}）",
                    schedule::describe_plan(plan),
                    snapshot.formatting.time_zone
                )));
            } else {
                section.append(&secondary("计划勿扰已关闭。"));
            }
            if let Err(reason) = plan.validate() {
                section.append(&message(&format!("计划无效：{reason}"), "warning"));
            }
        } else {
            section.append(&secondary("未设置计划勿扰。"));
        }
        if let Some(reason) = &snapshot.notifications.dnd.save_failure_reason {
            section.append(&message(
                &format!("保存失败：{reason}；仍按原生效值判断。"),
                "error",
            ));
        }
    }
    let availability = match snapshot
        .and_then(|snapshot| snapshot.notifications.dnd.save_failure_reason.clone())
    {
        Some(reason) => SdkAvailability::Disabled { reason },
        None => SdkAvailability::Enabled,
    };
    let model = Switch {
        control_id: ControlId::new("dnd-manual"),
        action_id: ActionId::new("dnd-manual"),
        label: "手动勿扰".into(),
        checked: status.manual,
        availability,
        status: BusinessStatus::Idle,
        helper_text: Some("手动开关与计划分开；关闭手动不会取消计划。".into()),
        direction: Direction::Ltr,
    };
    if let Some(widget) = controls::bind_switch(
        sdk,
        SdkKind::DndManual,
        model,
        controls::sdk_theme(app.theme),
        app.config.reduced_motion,
        controls::switch_state_labels(app.controller.formatting()),
    ) {
        section.append(&widget);
    }
    if let Some(error) = app.controller.dnd_error() {
        section.append(&message(error, "error"));
    }
    section
}

fn build_notifications(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(8);
    root.append(&dnd_section(app, state, sdk));
    if let Some(notice) = app.controller.notification_notice() {
        root.append(&message(notice, "info"));
    }
    let actions = horizontal(6);
    actions.append(&button(
        state,
        "通知与隐私",
        "打开通知与隐私",
        "打开每应用横幅开关与勿扰计划",
        "notifications-privacy",
        &["pin-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            if let Err(reason) = app.controller.open_notification_privacy() {
                app.local_error = Some(reason);
            }
        },
    ));
    actions.append(&spacer());
    if app.controller.unread_count() > 0 {
        actions.append(&button(
            state,
            "全部标为已读",
            "全部标为已读",
            "标为已读不会关闭通知",
            "notifications-read-all",
            &["pin-button"],
            true,
            None,
            |app| {
                app.controller.notification_store_mut().mark_all_read();
            },
        ));
    }
    if !app.controller.history().is_empty() {
        actions.append(&button(
            state,
            "清除全部",
            "清除全部通知",
            "清除当前登录的全部通知记录",
            "notifications-clear-all",
            &["pin-button"],
            true,
            None,
            |app| {
                app.local_error = None;
                app.controller.clear_all_notifications();
            },
        ));
    }
    root.append(&actions);

    let history = app.controller.history();
    root.append(&section_title(&format!("历史通知（{}）", history.len())));
    if history.is_empty() {
        root.append(&message("暂无通知。", "info"));
        root.append(&secondary("后台通知会保留在这里；即时 Toast 不进入历史。"));
        return root;
    }
    let formatting = app.controller.formatting();
    for record in history {
        let card = vertical(6);
        card.add_css_class("list-row");
        if !record.read {
            card.add_css_class("notification-unread");
        }
        card.set_accessible_role(AccessibleRole::Group);
        card.update_property(&[
            Property::Label(&format!("通知：{}，{}", record.app_name, record.summary)),
            Property::Description(&record.body),
        ]);
        let top = horizontal(10);
        if !record.read {
            let bar = GtkBox::new(Orientation::Vertical, 0);
            bar.add_css_class("unread-bar");
            bar.set_valign(Align::Center);
            top.append(&bar);
        }
        top.append(&crate::ui::app_icon_widget(
            app,
            &record.sender.desktop_id,
            &record.app_name,
            20,
            palette.text,
        ));
        let text = vertical(2);
        text.set_hexpand(true);
        let header = horizontal(6);
        header.append(&label(
            &format!("{} · {}", record.app_name, record.summary),
            &["row-title"],
            true,
        ));
        header.append(&spacer());
        let time_text = formatting
            .map(|formatting| format::format_clock(record.updated_at, formatting).time)
            .unwrap_or_else(|| record.updated_at.format("%H:%M").to_string());
        header.append(&label(&time_text, &["secondary"], false));
        if !record.read {
            header.append(&label("未读", &["overlay-unread"], false));
        }
        text.append(&header);
        if record.body != record.summary {
            text.append(&label(&record.body, &["secondary"], true));
        }
        top.append(&text);
        card.append(&top);
        let row = horizontal(6);
        row.set_halign(Align::End);
        for action in record.valid_actions() {
            let id = record.id;
            let key = action.key.clone();
            row.append(&button(
                state,
                &action.label,
                &format!("{}：{}", record.app_name, action.label),
                "将动作回传给原通知发送方",
                &format!("notification-action:{id}:{key}"),
                &["pin-button"],
                true,
                None,
                move |app| {
                    app.local_error = None;
                    if let Err(reason) = app.controller.invoke_notification_action(id, &key) {
                        app.local_error = Some(reason);
                    }
                },
            ));
        }
        if !record.read {
            let id = record.id;
            row.append(&button(
                state,
                "标为已读",
                &format!("将 {} 的通知标为已读", record.app_name),
                "标为已读不会关闭通知",
                &format!("notification-read:{id}"),
                &["pin-button"],
                true,
                None,
                move |app| {
                    app.controller.mark_read(id);
                },
            ));
        }
        let id = record.id;
        row.append(&button(
            state,
            "清除",
            &format!("清除 {} 的通知", record.app_name),
            "从中心移除并关闭此通知",
            &format!("notification-clear:{id}"),
            &["pin-button"],
            true,
            None,
            move |app| {
                app.controller.clear_notification(id);
            },
        ));
        card.append(&row);
        root.append(&card);
    }
    root
}

fn build_notification_privacy(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(8);
    root.append(&dnd_section(app, state, sdk));
    if let Some(notice) = app.controller.notification_notice() {
        root.append(&message(notice, "info"));
    }
    let Some(snapshot) = app.controller.snapshot() else {
        return root;
    };
    match &snapshot.notifications.privacy_entry {
        SettingsEntryState::Unavailable(reason) => {
            root.append(&message(
                &format!("设置入口不可用：{reason}。仍保留本登录已知有效偏好。"),
                "warning",
            ));
        }
        SettingsEntryState::Available => {
            root.append(&button(
                state,
                "打开通知与隐私设置",
                "打开通知与隐私设置",
                "向 Settings 提交通知与隐私页的导航意愿",
                "privacy-open-settings",
                &["plain-button"],
                true,
                None,
                |app| {
                    app.local_error = None;
                    if let Err(reason) = app.controller.open_notification_privacy_settings() {
                        app.local_error = Some(reason);
                    }
                },
            ));
        }
    }

    root.append(&section_heading(Icon::Bell, "每应用横幅", &palette));
    root.append(&secondary(
        "只控制新的普通横幅；记录、未读、临时通知与即时反馈不受影响。",
    ));
    let mut identities: Vec<(AppIdentity, String)> = Vec::new();
    for record in app.controller.history() {
        if !identities
            .iter()
            .any(|(identity, _)| identity == &record.sender)
        {
            identities.push((record.sender.clone(), record.app_name.clone()));
        }
    }
    for identity in &snapshot.notifications.banner_disabled {
        if !identities.iter().any(|(item, _)| item == identity) {
            identities.push((identity.clone(), identity.desktop_id.clone()));
        }
    }
    identities.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    if identities.is_empty() {
        root.append(&secondary("暂无已核实的应用通知身份。"));
    }
    for (identity, app_name) in identities {
        let enabled = !snapshot.notifications.banner_disabled.contains(&identity);
        let label = format!("{app_name} · {}", identity.desktop_id);
        let model = Switch {
            control_id: ControlId::new(format!(
                "banner-{}-{}",
                identity.desktop_id, identity.instance
            )),
            action_id: ActionId::new(format!(
                "banner-{}-{}",
                identity.desktop_id, identity.instance
            )),
            label,
            checked: enabled,
            availability: SdkAvailability::Enabled,
            status: BusinessStatus::Idle,
            helper_text: Some(if enabled {
                "允许弹出新的普通横幅".into()
            } else {
                "已关闭普通横幅；记录与未读保持不变".into()
            }),
            direction: Direction::Ltr,
        };
        if let Some(widget) = controls::bind_switch(
            sdk,
            SdkKind::BannerSwitch(identity),
            model,
            controls::sdk_theme(app.theme),
            app.config.reduced_motion,
            controls::switch_state_labels(app.controller.formatting()),
        ) {
            root.append(&widget);
        }
    }
    root
}

fn audio_direction_key(direction: AudioDirection) -> &'static str {
    match direction {
        AudioDirection::Output => "output",
        AudioDirection::Input => "input",
    }
}

fn audio_scope_key(scope: AudioScope) -> &'static str {
    match scope {
        AudioScope::Login => "login",
        AudioScope::Shared => "shared",
    }
}

/// Encodes direction, scope and device id into one selection value so option
/// focus keys stay unique across audio routes.
pub(crate) fn audio_option_value(
    direction: AudioDirection,
    scope: AudioScope,
    device: &AudioDeviceId,
) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}",
        audio_direction_key(direction),
        audio_scope_key(scope),
        device.as_str()
    )
}

fn media_action_key(action: MediaAction) -> &'static str {
    match action {
        MediaAction::Play => "play",
        MediaAction::Pause => "pause",
        MediaAction::Next => "next",
        MediaAction::Previous => "previous",
    }
}

fn panel_edge_label(edge: PanelEdge) -> &'static str {
    match edge {
        PanelEdge::Top => "上边",
        PanelEdge::Bottom => "下边",
        PanelEdge::Left => "左边",
        PanelEdge::Right => "右边",
    }
}

fn panel_thickness_label(thickness: PanelThickness) -> &'static str {
    match thickness {
        PanelThickness::Thin => "细",
        PanelThickness::Standard => "标准",
        PanelThickness::Wide => "宽",
    }
}

fn panel_scope_label(scope: PanelScope) -> &'static str {
    match scope {
        PanelScope::PerScreen => "每屏",
        PanelScope::FollowPrimary => "跟随主屏",
    }
}

fn panel_preferences_summary(prefs: &PanelPreferences) -> String {
    format!(
        "{} · {} · {} · {}",
        panel_edge_label(prefs.edge),
        panel_thickness_label(prefs.thickness),
        panel_scope_label(prefs.scope),
        if prefs.auto_hide {
            "自动隐藏"
        } else {
            "常驻"
        }
    )
}

fn desktop_action_description(action: DesktopMenuAction) -> &'static str {
    match action {
        DesktopMenuAction::OpenFiles => "在文件管理器中打开当前桌面目录",
        DesktopMenuAction::NewFile => "先确认名称，再在桌面创建空文件",
        DesktopMenuAction::NewFolder => "先确认名称，再在桌面创建文件夹",
        DesktopMenuAction::Paste => "仅使用本登录剪贴板中当前可交付的文件项目",
        DesktopMenuAction::SortName => "按本地化名称升序排列；不移动或改名文件",
        DesktopMenuAction::SortModified => "按修改时间从新到旧排列；不移动或改名文件",
        DesktopMenuAction::EmptyTrash => "先显示清空范围并确认；不越过文件管理器删除",
        DesktopMenuAction::WallpaperSettings => "打开壁纸设置入口",
        DesktopMenuAction::DisplaySettings => "打开显示设置入口",
        DesktopMenuAction::PanelSettings => "调整面板位置、厚度、自动隐藏与显示范围",
    }
}

fn desktop_action_focus_name(action: DesktopMenuAction) -> &'static str {
    match action {
        DesktopMenuAction::OpenFiles => "desktop-open-files",
        DesktopMenuAction::NewFile => "desktop-new-file",
        DesktopMenuAction::NewFolder => "desktop-new-folder",
        DesktopMenuAction::Paste => "desktop-paste",
        DesktopMenuAction::SortName => "desktop-sort-name",
        DesktopMenuAction::SortModified => "desktop-sort-modified",
        DesktopMenuAction::EmptyTrash => "desktop-empty-trash",
        DesktopMenuAction::WallpaperSettings => "desktop-wallpaper-settings",
        DesktopMenuAction::DisplaySettings => "desktop-display-settings",
        DesktopMenuAction::PanelSettings => "desktop-panel-settings",
    }
}

fn desktop_action_icon(action: DesktopMenuAction) -> Icon {
    match action {
        DesktopMenuAction::OpenFiles => Icon::Files,
        DesktopMenuAction::NewFile => Icon::Doc,
        DesktopMenuAction::NewFolder => Icon::Folder,
        DesktopMenuAction::Paste => Icon::Copy,
        DesktopMenuAction::SortName | DesktopMenuAction::SortModified => Icon::Sort,
        DesktopMenuAction::EmptyTrash => Icon::Trash,
        DesktopMenuAction::WallpaperSettings => Icon::Art,
        DesktopMenuAction::DisplaySettings => Icon::Screen,
        DesktopMenuAction::PanelSettings => Icon::Settings,
    }
}

fn build_desktop_menu(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(2);
    if let Some(error) = app.controller.desktop_error() {
        root.append(&message(error, "error"));
    }
    if let Some(notice) = app.controller.desktop_notice() {
        root.append(&message(notice, "success"));
    }
    if let Some(desktop) = app.controller.desktop_snapshot() {
        if !desktop.directory.writable {
            let reason = desktop
                .directory
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "桌面目录不可写".into());
            root.append(&message(&format!("桌面目录只读：{reason}"), "warning"));
        }
        if !desktop.wallpaper.readable {
            let reason = desktop
                .wallpaper
                .reason
                .clone()
                .unwrap_or_else(|| "壁纸不可读，已使用主题纯色".into());
            root.append(&secondary(&format!("壁纸：{reason}")));
        }
    }
    let entries = app.controller.desktop_menu();
    if entries.is_empty() {
        root.append(&message("当前没有可用的桌面操作。", "info"));
        return root;
    }
    for entry in entries {
        let action = entry.action;
        let reason = entry.availability.clone().err();
        let description = match &reason {
            Some(reason) => format!("不可用：{reason}"),
            None => {
                if entry.checked {
                    format!("{}（当前已采用）", desktop_action_description(action))
                } else {
                    desktop_action_description(action).to_string()
                }
            }
        };
        let focus_name = desktop_action_focus_name(action);
        let mut css: Vec<&str> = vec!["menu-item"];
        if entry.checked {
            css.push("menu-item-current");
        } else if entry.destructive {
            css.push("menu-item-danger");
        }
        let content = horizontal(10);
        content.set_margin_top(1);
        content.set_margin_bottom(1);
        content.append(&icons::icon_widget(
            desktop_action_icon(action),
            18,
            if entry.destructive {
                palette.error_text
            } else {
                palette.text
            },
        ));
        let text_label = label(&entry.label, &["menu-item-label"], false);
        text_label.set_hexpand(true);
        content.append(&text_label);
        if entry.checked {
            content.append(&label("当前", &["overlay-unread"], false));
        } else if matches!(
            action,
            DesktopMenuAction::SortName | DesktopMenuAction::SortModified
        ) {
            content.append(&label("›", &["secondary"], false));
        }
        let action_button = Button::new();
        action_button.set_child(Some(&content));
        action_button.set_halign(Align::Fill);
        wire_button(
            state,
            &action_button,
            &entry.label,
            &description,
            focus_name,
            &css,
            reason.is_none(),
            reason.as_deref(),
            move |app| {
                app.local_error = None;
                if !app.controller.execute_desktop_menu_action(action)
                    && app.controller.desktop_error().is_none()
                {
                    app.local_error = Some("当前不能执行此桌面操作".into());
                }
            },
        );
        if entry.checked {
            action_button.update_state(&[State::Selected(Some(true))]);
        }
        root.append(&action_button);
        if let Some(reason) = reason {
            root.append(&secondary(&format!("不可用：{reason}")));
        }
        if matches!(
            action,
            DesktopMenuAction::OpenFiles
                | DesktopMenuAction::SortModified
                | DesktopMenuAction::EmptyTrash
        ) {
            root.append(&separator());
        }
    }
    root
}

fn build_name_prompt(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    kind: luwe_shell_core::intent::DesktopCreateKind,
) -> GtkBox {
    let root = vertical(8);
    let (action_label, action_description) = match kind {
        luwe_shell_core::intent::DesktopCreateKind::File => ("新建文件", "在桌面创建空文件"),
        luwe_shell_core::intent::DesktopCreateKind::Folder => ("新建文件夹", "在桌面创建文件夹"),
    };
    if let Some(desktop) = app.controller.desktop_snapshot() {
        root.append(&secondary(&format!("位置：{}", desktop.directory.location)));
        if !desktop.directory.writable {
            let reason = desktop
                .directory
                .read_only_reason
                .clone()
                .unwrap_or_else(|| "桌面目录不可写".into());
            root.append(&message(&format!("桌面目录不可写：{reason}"), "warning"));
        }
    }
    root.append(&body(&format!(
        "{action_description}；名称由用户确认，同名冲突不会自动覆盖。"
    )));
    if let Some(error) = app.controller.desktop_error() {
        root.append(&message(error, "error"));
    }
    if let Some(error) = app.local_error.as_deref() {
        root.append(&message(error, "error"));
    }
    let entry = gtk4::Entry::new();
    entry.set_placeholder_text(Some("输入名称，例如 季度计划"));
    entry.set_text(&app.name_input);
    entry.add_css_class("entry");
    entry.set_focusable(true);
    entry.set_widget_name("focus:name-entry");
    entry.update_property(&[Property::Label("桌面项目名称")]);
    let entry_state = Rc::clone(state);
    entry.connect_changed(move |entry| {
        entry_state.borrow_mut().name_input = entry.text().to_string();
    });
    root.append(&entry);
    root.append(&secondary(
        "名称不能为空，不能为 . 或 ..，不能包含斜杠或空字符，长度不超过 255。",
    ));
    let actions = horizontal(8);
    actions.append(&button(
        state,
        "取消",
        "取消新建",
        "关闭新建提示，不创建任何项目",
        "cancel",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.name_input.clear();
            app.controller.back();
        },
    ));
    let writable = app
        .controller
        .desktop_snapshot()
        .is_some_and(|desktop| desktop.directory.writable);
    let disabled_reason = if writable {
        None
    } else {
        Some("桌面目录不可写".to_string())
    };
    actions.append(&button(
        state,
        "创建",
        action_label,
        "确认名称并向文件管理器提交创建请求",
        "confirm-create",
        &["action-button"],
        writable,
        disabled_reason.as_deref(),
        move |app| {
            app.local_error = None;
            let name = app.name_input.clone();
            if let Err(reason) = app.controller.create_desktop_entry(kind, &name) {
                app.name_input = name;
                if app.controller.desktop_error().is_none() {
                    app.local_error = Some(reason);
                }
            } else {
                app.name_input.clear();
            }
        },
    ));
    root.append(&actions);
    root
}

fn build_empty_trash(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(8);
    let Some(pending) = app.controller.pending_trash().cloned() else {
        root.append(&message("当前没有待确认的清空操作。", "info"));
        root.append(&secondary(
            "取消不会删除项目；执行前需要先显示当前确认范围。",
        ));
        return root;
    };
    root.append(&message(&pending.warning, "warning"));
    root.append(&body(
        "范围仅限本登录文件管理器确认可管理的回收站；确认后不纳入列表之外的新项目，也不可恢复。",
    ));
    if pending.scope_items.is_empty() {
        root.append(&secondary("当前范围为空。"));
    } else {
        let scope_list = vertical(2);
        scope_list.set_accessible_role(AccessibleRole::List);
        scope_list.update_property(&[Property::Label("待清空范围")]);
        for item in &pending.scope_items {
            scope_list.append(&secondary(&format!("• {item}")));
        }
        root.append(&scope_list);
    }
    root.append(&secondary(&format!(
        "确认范围修订：{}；执行前范围变化会要求重新确认。",
        pending.revision
    )));
    if let Some(error) = app.controller.desktop_error() {
        root.append(&message(error, "error"));
    }
    if let Some(error) = app.local_error.as_deref() {
        root.append(&message(error, "error"));
    }
    let actions = horizontal(8);
    actions.append(&button(
        state,
        "取消",
        "取消清空回收站",
        "不删除任何项目并返回桌面菜单",
        "cancel",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.back();
        },
    ));
    actions.append(&button(
        state,
        "确认清空",
        "确认清空回收站",
        "永久删除以上已展示范围的项目",
        "confirm-empty-trash",
        &["action-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            if let Err(reason) = app.controller.confirm_empty_trash() {
                if app.controller.desktop_error().is_none() {
                    app.local_error = Some(reason);
                }
            }
        },
    ));
    root.append(&actions);
    root
}

fn build_quick_settings(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let root = vertical(8);
    let Some(quick) = app.controller.quick_snapshot() else {
        root.append(&message("正在读取快捷设置。", "info"));
        return root;
    };
    let theme = controls::sdk_theme(app.theme);
    let reduced_motion = app.config.reduced_motion;
    let palette = contrast::palette(app.theme);
    let summary = vertical(8);
    let tiles = horizontal(8);
    tiles.set_homogeneous(true);
    tiles.append(&quick_tile(
        Icon::Wifi,
        &format!(
            "{}{}",
            quick.network_label,
            if quick.network_offline {
                "（离线）"
            } else {
                ""
            }
        ),
        !quick.network_offline,
        &palette,
    ));
    let dnd_manual = app.controller.dnd_status().manual;
    tiles.append(&quick_tile(
        Icon::Moon,
        if dnd_manual {
            "勿扰 · 开"
        } else {
            "勿扰 · 关"
        },
        dnd_manual,
        &palette,
    ));
    tiles.append(&quick_tile(
        Icon::Battery,
        &format!(
            "电量 {}%",
            quick
                .battery_percent
                .map(|value| value.to_string())
                .unwrap_or_else(|| "未知".into())
        ),
        false,
        &palette,
    ));
    summary.append(&tiles);
    if quick.network_offline {
        summary.append(&message("网络后端离线；其他可用控制仍可操作。", "warning"));
    }
    summary.append(&secondary(&format!(
        "会话音量：{}",
        quick
            .session_volume_percent
            .map(|value| format!("{value}%"))
            .unwrap_or_else(|| "未知".into())
    )));
    root.append(&summary);

    root.append(&dnd_section(app, state, sdk));

    let audio = elevated(6);
    audio.append(&section_heading(Icon::Sound, "音频", &palette));
    let audio_state = app.controller.audio_state();
    for route in &quick.audio.routes {
        audio.append(&body(&format!(
            "{} · {}",
            quick::audio_route_label(route),
            quick::audio_current_label(route)
        )));
        if let Some(last) = quick::audio_last_observed_label(route) {
            audio.append(&secondary(&last));
        }
        if !route.read_authorized {
            audio.append(&message("当前登录无权读取此音频路由。", "warning"));
        } else if route.offline {
            audio.append(&message("音频后端离线；写操作已禁用。", "warning"));
        }
        if let Some(route_state) = audio_state.route_state(route.direction, route.scope) {
            if let Some(pending) = &route_state.pending {
                let target = route
                    .devices
                    .iter()
                    .find(|device| device.id == pending.device)
                    .map(|device| device.name.clone())
                    .unwrap_or_else(|| pending.device.to_string());
                audio.append(&message(&format!("提交中：{target}（等待新回读）"), "info"));
            }
            if let Some(error) = &route_state.error {
                audio.append(&message(error, "error"));
            }
            if let Some(notice) = &route_state.notice {
                audio.append(&message(notice, "info"));
            }
        }
    }
    audio.append(&secondary(
        "会话音量与音频路由分开；切换设备不会改变会话音量或开始采音。",
    ));
    let audio_actions = horizontal(6);
    audio_actions.append(&button(
        state,
        "音频设备",
        "打开音频设备",
        "选择输入或输出方向与作用域中的设备",
        "quick-audio-devices",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            if !app.controller.open_audio_devices() {
                app.local_error = Some("当前不能打开音频设备".into());
            }
        },
    ));
    let sound_reason = quick::SOUND_SETTINGS_UNAVAILABLE.to_string();
    audio_actions.append(&button(
        state,
        "打开声音设置",
        "打开声音设置（不可用）",
        &sound_reason,
        "quick-sound-settings",
        &["plain-button"],
        false,
        Some(sound_reason.as_str()),
        |_| {},
    ));
    audio.append(&audio_actions);
    audio.append(&secondary(&sound_reason));
    root.append(&audio);

    if let Some(brightness) = &quick.brightness {
        if brightness.read_authorized {
            let brightness_state = app.controller.brightness_state();
            let section = elevated(6);
            section.append(&section_heading(Icon::Screen, "亮度", &palette));
            section.append(&body(&format!(
                "{} · {}",
                brightness.output_name, brightness.scope_label
            )));
            if brightness.shared_effect {
                section.append(&secondary("调整会共享影响其他登录或席位。"));
            }
            if let Some(pending) = &brightness_state.pending {
                section.append(&message(
                    &format!(
                        "提交中：请求 {}%，实际 {}%",
                        pending.target, brightness.value_percent
                    ),
                    "info",
                ));
            } else if let Some(value) =
                quick::BrightnessState::display_value(brightness, brightness_state)
            {
                section.append(&body(&format!("当前：{value}")));
            }
            let write_reason = quick::brightness_write_reason(brightness);
            let field_availability = match &write_reason {
                Some(reason) => SdkAvailability::Disabled {
                    reason: format!("只读不可写：{reason}"),
                },
                None => SdkAvailability::Enabled,
            };
            let model = ControlModel::Field(Field {
                control_id: ControlId::new(format!("brightness-{}", brightness.output_id)),
                action_id: ActionId::new("brightness"),
                name: format!("亮度 · {}", brightness.output_name),
                unit: Some("%".into()),
                scope: Some(format!(
                    "{} · {}",
                    brightness.scope_label,
                    if brightness.shared_effect {
                        "共享影响"
                    } else {
                        "仅本席"
                    }
                )),
                value: Some(brightness.value_percent.to_string()),
                availability: field_availability,
                helper_text: Some(match &write_reason {
                    Some(_) => "只读时保留实际回读，不能修改。".into(),
                    None => "输入 0-100 后按 Enter 提交；等待同一输出的新回读确认。".into(),
                }),
                direction: Direction::Ltr,
            });
            if let Some(widget) = controls::bind(
                sdk,
                SdkKind::Brightness {
                    output: brightness.output_id.clone(),
                },
                model,
                theme,
                reduced_motion,
            ) {
                section.append(&widget);
            }
            if let Some(error) = &brightness_state.error {
                section.append(&message(error, "error"));
            }
            if let Some(notice) = &brightness_state.notice {
                section.append(&message(notice, "info"));
            }
            section.append(&secondary(
                "仅向 Services 提交此输出的目标亮度；拒绝、离线或权限撤销会保留实际值并说明。",
            ));
            root.append(&section);
        }
    }

    if let MediaView::Visible {
        players,
        capability_reason,
    } = &quick.media
    {
        if !players.is_empty() {
            let media_state = app.controller.media_state();
            let section = elevated(6);
            section.append(&section_heading(Icon::Art, "媒体", &palette));
            if let Some(reason) = capability_reason {
                section.append(&message(reason, "warning"));
            }
            if players.len() > 1 {
                let options: Vec<SelectionOption> = players
                    .iter()
                    .map(|player| SelectionOption {
                        value: player.id.as_str().to_string(),
                        label: format!("{} · {}", player.name, quick::playback_label(player.state)),
                        disabled_reason: None,
                    })
                    .collect();
                let model = ControlModel::SelectionList(SelectionList {
                    control_id: ControlId::new("media-player"),
                    name: "选择播放器".into(),
                    action_id: ActionId::new("media-player"),
                    options,
                    selected: media_state
                        .selected
                        .as_ref()
                        .map(|id| id.as_str().to_string()),
                    availability: SdkAvailability::Enabled,
                    helper_text: Some("先选择具体播放器；确认动作只发给所选播放器。".into()),
                    direction: Direction::Ltr,
                });
                if let Some(widget) =
                    controls::bind(sdk, SdkKind::MediaSelect, model, theme, reduced_motion)
                {
                    section.append(&widget);
                }
            }
            if let Some(player) = media_state.selected_player(&quick.media) {
                section.append(&body(&format!(
                    "{}：{}",
                    player.name,
                    player.title.clone().unwrap_or_else(|| "未知曲目".into())
                )));
                section.append(&secondary(&format!(
                    "状态：{}",
                    quick::playback_label(player.state)
                )));
                if let Some(reason) = &player.read_only_reason {
                    section.append(&message(&format!("只读：{reason}"), "warning"));
                }
                if media_state
                    .pending
                    .as_ref()
                    .is_some_and(|pending| pending.player == player.id)
                {
                    if let Some(pending) = &media_state.pending {
                        section.append(&message(
                            &format!("提交中：{}", quick::media_action_label(pending.action)),
                            "info",
                        ));
                    }
                }
                let selected_required = players.len() > 1 && media_state.selected.is_none();
                if player.allowed_actions.is_empty() {
                    section.append(&secondary("此播放器没有开放可用操作。"));
                } else {
                    let actions = horizontal(6);
                    for action in &player.allowed_actions {
                        let action = *action;
                        let player_id = player.id.clone();
                        let player_name = player.name.clone();
                        let action_label = quick::media_action_label(action);
                        let enabled = player.controllable && !selected_required;
                        let disabled_reason = if let Some(reason) = &player.read_only_reason {
                            Some(reason.clone())
                        } else if selected_required {
                            Some("请先选择具体播放器".into())
                        } else {
                            None
                        };
                        actions.append(&button(
                            state,
                            action_label,
                            &format!("{action_label} {player_name}"),
                            &format!("向所选播放器「{player_name}」提交{action_label}意愿"),
                            &format!(
                                "media-action:{}:{}",
                                player_id.as_str(),
                                media_action_key(action)
                            ),
                            &["plain-button"],
                            enabled,
                            disabled_reason.as_deref(),
                            move |app| {
                                app.local_error = None;
                                if let Err(reason) = app
                                    .controller
                                    .submit_media_action(player_id.clone(), action)
                                {
                                    if app.controller.media_state().error.is_none() {
                                        app.local_error = Some(reason);
                                    }
                                }
                            },
                        ));
                    }
                    section.append(&actions);
                }
            }
            if let Some(error) = &media_state.error {
                section.append(&message(error, "error"));
            }
            if let Some(notice) = &media_state.notice {
                section.append(&message(notice, "info"));
            }
            section.append(&secondary(
                "只使用 Services 返回的可见播放器和允许动作；失效或切换播放器不会向另一播放器重发。",
            ));
            root.append(&section);
        }
    }

    let capture = &quick.capture;
    let capture_state = app.controller.capture_state();
    let capture_section = elevated(6);
    capture_section.append(&section_heading(Icon::Camera, "截图与录屏", &palette));
    capture_section.append(&body(&format!(
        "截图：{}",
        quick::screenshot_status(capture)
    )));
    let shot_enabled = match &capture.screenshot_capability {
        CaptureCapability::Available => {
            !matches!(&capture.screenshot_attempt, CaptureAttempt::Selecting)
        }
        CaptureCapability::Disabled(_) => false,
    };
    let shot_reason = match &capture.screenshot_capability {
        CaptureCapability::Disabled(reason) => Some(reason.clone()),
        CaptureCapability::Available
            if matches!(&capture.screenshot_attempt, CaptureAttempt::Selecting) =>
        {
            Some("正在选择截图目标".into())
        }
        _ => None,
    };
    let shot_row = horizontal(6);
    shot_row.append(&button(
        state,
        "截图",
        "截图",
        "通过门户选择本次截图目标，不附带其他权限",
        "quick-screenshot",
        &["action-button"],
        shot_enabled,
        shot_reason.as_deref(),
        |app| {
            app.local_error = None;
            if let Err(reason) = app.controller.request_screenshot() {
                if app.controller.capture_state().error.is_none() {
                    app.local_error = Some(reason);
                }
            }
        },
    ));
    if matches!(&capture.screenshot_attempt, CaptureAttempt::Completed)
        && capture.screenshot_result.is_some()
    {
        shot_row.append(&button(
            state,
            "打开截图",
            "打开截图",
            "打开本次已保存的截图结果",
            "quick-open-screenshot",
            &["plain-button"],
            true,
            None,
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.open_screenshot() {
                    if app.controller.capture_state().error.is_none() {
                        app.local_error = Some(reason);
                    }
                }
            },
        ));
    }
    capture_section.append(&shot_row);
    if let Some(result) = &capture.screenshot_result {
        if matches!(&capture.screenshot_attempt, CaptureAttempt::Completed) {
            capture_section.append(&secondary(&format!("截图位置：{}", result.location)));
        }
    }
    capture_section.append(&body(&format!(
        "录屏：{}",
        quick::recording_status(capture)
    )));
    let recording_in_progress = matches!(
        &capture.recording.state,
        RecordingState::Recording | RecordingState::StopPending | RecordingState::Stopping
    );
    if recording_in_progress {
        if let Some(target) = &capture.recording.target {
            capture_section.append(&secondary(&format!("录制目标：{target}")));
        }
        capture_section.append(&label(
            quick::recording_status(capture).as_str(),
            &["badge"],
            false,
        ));
        let stop_pending = capture_state.stop_pending.is_some();
        let stop_reason = if stop_pending {
            Some("正在等待停止确认".to_string())
        } else if quick::recording_can_stop(capture) {
            None
        } else {
            Some("当前不能停止录屏".to_string())
        };
        capture_section.append(&button(
            state,
            "停止录屏",
            "停止录屏",
            "停止本次本地录屏并等待实际关闭核对",
            "quick-stop-recording",
            &["action-button"],
            stop_reason.is_none(),
            stop_reason.as_deref(),
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.stop_recording() {
                    if app.controller.capture_state().error.is_none() {
                        app.local_error = Some(reason);
                    }
                }
            },
        ));
    } else {
        let record_reason = match &capture.recording_capability {
            CaptureCapability::Disabled(reason) => Some(reason.clone()),
            CaptureCapability::Available => match &capture.recording.state {
                RecordingState::Idle | RecordingState::Stopped | RecordingState::Failed(_) => None,
                RecordingState::Starting => Some("正在开始录屏".into()),
                RecordingState::Stopping | RecordingState::StopPending => {
                    Some("正在等待停止确认".into())
                }
                RecordingState::Recording => None,
            },
        };
        capture_section.append(&button(
            state,
            "录屏",
            "录屏",
            "通过门户选择本次录屏目标并向 Services 提交录制意愿",
            "quick-record",
            &["action-button"],
            record_reason.is_none(),
            record_reason.as_deref(),
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.request_recording() {
                    if app.controller.capture_state().error.is_none() {
                        app.local_error = Some(reason);
                    }
                }
            },
        ));
    }
    if let Some(notice) = &capture_state.notice {
        capture_section.append(&message(notice, "info"));
    }
    if let Some(error) = &capture_state.error {
        capture_section.append(&message(error, "error"));
    }
    capture_section.append(&secondary(
        "本地录屏只在快捷设置显示状态与停止入口，不占任务栏共享状态槽；同时发生的共享单独显示。",
    ));
    root.append(&capture_section);

    if !quick.sharing.is_empty() {
        let sharing = elevated(6);
        sharing.append(&section_heading(Icon::ShareWatch, "共享状态", &palette));
        if let Some(summary) = app.controller.sharing_summary() {
            sharing.append(&body(&summary.description()));
        }
        for row in &quick.sharing {
            sharing.append(&secondary(&format!("• {}", quick::sharing_row_label(row))));
        }
        sharing.append(&button(
            state,
            "查看共享详情",
            "查看共享详情",
            "打开共享详情，按原授权逐行确认停止",
            "quick-sharing-details",
            &["plain-button"],
            true,
            None,
            |app| {
                app.local_error = None;
                app.controller
                    .open_sharing_details(FocusSource::PanelQuickSettings);
            },
        ));
        sharing.append(&secondary(
            "停止共享须在详情中逐行确认；本地录屏不占此入口。",
        ));
        root.append(&sharing);
    }

    root.append(&secondary(
        "快捷设置只读取设备与门户事实，并向 Services 或门户提交意愿；不在 Shell 内实现授权或硬件后端。",
    ));
    root
}

fn build_audio_devices(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(8);
    let Some(quick) = app.controller.quick_snapshot() else {
        root.append(&message("正在读取音频路由。", "info"));
        return root;
    };
    if quick.audio.routes.is_empty() {
        root.append(&message("没有可用的音频路由。", "info"));
        return root;
    }
    let theme = controls::sdk_theme(app.theme);
    let reduced_motion = app.config.reduced_motion;
    root.append(&secondary(
        "选择设备只做预选；按「切换」才向 Services 提交目标设备、方向与作用域。当前路由以回读为准。",
    ));
    for route in &quick.audio.routes {
        let direction = route.direction;
        let scope = route.scope;
        let route_state = app.controller.audio_state().route_state(direction, scope);
        let candidate = route_state.and_then(|state| state.candidate.clone());
        let pending = route_state.and_then(|state| state.pending.clone());
        let section = elevated(6);
        section.append(&section_heading(
            Icon::Sound,
            &quick::audio_route_label(route),
            &palette,
        ));
        section.append(&body(&quick::audio_current_label(route)));
        if let Some(last) = quick::audio_last_observed_label(route) {
            section.append(&secondary(&last));
        }
        if !route.read_authorized {
            section.append(&message("当前登录无权读取此音频路由。", "warning"));
            if let Some(route_state) = route_state {
                if let Some(error) = &route_state.error {
                    section.append(&message(error, "error"));
                }
                if let Some(notice) = &route_state.notice {
                    section.append(&message(notice, "info"));
                }
            }
            root.append(&section);
            continue;
        }
        if route.offline {
            section.append(&message(
                "音频后端离线；旧读值标为上次观测，写操作已禁用。",
                "warning",
            ));
        }
        if let Some(reason) = &route.write_reason {
            section.append(&secondary(&format!("写限制：{reason}")));
        }
        if route.devices.is_empty() {
            section.append(&message("没有可用设备。", "info"));
        } else {
            let options: Vec<SelectionOption> = route
                .devices
                .iter()
                .map(|device| {
                    let mut name = device.name.clone();
                    if route.current.as_ref() == Some(&device.id) {
                        name.push_str("（当前）");
                    }
                    if pending
                        .as_ref()
                        .is_some_and(|pending| pending.device == device.id)
                    {
                        name.push_str("（提交中）");
                    }
                    let disabled_reason = if device.writable {
                        None
                    } else {
                        Some(
                            device
                                .disabled_reason
                                .clone()
                                .unwrap_or_else(|| "当前登录无权切换此设备".into()),
                        )
                    };
                    SelectionOption {
                        value: audio_option_value(direction, scope, &device.id),
                        label: name,
                        disabled_reason,
                    }
                })
                .collect();
            let list_availability = if route.offline {
                SdkAvailability::Disabled {
                    reason: "音频后端离线，写操作已禁用".into(),
                }
            } else if route.devices.is_empty() {
                SdkAvailability::Disabled {
                    reason: "没有可用设备".into(),
                }
            } else {
                SdkAvailability::Enabled
            };
            let model = ControlModel::SelectionList(SelectionList {
                control_id: ControlId::new(format!(
                    "audio-route-{}-{}",
                    audio_direction_key(direction),
                    audio_scope_key(scope)
                )),
                name: format!(
                    "{}·{} 设备",
                    match direction {
                        AudioDirection::Output => "输出",
                        AudioDirection::Input => "输入",
                    },
                    match scope {
                        AudioScope::Login => "本登录",
                        AudioScope::Shared => "共享",
                    }
                ),
                action_id: ActionId::new(format!(
                    "audio-route-{}-{}",
                    audio_direction_key(direction),
                    audio_scope_key(scope)
                )),
                options,
                selected: candidate
                    .as_ref()
                    .map(|device| audio_option_value(direction, scope, device)),
                availability: list_availability,
                helper_text: Some(if pending.is_some() {
                    "等待确认期间保持预选；当前路由不变。".into()
                } else {
                    "方向、作用域与设备均来自本登录获准的音频投影；预选不写入设备。".into()
                }),
                direction: Direction::Ltr,
            });
            if let Some(widget) = controls::bind(
                sdk,
                SdkKind::AudioRoute { direction, scope },
                model,
                theme,
                reduced_motion,
            ) {
                section.append(&widget);
            }
        }
        if let Some(pending) = &pending {
            let target = route
                .devices
                .iter()
                .find(|device| device.id == pending.device)
                .map(|device| device.name.clone())
                .unwrap_or_else(|| pending.device.to_string());
            section.append(&message(&format!("提交中：{target}"), "info"));
            section.append(&secondary(
                "受理不改当前标记；等待 Services 终态与同域新回读一致后才显示已切换。",
            ));
        }
        if let Some(route_state) = route_state {
            if let Some(error) = &route_state.error {
                section.append(&message(error, "error"));
            }
            if let Some(notice) = &route_state.notice {
                section.append(&message(notice, "info"));
            }
        }
        let (switch_enabled, switch_reason) = if pending.is_some() {
            (false, Some("已有待确认的设备切换".to_string()))
        } else if let Some(candidate) = &candidate {
            let exists = route.devices.iter().any(|device| &device.id == candidate);
            if !exists {
                (false, Some("所选设备已不可用".to_string()))
            } else if let Some(reason) = quick::audio_switch_reason(route, candidate) {
                (false, Some(reason))
            } else {
                (true, None)
            }
        } else {
            (false, Some("请先选择设备".to_string()))
        };
        let target_for_click = candidate.clone();
        section.append(&button(
            state,
            "切换",
            &format!("切换{}", quick::audio_route_label(route)),
            "向 Services 提交所选设备、方向、作用域与期望修订",
            &format!(
                "audio-switch-{}-{}",
                audio_direction_key(direction),
                audio_scope_key(scope)
            ),
            &["action-button"],
            switch_enabled,
            switch_reason.as_deref(),
            move |app| {
                let Some(target) = target_for_click.clone() else {
                    return;
                };
                app.local_error = None;
                if let Err(reason) = app.controller.submit_audio_route(direction, scope, target) {
                    let has_route_error = app
                        .controller
                        .audio_state()
                        .route_state(direction, scope)
                        .and_then(|state| state.error.clone())
                        .is_some();
                    if !has_route_error {
                        app.local_error = Some(reason);
                    }
                }
            },
        ));
        root.append(&section);
    }
    root
}

fn build_sharing_details(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(8);
    let Some(quick) = app.controller.quick_snapshot() else {
        root.append(&message("正在读取共享状态。", "info"));
        return root;
    };
    let sharing_state = app.controller.sharing_state();
    if let Some(error) = &sharing_state.error {
        root.append(&message(error, "error"));
    }
    if let Some(summary) = app.controller.sharing_summary() {
        root.append(&body(&summary.description()));
    }
    if quick.sharing.is_empty() {
        root.append(&message("当前没有正在进行的应用共享或远程协助。", "info"));
        root.append(&secondary(
            "本地录屏只在快捷设置显示；共享入口在无适用状态时不出现。",
        ));
        return root;
    }
    let pending_id = sharing_state.pending.as_ref().map(|(id, _, _)| id.clone());
    for row in &quick.sharing {
        let card = horizontal(10);
        card.add_css_class("list-row");
        card.set_hexpand(true);
        let is_pending = pending_id.as_ref() == Some(&row.id);
        card.append(&icons::icon_widget(
            if is_pending {
                Icon::SharePending
            } else {
                Icon::ShareWatch
            },
            20,
            palette.text,
        ));
        let text = vertical(2);
        text.set_hexpand(true);
        text.append(&label(&row.source_name, &["row-title"], false));
        text.append(&secondary(&format!(
            "{} · {} · {}",
            quick::sharing_kind_label(row.kind),
            quick::sharing_mode_label(row.mode),
            if row.controllable {
                "可停止"
            } else {
                "不可停止"
            }
        )));
        if is_pending {
            text.append(&message(
                "已提交停止请求，等待实际关闭核对；尚不能显示已停止。",
                "info",
            ));
        }
        let stop_reason = quick::sharing_stop_reason(row);
        let (enabled, disabled_reason) = match (&stop_reason, &pending_id) {
            (Some(reason), _) => (false, Some(reason.clone())),
            (None, Some(pending)) if pending == &row.id => {
                (false, Some("正在等待停止确认".to_string()))
            }
            (None, Some(_)) => (false, Some("已有待确认的停止操作".to_string())),
            (None, None) => (true, None),
        };
        let row_id = row.id.clone();
        let stop = button(
            state,
            &row.stop_action_label,
            &quick::sharing_stop_label(row),
            "向原授权提交停止本次共享；缺少关闭证据时保持待核对",
            &format!("sharing-stop:{}", row.id),
            &["plain-button"],
            enabled,
            disabled_reason.as_deref(),
            move |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.stop_sharing(&row_id) {
                    let has_error = app.controller.sharing_state().error.is_some();
                    if !has_error {
                        app.local_error = Some(reason);
                    }
                }
            },
        );
        stop.set_valign(Align::Center);
        card.append(&stop);
        root.append(&card);
        if let Some(reason) = disabled_reason {
            root.append(&secondary(&format!("不可用：{reason}")));
        }
    }
    if !sharing_state.stopped.is_empty() {
        root.append(&message(
            "已有共享在关闭证据到达后从列表移除；其余共享保持原状态。",
            "success",
        ));
    }
    root.append(&secondary(
        "共享详情只列本登录获准来源，不显示席位名称或数量；确认某一行才向原授权提交停止。",
    ));
    root
}

fn build_panel_settings(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
) -> GtkBox {
    let root = vertical(8);
    let preview = app.controller.panel_preview().clone();
    let active = app.controller.active_panel_preferences();
    let theme = controls::sdk_theme(app.theme);
    let reduced_motion = app.config.reduced_motion;
    let outputs = app.controller.outputs().to_vec();
    let output_name = |id: &OutputId| {
        outputs
            .iter()
            .find(|output| &output.id == id)
            .map(|output| output.name.clone())
            .unwrap_or_else(|| id.to_string())
    };

    let preview_card = elevated(6);
    let palette = contrast::palette(app.theme);
    preview_card.append(&section_heading(Icon::Screen, "预览", &palette));
    let preview_output = Size::new(app.config.width as f64, app.config.height as f64);
    let preview_box = Size::new(
        (preview_output.width / 4.0).max(1.0),
        (preview_output.height / 4.0).max(1.0),
    );
    let strip =
        panel::preview_strip_rect(preview_output, preview_box, preview.edge, preview.thickness);
    let preview_widget = wallpaper::panel_preview_widget(
        app.theme,
        preview_box.width as i32,
        preview_box.height as i32,
        strip,
    );
    preview_widget.set_widget_name("panel-preview");
    let details = vertical(4);
    details.append(&body(&format!(
        "{} · {} · {} 逻辑像素",
        panel_edge_label(preview.edge),
        panel_thickness_label(preview.thickness),
        panel::thickness_px(preview.thickness) as i32
    )));
    details.append(&secondary(if app.controller.panel_settings_dirty() {
        "尚未应用"
    } else {
        "当前已生效"
    }));
    details.append(&secondary(&format!(
        "{} · {}",
        panel_scope_label(preview.scope),
        if preview.auto_hide {
            "自动隐藏"
        } else {
            "常驻"
        }
    )));
    details.append(&separator());
    details.append(&body("当前面板"));
    details.append(&secondary(&format!(
        "{} · {} · {} 逻辑像素",
        panel_edge_label(active.edge),
        panel_thickness_label(active.thickness),
        panel::thickness_px(active.thickness) as i32
    )));
    let preview_body = if app.config.width <= 520 {
        vertical(8)
    } else {
        horizontal(16)
    };
    preview_body.append(&preview_widget);
    preview_body.append(&details);
    preview_card.append(&preview_body);
    preview_card.append(&secondary(
        "预览不改变现有面板和窗口布局；提交后只按各输出确认结果显示已应用。",
    ));
    let plan = app.controller.planned_panel_outputs(&preview);
    if let Some(reason) = &plan.reason {
        preview_card.append(&message(reason, "warning"));
    }
    if plan.outputs.is_empty() {
        preview_card.append(&message("没有获准输出会显示此预览。", "info"));
    } else {
        let names: Vec<String> = plan.outputs.iter().map(&output_name).collect();
        preview_card.append(&secondary(&format!("计划输出：{}", names.join("、"))));
    }
    if app.controller.panel_settings_dirty() {
        preview_card.append(&message("预览有未应用的更改。", "info"));
    }
    root.append(&preview_card);

    let edge_selected = match preview.edge {
        PanelEdge::Top => "top",
        PanelEdge::Bottom => "bottom",
        PanelEdge::Left => "left",
        PanelEdge::Right => "right",
    };
    let edge_model = ControlModel::SelectionList(SelectionList {
        control_id: ControlId::new("panel-edge"),
        name: "面板位置".into(),
        action_id: ActionId::new("panel-edge"),
        options: vec![
            SelectionOption {
                value: "top".into(),
                label: "上边".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "bottom".into(),
                label: "下边".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "left".into(),
                label: "左边".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "right".into(),
                label: "右边".into(),
                disabled_reason: None,
            },
        ],
        selected: Some(edge_selected.into()),
        availability: SdkAvailability::Enabled,
        helper_text: Some("位置按获准输出分别生效；默认下边。".into()),
        direction: Direction::Ltr,
    });
    if let Some(widget) = controls::bind(sdk, SdkKind::PanelEdge, edge_model, theme, reduced_motion)
    {
        root.append(&widget);
    }

    let thickness_selected = match preview.thickness {
        PanelThickness::Thin => "thin",
        PanelThickness::Standard => "standard",
        PanelThickness::Wide => "wide",
    };
    let thickness_model = ControlModel::SelectionList(SelectionList {
        control_id: ControlId::new("panel-thickness"),
        name: "面板厚度".into(),
        action_id: ActionId::new("panel-thickness"),
        options: vec![
            SelectionOption {
                value: "thin".into(),
                label: "细（44 逻辑像素）".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "standard".into(),
                label: "标准（48 逻辑像素）".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "wide".into(),
                label: "宽（64 逻辑像素）".into(),
                disabled_reason: None,
            },
        ],
        selected: Some(thickness_selected.into()),
        availability: SdkAvailability::Enabled,
        helper_text: Some(
            "细 44、标准 48、宽 64 逻辑像素（C-64；标准档取自 C-84）；预览条带按输出矩形与示意框同比缩放。".into(),
        ),
        direction: Direction::Ltr,
    });
    if let Some(widget) = controls::bind(
        sdk,
        SdkKind::PanelThickness,
        thickness_model,
        theme,
        reduced_motion,
    ) {
        root.append(&widget);
    }

    let scope_selected = match preview.scope {
        PanelScope::PerScreen => "per-screen",
        PanelScope::FollowPrimary => "follow-primary",
    };
    let scope_model = ControlModel::SelectionList(SelectionList {
        control_id: ControlId::new("panel-scope"),
        name: "显示范围".into(),
        action_id: ActionId::new("panel-scope"),
        options: vec![
            SelectionOption {
                value: "per-screen".into(),
                label: "每屏".into(),
                disabled_reason: None,
            },
            SelectionOption {
                value: "follow-primary".into(),
                label: "跟随主屏".into(),
                disabled_reason: None,
            },
        ],
        selected: Some(scope_selected.into()),
        availability: SdkAvailability::Enabled,
        helper_text: Some(
            "每屏在各获准且启用的输出显示；跟随主屏只在已确认主屏显示一个面板。".into(),
        ),
        direction: Direction::Ltr,
    });
    if let Some(widget) =
        controls::bind(sdk, SdkKind::PanelScope, scope_model, theme, reduced_motion)
    {
        root.append(&widget);
    }

    let auto_hide_model = Switch {
        control_id: ControlId::new("panel-auto-hide"),
        action_id: ActionId::new("panel-auto-hide"),
        label: "自动隐藏".into(),
        checked: preview.auto_hide,
        availability: SdkAvailability::Enabled,
        status: BusinessStatus::Idle,
        helper_text: Some(
            "指针离开且面板及弹层无焦点时收起；仍可经边缘指针或桌面「显示面板」键盘唤回。".into(),
        ),
        direction: Direction::Ltr,
    };
    if let Some(widget) = controls::bind_switch(
        sdk,
        SdkKind::PanelAutoHide,
        auto_hide_model,
        theme,
        reduced_motion,
        controls::switch_state_labels(app.controller.formatting()),
    ) {
        root.append(&widget);
    }

    let effective = elevated(6);
    effective.append(&section_title("当前已生效"));
    effective.append(&body(&format!(
        "生效偏好：{}",
        panel_preferences_summary(&active)
    )));
    if app.controller.panel_placements().is_empty() {
        effective.append(&secondary("当前没有已确认的面板呈现。"));
    }
    for placement in app.controller.panel_placements() {
        let name = output_name(&placement.output_id);
        let state_text = if placement.confirmed {
            "已应用"
        } else {
            "未应用"
        };
        effective.append(&body(&format!(
            "{name}：{state_text} · {} · {}（{} 逻辑像素）",
            panel_edge_label(placement.edge),
            panel_thickness_label(placement.thickness),
            placement.thickness_px as i32
        )));
        if let Some(reason) = &placement.rejection_reason {
            effective.append(&secondary(&format!("{name} 未应用原因：{reason}")));
        }
        if placement.confirmed {
            if placement.placeholder_confirmed {
                effective.append(&secondary(&format!("{name}：面板占位已确认。")));
            } else {
                effective.append(&secondary(&format!(
                    "{name}：占位未确认（{}），窗口不据此避让。",
                    placement
                        .placeholder_reason
                        .clone()
                        .unwrap_or_else(|| "未获确认".into())
                )));
            }
        }
    }
    root.append(&effective);

    let can_apply = app.controller.can_act();
    let apply_unavailable = if can_apply {
        None
    } else {
        Some(
            app.controller
                .blocked_reason()
                .unwrap_or("当前不能应用面板设置")
                .to_string(),
        )
    };
    let initiating = app
        .controller
        .panel_placements()
        .iter()
        .find(|placement| placement.confirmed)
        .map(|placement| placement.output_id.clone())
        .or_else(|| outputs.first().map(|output| output.id.clone()));
    let apply_row = horizontal(8);
    let initiating_for_login = initiating.clone();
    apply_row.append(&button(
        state,
        "仅此登录应用",
        "仅此登录应用面板设置",
        "按当前预览向各获准输出提交面板呈现；只报告确认的输出",
        "panel-apply-login",
        &["action-button"],
        can_apply,
        apply_unavailable.as_deref(),
        move |app| {
            app.local_error = None;
            if let Err(reason) = app
                .controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, initiating_for_login.as_ref())
            {
                if app.controller.panel_apply_error().is_none() {
                    app.local_error = Some(reason);
                }
            }
        },
    ));
    apply_row.append(&button(
        state,
        "以后登录的默认",
        "保存为以后登录的默认面板设置",
        "保存默认值不改当前呈现，只报以后登录生效",
        "panel-apply-default",
        &["plain-button"],
        can_apply,
        apply_unavailable.as_deref(),
        move |app| {
            app.local_error = None;
            if let Err(reason) = app
                .controller
                .apply_panel_settings(PanelApplyScope::DefaultForFutureLogins, None)
            {
                if app.controller.panel_apply_error().is_none() {
                    app.local_error = Some(reason);
                }
            }
        },
    ));
    root.append(&apply_row);
    if let Some(message_text) = app.controller.panel_apply_message() {
        let css = if message_text.contains("部分") {
            "warning"
        } else {
            "success"
        };
        root.append(&message(message_text, css));
    }
    if let Some(error) = app.controller.panel_apply_error() {
        root.append(&message(error, "error"));
    }
    if !app.controller.panel_apply_results().is_empty() {
        let results = elevated(4);
        results.append(&section_title("应用结果"));
        for result in app.controller.panel_apply_results() {
            let state_text = if result.applied {
                "已应用"
            } else {
                "未应用"
            };
            results.append(&body(&format!("{}：{}", result.output_name, state_text)));
            if let Some(reason) = &result.reason {
                results.append(&secondary(&format!("原因：{reason}")));
            }
            if result.applied && !result.placeholder_confirmed {
                results.append(&secondary("面板占位未获确认，窗口不会按此占位避让。"));
            }
        }
        root.append(&results);
    }
    root.append(&secondary(
        "部分输出失败时保留已确认的输出与生效值；拒绝或修订冲突时保留生效值并说明原因。",
    ));
    root
}

fn build_session_menu(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(8);
    root.append(&secondary(
        "会话动作由系统负责执行；Shell 只提交请求，不包含席位身份。",
    ));
    let actions = app.controller.session_actions().to_vec();
    if actions.is_empty() {
        root.append(&message("当前没有可用的会话动作。", "info"));
        return root;
    }
    for action in actions {
        let label_text = action.label.clone();
        let kind = action.kind.clone();
        let available = action.available;
        let disabled_reason = if available {
            None
        } else {
            Some(
                action
                    .unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "系统未开放此会话动作".into()),
            )
        };
        let row = horizontal(10);
        row.add_css_class("list-row");
        row.set_hexpand(true);
        row.append(&icons::icon_widget(
            if label_text.contains("退") {
                Icon::Power
            } else {
                Icon::User
            },
            20,
            palette.text,
        ));
        let text = vertical(1);
        text.set_hexpand(true);
        text.append(&label(&label_text, &["row-title"], false));
        text.append(&secondary("由系统负责执行"));
        row.append(&text);
        let action_button = button(
            state,
            &label_text,
            &format!("{label_text}（会话动作）"),
            "向系统提交会话动作请求",
            &format!("session-{:?}", kind),
            &["plain-button"],
            available,
            disabled_reason.as_deref(),
            move |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.run_session_action(kind.clone()) {
                    if app.controller.overlay().is_some() {
                        app.local_error = Some(reason);
                    }
                }
            },
        );
        action_button.set_valign(Align::Center);
        row.append(&action_button);
        root.append(&row);
        if let Some(reason) = disabled_reason {
            root.append(&secondary(&format!("不可用：{reason}")));
        }
    }
    root
}

fn build_calendar(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(8);
    let Some(formatting) = app.controller.formatting() else {
        root.append(&message("正在读取本登录的时区与日历格式。", "info"));
        return root;
    };
    let now = app.controller.now();
    let month = format::calendar_for_month(app.calendar_year, app.calendar_month, now, formatting);
    let (prev_year, prev_month) = format::previous_month(app.calendar_year, app.calendar_month);
    let (next_year, next_month) = format::next_month(app.calendar_year, app.calendar_month);
    let header = horizontal(8);
    let month_title = label(&month.title, &["calendar-title"], false);
    month_title.set_hexpand(true);
    header.append(&month_title);
    header.append(&label(&month.time_zone_label, &["secondary"], false));
    let prev = Button::with_label("‹");
    prev.set_size_request(32, 32);
    wire_button(
        state,
        &prev,
        "上一月",
        "查看上一个月的日历",
        "calendar-prev",
        &["pin-button"],
        true,
        None,
        move |app| {
            app.calendar_year = prev_year;
            app.calendar_month = prev_month;
        },
    );
    header.append(&prev);
    let next = Button::with_label("›");
    next.set_size_request(32, 32);
    wire_button(
        state,
        &next,
        "下一月",
        "查看下一个月的日历",
        "calendar-next",
        &["pin-button"],
        true,
        None,
        move |app| {
            app.calendar_year = next_year;
            app.calendar_month = next_month;
        },
    );
    header.append(&next);
    root.append(&header);
    root.append(&secondary(&format!(
        "显示时区：{}（{}）",
        month.time_zone_label, formatting.time_zone
    )));
    let grid = Grid::new();
    grid.set_column_spacing(8);
    grid.set_row_spacing(6);
    grid.set_column_homogeneous(true);
    grid.set_halign(Align::Fill);
    for (col, weekday) in month.weekday_labels.iter().enumerate() {
        let heading = label(weekday, &["calendar-weekday"], false);
        heading.set_halign(Align::Center);
        set_a11y(&heading, weekday, "星期列标题");
        grid.attach(&heading, col as i32, 0, 1, 1);
    }
    for (index, cell) in month.cells.iter().enumerate() {
        if let Some(day) = cell {
            let row = 1 + (index / 7) as i32;
            let col = (index % 7) as i32;
            let is_today = month.today == Some(*day);
            let text = day.to_string();
            let day_label = label(
                &text,
                if is_today {
                    &["calendar-today"]
                } else {
                    &["calendar-day"]
                },
                false,
            );
            day_label.set_halign(Align::Center);
            day_label.set_yalign(0.5);
            day_label.set_xalign(0.5);
            day_label.set_hexpand(true);
            let accessible = if is_today {
                format!("{}年{}月{}日，今天", month.year, month.month, day)
            } else {
                format!("{}年{}月{}日", month.year, month.month, day)
            };
            set_a11y(&day_label, &accessible, "");
            grid.attach(&day_label, col, row, 1, 1);
        }
    }
    root.append(&grid);
    root.append(&secondary(
        "日历按本登录显示时区格式化；切换月份只改变查看范围，不更改系统时间。",
    ));
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_and_media_keys_are_stable() {
        assert_eq!(audio_direction_key(AudioDirection::Output), "output");
        assert_eq!(audio_direction_key(AudioDirection::Input), "input");
        assert_eq!(audio_scope_key(AudioScope::Login), "login");
        assert_eq!(audio_scope_key(AudioScope::Shared), "shared");

        let output_login = audio_option_value(
            AudioDirection::Output,
            AudioScope::Login,
            &AudioDeviceId::from("speakers"),
        );
        let output_shared = audio_option_value(
            AudioDirection::Output,
            AudioScope::Shared,
            &AudioDeviceId::from("speakers"),
        );
        let input_login = audio_option_value(
            AudioDirection::Input,
            AudioScope::Login,
            &AudioDeviceId::from("speakers"),
        );
        assert_ne!(output_login, output_shared);
        assert_ne!(output_login, input_login);
        assert_ne!(output_shared, input_login);

        assert_eq!(media_action_key(MediaAction::Play), "play");
        assert_eq!(media_action_key(MediaAction::Pause), "pause");
        assert_eq!(media_action_key(MediaAction::Next), "next");
        assert_eq!(media_action_key(MediaAction::Previous), "previous");
    }

    #[test]
    fn panel_labels_and_summary_reflect_current_preferences() {
        assert_eq!(panel_edge_label(PanelEdge::Top), "上边");
        assert_eq!(panel_edge_label(PanelEdge::Bottom), "下边");
        assert_eq!(panel_edge_label(PanelEdge::Left), "左边");
        assert_eq!(panel_edge_label(PanelEdge::Right), "右边");
        assert_eq!(panel_thickness_label(PanelThickness::Thin), "细");
        assert_eq!(panel_thickness_label(PanelThickness::Standard), "标准");
        assert_eq!(panel_thickness_label(PanelThickness::Wide), "宽");
        assert_eq!(panel_scope_label(PanelScope::PerScreen), "每屏");
        assert_eq!(panel_scope_label(PanelScope::FollowPrimary), "跟随主屏");

        let defaults = PanelPreferences::default();
        assert_eq!(
            panel_preferences_summary(&defaults),
            "下边 · 标准 · 每屏 · 常驻"
        );
        let preview = PanelPreferences {
            edge: PanelEdge::Left,
            thickness: PanelThickness::Thin,
            auto_hide: true,
            scope: PanelScope::FollowPrimary,
        };
        assert_eq!(
            panel_preferences_summary(&preview),
            "左边 · 细 · 跟随主屏 · 自动隐藏"
        );
    }

    #[test]
    fn desktop_actions_have_distinct_focus_names_and_descriptions() {
        let actions = [
            DesktopMenuAction::OpenFiles,
            DesktopMenuAction::NewFile,
            DesktopMenuAction::NewFolder,
            DesktopMenuAction::Paste,
            DesktopMenuAction::SortName,
            DesktopMenuAction::SortModified,
            DesktopMenuAction::EmptyTrash,
            DesktopMenuAction::WallpaperSettings,
            DesktopMenuAction::DisplaySettings,
            DesktopMenuAction::PanelSettings,
        ];
        let mut names = std::collections::HashSet::new();
        for action in actions {
            let name = desktop_action_focus_name(action);
            assert!(!name.is_empty());
            assert!(
                names.insert(name),
                "duplicate desktop action focus name: {name}"
            );
            assert!(!desktop_action_description(action).is_empty());
        }
    }
}
