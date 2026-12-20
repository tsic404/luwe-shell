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
use luwe_shell_core::contrast;
use luwe_shell_core::format::{self, FormattedClock};
use luwe_shell_core::ids::AppId;
use luwe_shell_core::model::{DisplayPreferences, PanelEdge, SharingMode, ThemeMode};
use luwe_shell_core::panel::{self, TaskGroup};
use luwe_shell_core::quick;
use luwe_shell_core::shell::{FocusRequest, FocusSource, Overlay as ShellOverlay, ShellController};

use crate::config::{Scenario, UiConfig};
use crate::demo;
use crate::icons::{self, Icon};
use crate::theme;
use crate::wallpaper;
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
    pub capture_outcome: Rc<RefCell<Option<String>>>,
    pub started_at: Instant,
    pub base_now: chrono::DateTime<chrono::Utc>,
    pub content: Option<GtkBox>,
    pub presented_overlay: Option<ShellOverlay>,
    pub has_rendered: bool,
    overlay_motion: Rc<RefCell<OverlayMotion>>,
}

#[derive(Default)]
struct OverlayMotion {
    generation: u64,
    fade_in_started: Option<Instant>,
    fade_out: Option<OutgoingFade>,
}

struct OutgoingFade {
    content: GtkBox,
    started: Instant,
}

pub fn run() -> Result<(), String> {
    if std::env::args().any(|arg| arg == "--build-sha") {
        println!("{}", env!("LUWE_SHELL_BUILD_SHA"));
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--source-digest") {
        println!("{}", env!("LUWE_SHELL_SOURCE_DIGEST"));
        return Ok(());
    }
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
    let capture_outcome = Rc::new(RefCell::new(None));
    let activate_outcome = Rc::clone(&capture_outcome);
    application.connect_activate(move |application| {
        if let Err(error) = build_window(application, &activate_config, &activate_outcome) {
            eprintln!("luwe-shell: {error}");
            application.quit();
        }
    });
    application.run_with_args(&["luwe-shell"]);
    if let Some(error) = capture_outcome.borrow_mut().take() {
        return Err(error);
    }
    Ok(())
}

fn build_window(
    application: &Application,
    config: &Rc<UiConfig>,
    capture_outcome: &Rc<RefCell<Option<String>>>,
) -> Result<(), String> {
    let mut controller = ShellController::new();
    let (snapshot_theme, recovery) = demo::configure(&mut controller, config.scenario);
    let effective_theme = config.theme_override.unwrap_or(snapshot_theme);
    if config.theme_override.is_some() || config.language.is_some() {
        if let Some(snapshot) = controller.snapshot().cloned() {
            let mut snapshot = snapshot;
            if let Some(theme_override) = config.theme_override {
                snapshot.display.theme = theme_override;
            }
            if let Some(language) = &config.language {
                snapshot.formatting.language_preferences = vec![language.clone()];
            }
            controller.apply_snapshot(snapshot);
        }
    }

    let display = gdk::Display::default().ok_or_else(|| "没有可用的显示连接".to_string())?;
    let mut display_prefs = controller
        .display()
        .cloned()
        .unwrap_or_else(DisplayPreferences::default);
    display_prefs.theme = effective_theme;
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_interface_color_scheme(match effective_theme {
            ThemeMode::Light => gtk4::InterfaceColorScheme::Light,
            ThemeMode::Dark | ThemeMode::HighContrast => gtk4::InterfaceColorScheme::Dark,
        });
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&theme::stylesheet(&display_prefs));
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
        capture_outcome: Rc::clone(capture_outcome),
        started_at: Instant::now(),
        base_now,
        content: None,
        presented_overlay: None,
        has_rendered: false,
        overlay_motion: Rc::new(RefCell::new(OverlayMotion::default())),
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
        let previous_overlay = app.presented_overlay.clone();
        let next_overlay = app.controller.overlay().cloned();
        let reduced_motion = app.config.reduced_motion || app.root.has_css_class("reduced-motion");
        let first_render = !app.has_rendered;
        let revoked = app.controller.blocked_reason().is_some();
        let overlay_changed = previous_overlay != next_overlay;
        let fade_in = !first_render
            && !reduced_motion
            && !revoked
            && overlay_changed
            && next_overlay.is_some();
        let fade_out = !first_render
            && !reduced_motion
            && !revoked
            && overlay_changed
            && previous_overlay.is_some();
        let immediate = first_render || reduced_motion || revoked;
        let start_fade_in = !immediate && overlay_changed && fade_in;
        let start_fade_out = !immediate && overlay_changed && fade_out;
        let old_content = app.content.take();
        if let Some(old) = &old_content {
            old.unparent();
        }
        let overlay_motion = Rc::clone(&app.overlay_motion);
        {
            let mut motion = overlay_motion.borrow_mut();
            motion.generation += 1;
            if immediate {
                if let Some(previous) = motion.fade_out.take() {
                    previous.content.unparent();
                }
                motion.fade_in_started = None;
            } else if overlay_changed {
                if let Some(previous) = motion.fade_out.take() {
                    previous.content.unparent();
                }
                motion.fade_in_started = None;
                if fade_out {
                    if let Some(old) = old_content {
                        old.set_widget_name("transition-out");
                        old.set_sensitive(false);
                        motion.fade_out = Some(OutgoingFade {
                            content: old,
                            started: Instant::now(),
                        });
                    } else {
                        motion.fade_out = None;
                    }
                } else {
                    motion.fade_out = None;
                }
            } else {
                let fade_out_done = motion.fade_out.as_ref().is_some_and(|fade| {
                    fade.started.elapsed().as_millis() as f64 >= theme::OVERLAY_FADE_OUT_MS as f64
                });
                if fade_out_done {
                    if let Some(previous) = motion.fade_out.take() {
                        previous.content.unparent();
                    }
                }
                let fade_in_done = motion.fade_in_started.is_some_and(|started| {
                    started.elapsed().as_millis() as f64 >= theme::OVERLAY_FADE_IN_MS as f64
                        || next_overlay.is_none()
                });
                if fade_in_done {
                    motion.fade_in_started = None;
                }
            }
        }
        let mut sdk = Vec::new();
        let mut grid_columns = 1usize;
        let content = {
            let app_ref: &AppState = &app;
            build_root(app_ref, state, &mut sdk, &mut grid_columns)
        };
        {
            let mut motion = overlay_motion.borrow_mut();
            if start_fade_in {
                motion.fade_in_started = Some(Instant::now());
            }
            if start_fade_out {
                if let Some(fade) = motion.fade_out.as_mut() {
                    fade.started = Instant::now();
                }
            }
        }
        let generation = overlay_motion.borrow().generation;
        let (fade_in_started, outgoing) = {
            let motion = overlay_motion.borrow();
            (
                motion.fade_in_started,
                motion
                    .fade_out
                    .as_ref()
                    .map(|fade| (fade.content.clone(), fade.started)),
            )
        };
        let outgoing_attached = outgoing.and_then(|(content, started)| {
            let progress = (started.elapsed().as_millis() as f64
                / theme::OVERLAY_FADE_OUT_MS as f64)
                .clamp(0.0, 1.0);
            if content.parent().is_some() {
                content.unparent();
            }
            if progress >= 1.0 {
                overlay_motion.borrow_mut().fade_out = None;
                None
            } else {
                content.set_opacity(1.0 - progress);
                Some((content, started))
            }
        });
        let fade_targets = widgets_with_class(content.upcast_ref(), "overlay-fade");
        let fade_in_start = fade_in_started.filter(|started| {
            (started.elapsed().as_millis() as f64) < theme::OVERLAY_FADE_IN_MS as f64
        });
        if fade_in_started.is_some() && fade_in_start.is_none() {
            overlay_motion.borrow_mut().fade_in_started = None;
        }
        let fade_in_opacity = fade_in_start
            .map(|started| {
                (started.elapsed().as_millis() as f64 / theme::OVERLAY_FADE_IN_MS as f64)
                    .clamp(0.0, 1.0)
            })
            .unwrap_or(1.0);
        for target in &fade_targets {
            target.set_opacity(fade_in_opacity);
        }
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
        let stage = Overlay::new();
        stage.set_hexpand(true);
        stage.set_vexpand(true);
        stage.set_child(Some(&content));
        if let Some((outgoing_content, _)) = &outgoing_attached {
            stage.add_overlay(outgoing_content);
        }
        if let Some((outgoing_content, started)) = &outgoing_attached {
            let outgoing_for_tick = outgoing_content.clone();
            let started = *started;
            let stage_for_done = stage.clone();
            let motion_for_tick = Rc::clone(&overlay_motion);
            let generation_for_tick = generation;
            glib::timeout_add_local(Duration::from_millis(8), move || {
                let current_generation = { motion_for_tick.borrow().generation };
                if current_generation != generation_for_tick {
                    return glib::ControlFlow::Break;
                }
                let elapsed = started.elapsed().as_millis() as f64;
                let progress = (elapsed / theme::OVERLAY_FADE_OUT_MS as f64).clamp(0.0, 1.0);
                outgoing_for_tick.set_opacity(1.0 - progress);
                if progress >= 1.0 {
                    if outgoing_for_tick.parent().is_some() {
                        stage_for_done.remove_overlay(&outgoing_for_tick);
                    }
                    let mut motion = motion_for_tick.borrow_mut();
                    if motion.generation == generation_for_tick {
                        motion.fade_out = None;
                    }
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
        if let Some(started) = fade_in_start {
            let targets = fade_targets.clone();
            let motion_for_tick = Rc::clone(&overlay_motion);
            let generation_for_tick = generation;
            glib::timeout_add_local(Duration::from_millis(8), move || {
                let current_generation = { motion_for_tick.borrow().generation };
                if current_generation != generation_for_tick {
                    return glib::ControlFlow::Break;
                }
                let elapsed = started.elapsed().as_millis() as f64;
                let progress = (elapsed / theme::OVERLAY_FADE_IN_MS as f64).clamp(0.0, 1.0);
                for target in &targets {
                    target.set_opacity(progress);
                }
                if progress >= 1.0 {
                    let mut motion = motion_for_tick.borrow_mut();
                    if motion.generation == generation_for_tick {
                        motion.fade_in_started = None;
                    }
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
        app.root.append(&stage);
        app.content = Some(content);
        app.presented_overlay = next_overlay;
        app.has_rendered = true;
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

fn widgets_with_class(root: &Widget, class: &str) -> Vec<Widget> {
    fn collect(widget: &Widget, class: &str, out: &mut Vec<Widget>) {
        if widget.has_css_class(class) {
            out.push(widget.clone());
        }
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            collect(&candidate, class, out);
            child = candidate.next_sibling();
        }
    }
    let mut out = Vec::new();
    collect(root, class, &mut out);
    out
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
    let language = app
        .config
        .language
        .as_deref()
        .map(|tag| format!(" · {tag}"))
        .unwrap_or_default();
    let text = if compact {
        format!(
            "LUWE · {} · {}×{} · {}{} · {}",
            app.scenario.name(),
            app.config.width,
            app.config.height,
            theme_name,
            language,
            app.config.head_sha
        )
    } else {
        format!(
            "LUWE Shell · {} · {}×{} · {}{} · head {}",
            app.scenario.name(),
            app.config.width,
            app.config.height,
            theme_name,
            language,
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
    let palette = contrast::palette(app.theme);
    let stack = GtkBox::new(Orientation::Vertical, 8);
    stack.set_halign(Align::Center);
    stack.set_valign(Align::Start);
    stack.set_margin_top(8);
    stack.set_margin_bottom(4);
    let banner_width = (app.config.width - 32).clamp(260, 416);
    let toast_width = (app.config.width - 32).clamp(220, 248);
    if let Some(error) = &app.local_error {
        let label = message(error, "error");
        label.set_accessible_role(AccessibleRole::Alert);
        label.set_width_request(banner_width);
        label.set_halign(Align::Center);
        stack.append(&label);
    }
    for record in banners {
        let banner = GtkBox::new(Orientation::Vertical, 4);
        banner.add_css_class("banner");
        banner.set_width_request(banner_width);
        banner.set_halign(Align::Center);
        banner.set_accessible_role(AccessibleRole::Group);
        banner.update_property(&[
            Property::Label(&format!(
                "通知横幅，{}，{}",
                record.app_name, record.summary
            )),
            Property::Description(&record.body),
        ]);
        let header = horizontal(8);
        header.append(&app_icon_widget(
            app,
            &record.sender.desktop_id,
            &record.app_name,
            22,
            palette.text,
        ));
        let time_text = formatted_clock(app.controller.now(), app.controller.formatting())
            .map(|clock| clock.time)
            .unwrap_or_else(|| record.updated_at.format("%H:%M").to_string());
        let source = label(
            &format!("{} · {}", record.app_name, time_text),
            &["row-meta"],
            false,
        );
        source.set_valign(Align::Center);
        header.append(&source);
        header.append(&spacer());
        let id = record.id;
        header.append(&button(
            state,
            "收起",
            &format!("收起 {} 的通知横幅", record.app_name),
            "只收起横幅，不标已读也不清除通知",
            &format!("banner-dismiss:{id}"),
            &["pin-button"],
            true,
            None,
            move |app| {
                app.controller.dismiss_banner(id);
            },
        ));
        banner.append(&header);
        banner.append(&label(&record.summary, &["banner-title"], true));
        banner.append(&label(&record.body, &["row-meta"], true));
        let actions = record.valid_actions();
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
        if !record.read {
            let id = record.id;
            row.append(&button(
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
        let id = record.id;
        row.append(&button(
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
        banner.append(&row);
        stack.append(&banner);
    }
    for toast in toasts {
        let toast_box = horizontal(10);
        toast_box.add_css_class("toast");
        toast_box.set_width_request(toast_width);
        toast_box.set_halign(Align::Center);
        toast_box.set_valign(Align::Center);
        toast_box.append(&icons::icon_widget(Icon::Check, 18, palette.success_text));
        let toast_label = label(&toast.text, &["toast-text"], true);
        toast_label.set_valign(Align::Center);
        toast_label.set_accessible_role(AccessibleRole::Status);
        toast_label.update_property(&[Property::Label(&format!("即时提示：{}", toast.text))]);
        toast_box.append(&toast_label);
        stack.append(&toast_box);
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
        scrim.add_css_class("overlay-fade");
        scrim.set_hexpand(true);
        scrim.set_vexpand(true);
        overlay.add_overlay(&scrim);
        let card = build_overlay_card(app, state, &shell_overlay, sdk, grid_columns);
        card.add_css_class("overlay-fade");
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

fn canonical_desktop_id(app_id: &str) -> &str {
    app_id
        .strip_suffix(".desktop")
        .filter(|base| !base.is_empty())
        .unwrap_or(app_id)
}

fn matching_app_icon<'a>(
    apps: &'a [luwe_shell_core::model::AppEntry],
    app_id: &str,
) -> Option<&'a str> {
    if let Some(entry) = apps.iter().find(|entry| entry.app_id.as_str() == app_id) {
        return entry.icon_name.as_deref();
    }
    let mut folded_full = apps
        .iter()
        .filter(|entry| entry.app_id.as_str().eq_ignore_ascii_case(app_id));
    if let Some(entry) = folded_full.next() {
        return if folded_full.next().is_none() {
            entry.icon_name.as_deref()
        } else {
            None
        };
    }
    let wanted = canonical_desktop_id(app_id);
    let mut exact_alias = apps
        .iter()
        .filter(|entry| canonical_desktop_id(entry.app_id.as_str()) == wanted);
    if let Some(entry) = exact_alias.next() {
        return if exact_alias.next().is_none() {
            entry.icon_name.as_deref()
        } else {
            None
        };
    }
    let mut folded_alias = apps
        .iter()
        .filter(|entry| canonical_desktop_id(entry.app_id.as_str()).eq_ignore_ascii_case(wanted));
    match (folded_alias.next(), folded_alias.next()) {
        (Some(entry), None) => entry.icon_name.as_deref(),
        _ => None,
    }
}

pub(crate) fn app_icon_widget(
    app: &AppState,
    app_id: &str,
    app_name: &str,
    size: i32,
    color: contrast::Rgb,
) -> Widget {
    let icon_name = app
        .controller
        .launcher_view()
        .and_then(|view| matching_app_icon(&view.apps, app_id));
    icons::app_icon_widget(app_id, app_name, icon_name, size, color)
}

fn build_panel_horizontal(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    edge: PanelEdge,
    thickness: f64,
) -> GtkBox {
    let panel = GtkBox::new(Orientation::Vertical, 0);
    panel.set_widget_name("panel");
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
    let capsule_y = ((thickness - 34.0) / 2.0).max(0.0);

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
        94.0
    } else {
        40.0
    };
    let launch = build_launch_button(app, state, layout.launch_text_visible, launch_width);
    launch.set_size_request(launch_width as i32, 40);
    fixed.put(&launch, 8.0, y);

    let workspace_x = 8.0 + launch_width + panel::GROUP_INWARD_GAP;
    let workspace_width = (layout.left_width - launch_width - panel::GROUP_INWARD_GAP).max(24.0);
    let workspace =
        build_workspace_button(app, state, layout.workspace_name_visible, workspace_width);
    workspace.set_size_request(workspace_width as i32, 34);
    fixed.put(&workspace, workspace_x, capsule_y);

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
    let compact = !layout.clock_date_visible;
    let bell_width = 40.0;
    let clock_width = if layout.clock_date_visible {
        76.0
    } else {
        56.0
    };
    let quick_width = if compact { 40.0 } else { 70.0 };
    let gap_clock = if compact { 8.0 } else { 12.0 };
    let gap_quick = if compact { 0.0 } else { 16.0 };

    cursor -= bell_width;
    let bell = build_bell_button(app, state);
    bell.set_size_request(40, 40);
    fixed.put(&bell, right_x + cursor, y);

    cursor -= gap_clock + clock_width;
    let clock = build_clock_button(app, state, layout.clock_date_visible);
    clock.set_size_request(clock_width as i32, 40);
    fixed.put(&clock, right_x + cursor, y);

    cursor -= gap_quick + quick_width;
    let quick = build_quick_button(app, state, quick_width);
    quick.set_size_request(quick_width as i32, 40);
    fixed.put(&quick, right_x + cursor, y);

    if let Some(summary) = app.controller.sharing_summary() {
        cursor -= 8.0 + 40.0;
        let icon = match summary.icon {
            quick::SharingIcon::CoControl => Icon::ShareControl,
            quick::SharingIcon::ViewOnly => Icon::ShareWatch,
            quick::SharingIcon::PendingStop => Icon::SharePending,
            quick::SharingIcon::Multiple => Icon::ShareMixed,
        };
        let description = summary.description();
        let palette = contrast::palette(app.theme);
        let share_color = if summary.icon == quick::SharingIcon::CoControl {
            palette.accent
        } else {
            palette.panel_icon
        };
        let share = icon_panel_button(
            state,
            icon,
            20,
            share_color,
            "共享状态",
            &description,
            "panel-share",
            if summary.icon == quick::SharingIcon::CoControl {
                &["panel-button", "panel-button-active"]
            } else {
                &["panel-button"]
            },
            |app| {
                app.local_error = None;
                app.controller
                    .open_sharing_details(FocusSource::PanelSharing);
            },
        );
        share.set_size_request(40, 40);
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
    panel.set_widget_name("panel");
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
    let quick = build_quick_button(app, state, 40.0);
    quick.set_size_request(button_width, 40);
    panel.append(&quick);
    let clock = build_clock_button(app, state, false);
    clock.set_size_request(button_width, 40);
    panel.append(&clock);
    let bell = build_bell_button(app, state);
    bell.set_size_request(button_width, 40);
    panel.append(&bell);
    panel
}

#[allow(clippy::too_many_arguments)]
fn icon_panel_button<F>(
    state: &Rc<RefCell<AppState>>,
    icon: Icon,
    size: i32,
    color: contrast::Rgb,
    a11y_label: &str,
    description: &str,
    focus_name: &str,
    css: &[&str],
    on_click: F,
) -> Button
where
    F: Fn(&mut AppState) + 'static,
{
    let widget = Button::new();
    widget.set_child(Some(&icons::icon_widget(icon, size, color)));
    wire_button(
        state,
        &widget,
        a11y_label,
        description,
        focus_name,
        css,
        true,
        None,
        on_click,
    );
    widget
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
    let palette = contrast::palette(app.theme);
    let content = horizontal(6);
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    content.append(&icons::icon_widget(Icon::Brand, 24, palette.panel_icon));
    if show_text {
        content.append(&label("启动", &["panel-text"], false));
        if hotkey_problem.is_some() {
            content.append(&icons::icon_widget(Icon::Warn, 14, palette.accent));
        }
    }
    let widget = Button::new();
    if let Some(reason) = hotkey_problem.as_ref().filter(|_| !show_text) {
        let overlay = Overlay::new();
        overlay.set_child(Some(&content));
        let alert = badge("!");
        alert.set_halign(Align::End);
        alert.set_valign(Align::Start);
        overlay.add_overlay(&alert);
        widget.set_child(Some(&overlay));
        widget.set_tooltip_text(Some(&format!("快捷键不可用：{reason}")));
    } else {
        widget.set_child(Some(&content));
    }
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
    let _ = width;
    widget
}

fn build_workspace_button(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    show_name: bool,
    width: f64,
) -> Button {
    let layout = app.controller.layout();
    let workspaces: Vec<_> = layout
        .map(|layout| layout.workspaces.clone())
        .unwrap_or_default();
    let active_index = workspaces
        .iter()
        .position(|workspace| workspace.active)
        .or(layout.and_then(|layout| {
            layout
                .current_workspace
                .as_ref()
                .and_then(|id| workspaces.iter().position(|workspace| &workspace.id == id))
        }));
    let name = active_index
        .and_then(|index| workspaces.get(index))
        .map(|workspace| workspace.name.clone())
        .unwrap_or_else(|| "工作区".into());
    let markers_text = workspaces
        .iter()
        .map(|workspace| workspace.short_marker.as_str())
        .collect::<Vec<_>>()
        .join(" ");

    let name_visible = show_name && width >= 78.0;
    let compact = !name_visible;
    let row = horizontal(6);
    row.set_halign(Align::Center);
    row.set_valign(Align::Center);
    let (margin_start, margin_end) = if compact { (6, 6) } else { (13, 13) };
    row.set_margin_start(margin_start);
    row.set_margin_end(margin_end);
    let max_dots = if width < 48.0 {
        0
    } else if compact {
        1
    } else {
        2
    };
    let mut dots = 0usize;
    if workspaces.is_empty() {
        let pill = GtkBox::new(Orientation::Horizontal, 0);
        pill.add_css_class("ws-marker-pill");
        pill.set_size_request(24, 6);
        row.append(&pill);
    } else {
        for (index, _) in workspaces.iter().enumerate() {
            let marker = GtkBox::new(Orientation::Horizontal, 0);
            marker.set_valign(Align::Center);
            if Some(index) == active_index {
                marker.add_css_class("ws-marker-pill");
                marker.set_size_request(24, 6);
                row.append(&marker);
            } else if dots < max_dots {
                marker.add_css_class("ws-marker-dot");
                marker.set_size_request(6, 6);
                row.append(&marker);
                dots += 1;
            }
        }
    }
    if name_visible {
        let name_label = label(&name, &["workspace-name"], false);
        name_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        name_label.set_max_width_chars(8);
        name_label.set_margin_start(6);
        row.append(&name_label);
    }
    let widget = Button::new();
    widget.set_child(Some(&row));
    widget.set_halign(Align::Center);
    let a11y = format!("工作区，当前{name}");
    let description = if markers_text.is_empty() {
        "打开工作区概览".to_string()
    } else {
        format!("工作区标记：{markers_text}；打开工作区概览")
    };
    wire_button(
        state,
        &widget,
        &a11y,
        &description,
        "panel-workspace",
        &["panel-button", "workspace-capsule"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller
                .open_workspace_overview(FocusSource::PanelWorkspace);
        },
    );
    widget
}

fn build_quick_button(app: &AppState, state: &Rc<RefCell<AppState>>, width: f64) -> Button {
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
    let palette = contrast::palette(app.theme);
    let content = horizontal(8);
    content.set_halign(Align::Center);
    content.set_valign(Align::Center);
    if width < 60.0 {
        content.append(&icons::icon_widget(Icon::Wifi, 18, palette.panel_icon));
    } else {
        for icon in [Icon::Wifi, Icon::Sound, Icon::Battery] {
            content.append(&icons::icon_widget(icon, 18, palette.panel_icon));
        }
    }
    let widget = Button::new();
    widget.set_child(Some(&content));
    wire_button(
        state,
        &widget,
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
    content.set_valign(Align::Center);
    let time_label = label(&time, &["panel-clock-time"], false);
    time_label.set_halign(Align::Center);
    content.append(&time_label);
    if show_date && !date.is_empty() {
        let date_label = label(&date, &["panel-clock-date"], false);
        date_label.set_halign(Align::Center);
        content.append(&date_label);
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
    let palette = contrast::palette(app.theme);
    content.set_child(Some(&icons::icon_widget(
        Icon::Bell,
        20,
        palette.panel_icon,
    )));
    if unread > 0 {
        let badge = badge(&unread.to_string());
        badge.set_halign(Align::End);
        badge.set_valign(Align::Start);
        badge.set_margin_top(2);
        badge.set_margin_end(1);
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
    let palette = contrast::palette(app.theme);
    let content = Overlay::new();
    content.set_size_request(40, 40);
    let icon = app_icon_widget(
        app,
        group.app_id.as_str(),
        &group.app_name,
        20,
        palette.panel_icon,
    );
    icon.set_halign(Align::Center);
    icon.set_valign(Align::Center);
    content.set_child(Some(&icon));
    if windows.len() > 1 {
        let count = badge(&windows.len().to_string());
        count.set_halign(Align::End);
        count.set_valign(Align::Start);
        count.set_margin_top(1);
        count.set_margin_end(0);
        content.add_overlay(&count);
    } else if group
        .launch
        .as_ref()
        .is_some_and(|feedback| feedback.state.busy())
    {
        let busy = GtkBox::new(Orientation::Horizontal, 0);
        busy.add_css_class("unread-dot");
        busy.set_size_request(8, 8);
        busy.set_halign(Align::End);
        busy.set_valign(Align::Start);
        busy.set_margin_top(6);
        busy.set_margin_end(6);
        content.add_overlay(&busy);
    }
    if group.active {
        let underline = GtkBox::new(Orientation::Horizontal, 0);
        underline.add_css_class("underline-active");
        underline.set_halign(Align::Center);
        underline.set_valign(Align::End);
        underline.set_margin_bottom(1);
        underline.set_size_request(16, 3);
        content.add_overlay(&underline);
    } else if group.is_running() {
        let underline = GtkBox::new(Orientation::Horizontal, 0);
        underline.add_css_class("underline-running");
        underline.set_halign(Align::Center);
        underline.set_valign(Align::End);
        underline.set_margin_bottom(2);
        underline.set_size_request(8, 2);
        content.add_overlay(&underline);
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
    let mut classes = vec!["panel-button", "task-button"];
    if group.active {
        classes.push("task-button-active");
    }
    wire_button(
        state,
        &widget,
        &a11y,
        &description,
        &format!("task:{}", group.app_id),
        &classes,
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
    let desktop = GtkBox::new(Orientation::Vertical, 0);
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
    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    if wallpaper_readable {
        overlay.set_child(Some(&wallpaper::wallpaper_widget(app.theme)));
    }
    let columns = GtkBox::new(Orientation::Horizontal, 12);
    columns.set_hexpand(true);
    columns.set_vexpand(true);
    columns.set_margin_top(22);
    columns.set_margin_bottom(16);
    columns.set_margin_start(28);
    columns.set_margin_end(16);
    let left = GtkBox::new(Orientation::Vertical, 12);
    left.set_valign(Align::Start);
    let right = GtkBox::new(Orientation::Vertical, 8);
    right.set_valign(Align::Start);
    right.set_halign(Align::End);

    on_right_click(&desktop, state, |app| {
        app.local_error = None;
        app.controller.open_desktop_menu(FocusSource::Desktop);
    });

    let icons = GtkBox::new(Orientation::Vertical, 20);
    icons.append(&desktop_icon_button(
        state,
        app.theme,
        Icon::Files,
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
        app.theme,
        Icon::Trash,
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
            app.theme,
            Icon::Drive,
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
        let icon = match item.kind {
            luwe_shell_core::model::DesktopItemKind::Folder => Icon::Folder,
            luwe_shell_core::model::DesktopItemKind::File => Icon::Doc,
            luwe_shell_core::model::DesktopItemKind::Other => Icon::Generic,
        };
        let id = item.id.clone();
        let name = item.name.clone();
        icons.append(&desktop_icon_button(
            state,
            app.theme,
            icon,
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
    columns.append(&left);
    columns.append(&spacer());

    let menu = button(
        state,
        "桌面菜单",
        "桌面菜单",
        "打开桌面空白区菜单",
        "desktop-menu",
        &["desktop-menu-trigger"],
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
        card.set_width_request(260);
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
    overlay.add_overlay(&columns);
    desktop.append(&overlay);
    desktop
}

#[allow(clippy::too_many_arguments)]
fn desktop_icon_button<F>(
    state: &Rc<RefCell<AppState>>,
    theme: ThemeMode,
    icon: Icon,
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
    let icon_color = match theme {
        ThemeMode::Light | ThemeMode::Dark => contrast::Rgb::new(0x10, 0x1E, 0x37),
        ThemeMode::HighContrast => contrast::palette(theme).text,
    };
    content.append(&icons::icon_widget(icon, 38, icon_color));
    let name_label = label(name, &["desktop-icon-label"], true);
    name_label.set_halign(Align::Center);
    name_label.set_xalign(0.5);
    name_label.set_justify(gtk4::Justification::Center);
    name_label.set_max_width_chars(12);
    content.append(&name_label);
    let widget = Button::new();
    widget.set_child(Some(&content));
    widget.set_width_request(92);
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
    let desired_width = match overlay {
        ShellOverlay::DesktopMenu => 308,
        ShellOverlay::EmptyTrashConfirm => 380,
        ShellOverlay::DesktopNamePrompt { .. } => 340,
        ShellOverlay::Launcher(_) => 648,
        ShellOverlay::WorkspaceOverview => 586,
        ShellOverlay::WindowSwitcher { .. }
        | ShellOverlay::TaskGroup { .. }
        | ShellOverlay::TaskOverflow => 408,
        ShellOverlay::Notifications => 372,
        ShellOverlay::NotificationPrivacy => 408,
        ShellOverlay::QuickSettings => 408,
        ShellOverlay::AudioDevices => 408,
        ShellOverlay::SharingDetails => 408,
        ShellOverlay::PanelSettings => 516,
        ShellOverlay::SessionMenu => 340,
        ShellOverlay::Calendar => 376,
    };
    let width = desired_width.min((app.config.width - 32).max(260));
    card.set_width_request(width);

    let header = horizontal(10);
    let large_title = matches!(overlay, ShellOverlay::WorkspaceOverview);
    let title_label = label(
        &title_text,
        if large_title {
            &["overlay-title-large"]
        } else {
            &["overlay-title"]
        },
        false,
    );
    header.append(&title_label);
    match overlay {
        ShellOverlay::WorkspaceOverview => {
            header.append(&label("本席所有屏幕", &["overlay-subtitle"], false));
        }
        ShellOverlay::Notifications => {
            let unread = app.controller.unread_count();
            if unread > 0 {
                header.append(&label(
                    &format!("{unread} 条未读"),
                    &["overlay-unread"],
                    false,
                ));
            }
        }
        _ => {}
    }
    header.append(&spacer());
    let back_text = if matches!(overlay, ShellOverlay::QuickSettings) {
        "关闭"
    } else {
        "返回"
    };
    let back = button(
        state,
        back_text,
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
    card.append(&header);

    let max_height = (app.config.height - 130).max(160);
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
    if let Err(error) = capture(state) {
        *state.borrow().capture_outcome.borrow_mut() = Some(error);
    }
    let window = state.borrow().window.clone();
    if let Some(application) = window.application() {
        application.quit();
    } else {
        window.close();
    }
}

fn capture(state: &Rc<RefCell<AppState>>) -> Result<(), String> {
    let (root, window, dir, scenario, config_width, config_height) = {
        let mut app = state.borrow_mut();
        if app.captured {
            return Ok(());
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
        return Ok(());
    };
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create screenshot dir: {error}"))?;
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
    if width <= 0 || height <= 0 {
        return Err(format!("screenshot has invalid geometry {width}x{height}"));
    }
    let paintable = gtk4::WidgetPaintable::new(Some(&root));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, width as f64, height as f64);
    let node = snapshot
        .to_node()
        .ok_or_else(|| "screenshot snapshot has no render node".to_string())?;
    let renderer = window
        .renderer()
        .ok_or_else(|| "window has no renderer".to_string())?;
    let rect = gtk4::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&rect));
    let path = dir.join(format!("{scenario}.png"));
    if path.exists() {
        std::fs::remove_file(&path)
            .map_err(|error| format!("cannot replace screenshot {}: {error}", path.display()))?;
    }
    texture
        .save_to_png(&path)
        .map_err(|error| format!("cannot save screenshot {}: {error}", path.display()))?;
    println!("screenshot: {} ({width}x{height})", path.display());
    Ok(())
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
    use luwe_shell_core::intent::PanelApplyScope;
    use luwe_shell_core::model::{PanelPlaceholder, PanelPlacement, PanelThickness};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    static GTK_TEST_LOCK: Mutex<()> = Mutex::new(());
    static KEYBOARD_WINDOW_SEQUENCE: AtomicUsize = AtomicUsize::new(1);

    thread_local! {
        static ACTIVE_TEST_STYLE: RefCell<Option<gtk4::CssProvider>> = const { RefCell::new(None) };
    }

    fn install_test_stylesheet(display_prefs: &DisplayPreferences) {
        let display = gdk::Display::default().expect("GTK test display");
        if let Some(settings) = gtk4::Settings::default() {
            settings.set_gtk_interface_color_scheme(match display_prefs.theme {
                ThemeMode::Light => gtk4::InterfaceColorScheme::Light,
                ThemeMode::Dark | ThemeMode::HighContrast => gtk4::InterfaceColorScheme::Dark,
            });
        }
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&theme::stylesheet(display_prefs));
        ACTIVE_TEST_STYLE.with(|active| {
            if let Some(previous) = active.borrow_mut().take() {
                gtk4::style_context_remove_provider_for_display(&display, &previous);
            }
            gtk4::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *active.borrow_mut() = Some(provider);
        });
    }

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
        build_state_with_options(
            application,
            scenario,
            width,
            height,
            scenario == Scenario::ReducedMotion,
        )
    }

    fn build_state_with_options(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
    ) -> Rc<RefCell<AppState>> {
        build_state_with_theme(application, scenario, width, height, reduced_motion, None)
    }

    fn build_state_with_theme(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
        theme_override: Option<ThemeMode>,
    ) -> Rc<RefCell<AppState>> {
        build_state_with_appearance(
            application,
            scenario,
            width,
            height,
            reduced_motion,
            theme_override,
            None,
        )
    }

    fn build_state_with_appearance(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
        theme_override: Option<ThemeMode>,
        language: Option<&str>,
    ) -> Rc<RefCell<AppState>> {
        let config = UiConfig {
            scenario,
            width,
            height,
            theme_override,
            reduced_motion,
            language: language.map(str::to_string),
            screenshot_dir: None,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        };

        let mut controller = ShellController::new();
        let (snapshot_theme, _) = demo::configure(&mut controller, scenario);
        let effective_theme = theme_override.unwrap_or(snapshot_theme);
        if theme_override.is_some() || language.is_some() {
            if let Some(snapshot) = controller.snapshot().cloned() {
                let mut snapshot = snapshot;
                if let Some(theme) = theme_override {
                    snapshot.display.theme = theme;
                }
                if let Some(language) = language {
                    snapshot.formatting.language_preferences = vec![language.to_string()];
                }
                controller.apply_snapshot(snapshot);
            }
        }
        if scenario == Scenario::Recovery {
            demo::recover(&mut controller);
            controller.push_toast("已恢复当前状态", true);
        }
        let mut display_prefs = controller
            .display()
            .cloned()
            .unwrap_or_else(DisplayPreferences::default);
        display_prefs.theme = effective_theme;
        install_test_stylesheet(&display_prefs);

        let window = ApplicationWindow::builder()
            .application(application)
            .title("LUWE Shell test")
            .default_width(width)
            .default_height(height)
            .build();
        window.set_size_request(width, height);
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
            capture_outcome: Rc::new(RefCell::new(None)),
            started_at: Instant::now(),
            base_now,
            content: None,
            presented_overlay: None,
            has_rendered: false,
            overlay_motion: Rc::new(RefCell::new(OverlayMotion::default())),
        }));
        install_map_focus(&window, &state);
        window.present();
        refresh(&state);
        pump_events(10);
        state
    }

    fn test_application() -> Application {
        let application = Application::builder()
            .application_id("top.tsic.LuweShell.GeometryTest")
            .flags(gtk4::gio::ApplicationFlags::NON_UNIQUE)
            .build();
        application
            .register(None::<&gtk4::gio::Cancellable>)
            .expect("register GTK test application");
        application
    }

    fn widget_named(root: &Widget, name: &str) -> Option<Widget> {
        if root.widget_name() == name {
            return Some(root.clone());
        }
        let mut child = root.first_child();
        while let Some(candidate) = child {
            if let Some(found) = widget_named(&candidate, name) {
                return Some(found);
            }
            child = candidate.next_sibling();
        }
        None
    }

    fn widgets_named(root: &Widget, name: &str) -> Vec<Widget> {
        let mut found = Vec::new();
        collect_named(root, name, &mut found);
        found
    }

    fn label_texts(root: &Widget) -> Vec<String> {
        fn collect(root: &Widget, out: &mut Vec<String>) {
            if let Some(label) = root.downcast_ref::<Label>() {
                out.push(label.text().to_string());
            }
            let mut child = root.first_child();
            while let Some(candidate) = child {
                collect(&candidate, out);
                child = candidate.next_sibling();
            }
        }
        let mut out = Vec::new();
        collect(root, &mut out);
        out
    }

    fn collect_named(root: &Widget, name: &str, found: &mut Vec<Widget>) {
        if root.widget_name() == name {
            found.push(root.clone());
        }
        let mut child = root.first_child();
        while let Some(candidate) = child {
            collect_named(&candidate, name, found);
            child = candidate.next_sibling();
        }
    }

    fn widgets_with_class(root: &Widget, class: &str) -> Vec<Widget> {
        let mut found = Vec::new();
        collect_class(root, class, &mut found);
        found
    }

    fn collect_class(root: &Widget, class: &str, found: &mut Vec<Widget>) {
        if root.has_css_class(class) {
            found.push(root.clone());
        }
        let mut child = root.first_child();
        while let Some(candidate) = child {
            collect_class(&candidate, class, found);
            child = candidate.next_sibling();
        }
    }

    fn bounds_in(widget: &Widget, target: &Widget) -> (f64, f64, f64, f64) {
        let bounds = widget
            .compute_bounds(target)
            .unwrap_or_else(|| panic!("{} has no bounds in target", widget.widget_name()));
        (
            bounds.x() as f64,
            bounds.y() as f64,
            bounds.width() as f64,
            bounds.height() as f64,
        )
    }

    fn children(widget: &Widget) -> Vec<Widget> {
        let mut out = Vec::new();
        let mut child = widget.first_child();
        while let Some(candidate) = child {
            out.push(candidate.clone());
            child = candidate.next_sibling();
        }
        out
    }

    fn descendants(widget: &Widget) -> Vec<Widget> {
        let mut out = Vec::new();
        collect_descendants(widget, &mut out);
        out
    }

    fn collect_descendants(widget: &Widget, out: &mut Vec<Widget>) {
        for child in children(widget) {
            collect_descendants(&child, out);
            out.push(child);
        }
    }

    fn assert_inside(inner: (f64, f64, f64, f64), outer: (f64, f64, f64, f64), context: &str) {
        assert!(
            inner.0 >= outer.0 - 0.05
                && inner.1 >= outer.1 - 0.05
                && inner.0 + inner.2 <= outer.0 + outer.2 + 0.05
                && inner.1 + inner.3 <= outer.1 + outer.3 + 0.05,
            "{context}: {inner:?} exceeds {outer:?}"
        );
    }

    fn assert_bounds(
        widget: &Widget,
        target: &Widget,
        context: &str,
        expected: (f64, f64, f64, f64),
    ) {
        let actual = bounds_in(widget, target);
        let labels = ["x", "y", "width", "height"];
        let actual_values = [actual.0, actual.1, actual.2, actual.3];
        let expected_values = [expected.0, expected.1, expected.2, expected.3];
        for index in 0..4 {
            assert!(
                (actual_values[index] - expected_values[index]).abs() < 0.05,
                "{context}: expected {}={}, got {} (actual {:?})",
                labels[index],
                expected_values[index],
                actual_values[index],
                actual
            );
        }
    }

    fn is_descendant_of(widget: &Widget, ancestor: &Widget) -> bool {
        let mut current = Some(widget.clone());
        while let Some(candidate) = current {
            if candidate == *ancestor {
                return true;
            }
            current = candidate.parent();
        }
        false
    }

    fn pick_hits_panel(root: &Widget, panel: &Widget, x: f64, y: f64) -> bool {
        root.pick(x, y, gtk4::PickFlags::DEFAULT)
            .is_some_and(|picked| is_descendant_of(&picked, panel))
    }

    fn render_widget_pixels(window: &ApplicationWindow, widget: &Widget) -> (i32, i32, Vec<u32>) {
        let width = widget.width();
        let height = widget.height();
        assert!(width > 0 && height > 0, "widget is not allocated");
        let paintable = gtk4::WidgetPaintable::new(Some(widget));
        let snapshot = gtk4::Snapshot::new();
        paintable.snapshot(&snapshot, width as f64, height as f64);
        let node = snapshot.to_node().expect("render node");
        let renderer = window.renderer().expect("window renderer");
        let rect = gtk4::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        let texture = renderer.render_texture(&node, Some(&rect));
        let stride = width as usize * 4;
        let mut data = vec![0u8; stride * height as usize];
        texture.download(&mut data, stride);
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height as usize {
            for x in 0..width as usize {
                let offset = y * stride + x * 4;
                let rgb = (u32::from(data[offset + 2]) << 16)
                    | (u32::from(data[offset + 1]) << 8)
                    | u32::from(data[offset]);
                pixels.push(rgb);
            }
        }
        (width, height, pixels)
    }

    fn pixel_rgb(pixels: &[u32], width: i32, x: i32, y: i32) -> u32 {
        pixels[(y * width + x) as usize]
    }

    fn rgb_key(color: contrast::Rgb) -> u32 {
        ((color.r as u32) << 16) | ((color.g as u32) << 8) | color.b as u32
    }

    fn refresh_and_allocate(state: &Rc<RefCell<AppState>>) {
        refresh(state);
        pump_events(10);
        let root = state.borrow().root.clone();
        assert!(
            root.width() > 0 && root.height() > 0,
            "root is not allocated"
        );
    }

    fn apply_panel_preferences(
        state: &Rc<RefCell<AppState>>,
        edge: PanelEdge,
        thickness: PanelThickness,
    ) {
        confirm_panel_presentation(state, edge, thickness);
        {
            let mut app = state.borrow_mut();
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = edge;
            prefs.thickness = thickness;
            app.controller.preview_panel_preferences(prefs);
            app.controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, None)
                .unwrap_or_else(|error| {
                    panic!("apply panel {edge:?}/{thickness:?} failed: {error}")
                });
        }
        refresh_and_allocate(state);
    }

    fn set_output_scale(state: &Rc<RefCell<AppState>>, scale: f64) {
        let mut app = state.borrow_mut();
        let width = app.config.width as f64;
        let height = app.config.height as f64;
        let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
        let mut updated = 0usize;
        for output in &mut snapshot.layout.outputs {
            if output.enabled && output.authorized {
                output.scale = scale;
                output.logical_size = luwe_shell_core::model::Size::new(width, height);
                updated += 1;
            }
        }
        assert!(
            updated > 0,
            "output scale fixture needs an enabled authorized output"
        );
        app.controller.apply_snapshot(snapshot);
    }

    fn assert_output_scale_condition(
        state: &Rc<RefCell<AppState>>,
        scale: f64,
    ) -> (f64, f64, f64, f64) {
        let app = state.borrow();
        let output = app
            .controller
            .outputs()
            .iter()
            .find(|output| output.enabled && output.authorized)
            .expect("output scale fixture lost its authorized output");
        assert!(
            (output.scale - scale).abs() < 1e-9,
            "output scale must be {scale}, got {}",
            output.scale
        );
        assert_eq!(output.logical_size.width, app.config.width as f64);
        assert_eq!(output.logical_size.height, app.config.height as f64);
        (
            output.logical_size.width,
            output.logical_size.height,
            output.logical_size.width * output.scale,
            output.logical_size.height * output.scale,
        )
    }

    fn confirm_panel_presentation(
        state: &Rc<RefCell<AppState>>,
        edge: PanelEdge,
        thickness: PanelThickness,
    ) {
        let mut app = state.borrow_mut();
        let mut snapshot = app
            .controller
            .snapshot()
            .cloned()
            .expect("confirmed panel presentation needs a snapshot");
        let output_id = snapshot
            .layout
            .primary_output
            .clone()
            .or_else(|| {
                snapshot
                    .layout
                    .outputs
                    .first()
                    .map(|output| output.id.clone())
            })
            .expect("snapshot has an output");
        let thickness_px = panel::thickness_px(thickness);
        if let Some(placement) = snapshot
            .panel_placements
            .iter_mut()
            .find(|placement| placement.output_id == output_id)
        {
            placement.edge = edge;
            placement.thickness = thickness;
            placement.thickness_px = thickness_px;
            placement.confirmed = true;
            placement.rejection_reason = None;
            placement.placeholder_confirmed = true;
            placement.placeholder_reason = None;
        } else {
            snapshot.panel_placements.push(PanelPlacement {
                output_id: output_id.clone(),
                edge,
                thickness,
                thickness_px,
                confirmed: true,
                rejection_reason: None,
                placeholder_confirmed: true,
                placeholder_reason: None,
            });
        }
        if let Some(placeholder) = snapshot
            .layout
            .placeholders
            .iter_mut()
            .find(|placeholder| placeholder.output_id == output_id)
        {
            placeholder.edge = edge;
            placeholder.thickness_px = thickness_px;
            placeholder.confirmed = true;
        } else {
            snapshot.layout.placeholders.push(PanelPlaceholder {
                output_id,
                edge,
                thickness_px,
                confirmed: true,
            });
        }
        app.controller.apply_snapshot(snapshot);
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
        let _guard = GTK_TEST_LOCK
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if !display_ready() {
            return;
        }
        let application = test_application();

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
        panel_geometry_checks(&application);
        compact_taskbar_checks(&application);
        icon_checks(&application);
        panel_settings_checks(&application);
        reduced_motion_checks(&application);
        motion_timing_checks(&application);
        sdk_switch_checks(&application);
        real_keyboard_switch_checks(&application);
    }

    fn sdk_switch_checks(application: &Application) {
        for (language, language_name, expected_off, expected_on) in [
            (Some("zh-Hans-CN"), "zh-Hans-CN", "关", "开"),
            (Some("en-US"), "en-US", "Off", "On"),
        ] {
            for (scenario, checked) in [
                (Scenario::Notifications, false),
                (Scenario::NotificationsDnd, true),
            ] {
                for theme in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::HighContrast] {
                    let state = build_state_with_appearance(
                        application,
                        scenario,
                        1280,
                        800,
                        false,
                        Some(theme),
                        language,
                    );
                    let root = state.borrow().root.clone();
                    let window = state.borrow().window.clone();
                    let context = format!(
                        "{language_name} {} {theme:?}/{}",
                        scenario.name(),
                        if checked { "on" } else { "off" }
                    );
                    let expected_state = if checked { expected_on } else { expected_off };
                    let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
                        .unwrap_or_else(|| panic!("{context}: missing SDK Do-Not-Disturb switch"));
                    assert!(
                        button.has_css_class("luwe-switch"),
                        "{context}: switch must use the SDK track control"
                    );
                    assert_eq!(
                        button.has_css_class("luwe-on"),
                        checked,
                        "{context}: luwe-on must follow the bound switch state"
                    );
                    assert!(button.is_sensitive(), "{context}: switch must be sensitive");
                    assert!(button.is_focusable(), "{context}: switch must be focusable");
                    assert_eq!(
                        button.accessible_role(),
                        AccessibleRole::Button,
                        "{context}: switch must expose button semantics"
                    );
                    assert!(
                        accessible_property_matches(
                            button.upcast_ref(),
                            gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
                            "手动勿扰",
                        ),
                        "{context}: accessible name must stay 手动勿扰"
                    );
                    assert!(
                        accessible_state_is(
                            button.upcast_ref(),
                            gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
                            i32::from(checked),
                        ),
                        "{context}: accessible checked state must match {checked}"
                    );
                    assert_eq!(
                        label_texts(button.upcast_ref()),
                        vec!["手动勿扰".to_string(), expected_state.to_string()],
                        "{context}: the SDK switch must render the model label and host-supplied state text"
                    );
                    assert_eq!(
                        label_texts(root.upcast_ref())
                            .iter()
                            .filter(|text| text.as_str() == expected_state)
                            .count(),
                        1,
                        "{context}: Shell must not draw a duplicate {expected_state:?} state label"
                    );
                    let theme_class = match theme {
                        ThemeMode::Light => "luwe-light",
                        ThemeMode::Dark => "luwe-dark",
                        ThemeMode::HighContrast => "luwe-hc",
                    };
                    assert!(
                        has_ancestor_class(&button, theme_class),
                        "{context}: SDK view must carry {theme_class}"
                    );

                    let track = widgets_with_class(&button, "luwe-switch-track")
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| panic!("{context}: missing SDK switch track"));
                    let knob = widgets_with_class(&button, "luwe-switch-knob")
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| panic!("{context}: missing SDK switch knob"));
                    let button_bounds = bounds_in(&button, root.upcast_ref());
                    assert!(
                        button_bounds.2 >= 48.0 && button_bounds.3 >= 48.0,
                        "{context}: switch layout box must be at least 48x48 (pointer hit testing is not measured here), got {:?}",
                        button_bounds
                    );
                    let track_bounds = bounds_in(&track, root.upcast_ref());
                    assert!(
                        (track_bounds.2 - 40.0).abs() < 0.05
                            && (track_bounds.3 - 20.0).abs() < 0.05,
                        "{context}: switch track must draw at 40x20, got {:?}",
                        track_bounds
                    );
                    let knob_bounds = bounds_in(&knob, root.upcast_ref());
                    assert!(
                        (knob_bounds.2 - 14.0).abs() < 0.05 && (knob_bounds.3 - 14.0).abs() < 0.05,
                        "{context}: switch knob must draw at 14x14, got {:?}",
                        knob_bounds
                    );
                    let (knob_x, knob_y) = (
                        knob_bounds.0 - track_bounds.0,
                        knob_bounds.1 - track_bounds.1,
                    );
                    let expected_knob_x = if checked { 23.0 } else { 3.0 };
                    assert!(
                        (knob_x - expected_knob_x).abs() < 0.05
                            && (knob_y - 3.0).abs() < 0.05,
                        "{context}: knob offset must be ({expected_knob_x}, 3), got ({knob_x}, {knob_y})"
                    );
                    assert_inside(
                        track_bounds,
                        button_bounds,
                        &format!("{context}: track inside switch target"),
                    );

                    let expected_colors = switch_expected_colors(theme, checked, &track);
                    let root_raster = rasterize_test_widget(&window, root.upcast_ref());
                    let track_x = track_bounds.0.round() as usize;
                    let track_y = track_bounds.1.round() as usize;
                    let knob_x = knob_bounds.0.round() as usize;
                    let knob_y = knob_bounds.1.round() as usize;
                    assert_pixel_color(
                        &root_raster,
                        track_x + 20,
                        track_y,
                        expected_colors.0,
                        &format!("{context}: switch border"),
                    );
                    assert_pixel_color(
                        &root_raster,
                        track_x + 20,
                        track_y + 10,
                        expected_colors.1,
                        &format!("{context}: switch track fill"),
                    );
                    assert_pixel_color(
                        &root_raster,
                        knob_x + 7,
                        knob_y + 7,
                        expected_colors.2,
                        &format!("{context}: switch knob fill"),
                    );

                    state.borrow().window.destroy();
                    pump_events(1);
                }
            }
        }
    }

    fn assert_dnd_switch_readback(
        button: &Widget,
        root: &Widget,
        expected_state: &str,
        checked: bool,
        context: &str,
    ) {
        assert_eq!(
            button.accessible_role(),
            AccessibleRole::Button,
            "{context}: switch must expose button semantics"
        );
        assert!(
            accessible_property_matches(
                button.upcast_ref(),
                gtk4::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
                "手动勿扰",
            ),
            "{context}: accessible name must stay 手动勿扰"
        );
        assert!(
            accessible_state_is(
                button.upcast_ref(),
                gtk4::ffi::GTK_ACCESSIBLE_STATE_CHECKED,
                i32::from(checked),
            ),
            "{context}: accessible checked state must match {checked}"
        );
        assert_eq!(
            button.has_css_class("luwe-on"),
            checked,
            "{context}: luwe-on must follow the confirmed state"
        );
        assert_eq!(
            label_texts(button.upcast_ref()),
            vec!["手动勿扰".to_string(), expected_state.to_string()],
            "{context}: the SDK switch must render the confirmed state text"
        );
        assert_eq!(
            label_texts(root.upcast_ref())
                .iter()
                .filter(|text| text.as_str() == expected_state)
                .count(),
            1,
            "{context}: Shell must not draw a duplicate {expected_state:?} state label"
        );
        let track = widgets_with_class(button, "luwe-switch-track")
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{context}: missing SDK switch track"));
        let knob = widgets_with_class(button, "luwe-switch-knob")
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("{context}: missing SDK switch knob"));
        let track_bounds = bounds_in(&track, root);
        let knob_bounds = bounds_in(&knob, root);
        assert!(
            (track_bounds.2 - 40.0).abs() < 0.05 && (track_bounds.3 - 20.0).abs() < 0.05,
            "{context}: switch track must draw at 40x20, got {:?}",
            track_bounds
        );
        assert!(
            (knob_bounds.2 - 14.0).abs() < 0.05 && (knob_bounds.3 - 14.0).abs() < 0.05,
            "{context}: switch knob must draw at 14x14, got {:?}",
            knob_bounds
        );
        let (knob_x, knob_y) = (
            knob_bounds.0 - track_bounds.0,
            knob_bounds.1 - track_bounds.1,
        );
        let expected_knob_x = if checked { 23.0 } else { 3.0 };
        assert!(
            (knob_x - expected_knob_x).abs() < 0.05 && (knob_y - 3.0).abs() < 0.05,
            "{context}: knob offset must be ({expected_knob_x}, 3), got ({knob_x}, {knob_y})"
        );
    }

    fn real_keyboard_switch_checks(application: &Application) {
        let context = "zh-Hans-CN notifications real Tab/Space off-on-off";
        let state = build_state_with_appearance(
            application,
            Scenario::Notifications,
            1280,
            800,
            false,
            Some(ThemeMode::Light),
            Some("zh-Hans-CN"),
        );
        let xid = prepare_real_key_window(&state, context);
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("keyboard SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "关", false, context);
        assert_ne!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:action:dnd-manual"),
            "{context}: fixture must start before the DND switch so Tab navigation is required"
        );
        let tabs = tab_to_dnd_switch(&state, &xid, context);
        assert!(
            tabs > 0,
            "{context}: real Tab must navigate to the DND switch"
        );
        assert_eq!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:action:dnd-manual"),
            "{context}: real Tab focus must land on the DND switch"
        );
        send_real_key(&xid, "space", context);
        wait_for_real_key_dnd(&state, true, context);
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("refreshed SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "开", true, context);
        assert_eq!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:action:dnd-manual"),
            "{context}: readback refresh must keep focus on the DND switch"
        );
        send_real_key(&xid, "space", context);
        wait_for_real_key_dnd(&state, false, context);
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("twice-refreshed SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "关", false, context);
        state.borrow().window.destroy();
        pump_events(1);

        let context = "zh-Hans-CN notifications-dnd schedule real Tab/Space on-off";
        let state = build_state_with_appearance(
            application,
            Scenario::NotificationsDnd,
            1280,
            800,
            false,
            Some(ThemeMode::Light),
            Some("zh-Hans-CN"),
        );
        let initial = state.borrow().controller.dnd_status();
        assert!(
            initial.manual && initial.scheduled && initial.effective,
            "{context}: fixture must start with manual and schedule both active"
        );
        let xid = prepare_real_key_window(&state, context);
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("schedule-active SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "开", true, context);
        assert_ne!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:action:dnd-manual"),
            "{context}: fixture must start before the DND switch so Tab navigation is required"
        );
        assert!(
            tab_to_dnd_switch(&state, &xid, context) > 0,
            "{context}: real Tab must navigate to the DND switch"
        );
        send_real_key(&xid, "space", context);
        wait_for_real_key_dnd(&state, false, context);
        let status = state.borrow().controller.dnd_status();
        assert!(!status.manual, "{context}: manual DND must be off");
        assert!(status.scheduled, "{context}: schedule must stay active");
        assert!(
            status.effective,
            "{context}: effective DND must remain on through the schedule"
        );
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("refreshed schedule-active SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "关", false, context);
        state.borrow().window.destroy();
        pump_events(1);

        let context = "en-US notifications real Tab/Space off-on";
        let state = build_state_with_appearance(
            application,
            Scenario::Notifications,
            1280,
            800,
            false,
            Some(ThemeMode::Light),
            Some("en-US"),
        );
        let xid = prepare_real_key_window(&state, context);
        let root = state.borrow().root.clone();
        let button =
            widget_named(root.upcast_ref(), "focus:action:dnd-manual").expect("English SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "Off", false, context);
        assert_ne!(
            focused_key(root.upcast_ref()).as_deref(),
            Some("focus:action:dnd-manual"),
            "{context}: fixture must start before the DND switch so Tab navigation is required"
        );
        assert!(
            tab_to_dnd_switch(&state, &xid, context) > 0,
            "{context}: real Tab must navigate to the DND switch"
        );
        send_real_key(&xid, "space", context);
        wait_for_real_key_dnd(&state, true, context);
        let root = state.borrow().root.clone();
        let button = widget_named(root.upcast_ref(), "focus:action:dnd-manual")
            .expect("refreshed English SDK switch");
        assert_dnd_switch_readback(&button, root.upcast_ref(), "On", true, context);
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn prepare_real_key_window(state: &Rc<RefCell<AppState>>, context: &str) -> String {
        let title = format!(
            "LUWE Shell keyboard {}",
            KEYBOARD_WINDOW_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        state.borrow().window.set_title(Some(&title));
        pump_events(6);
        let pid = std::process::id().to_string();
        let found = xdotool(
            &[
                "search",
                "--sync",
                "--onlyvisible",
                "--all",
                "--pid",
                &pid,
                "--name",
                &title,
            ],
            context,
        );
        let xid = found
            .lines()
            .next()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .unwrap_or_else(|| panic!("{context}: xdotool could not find window {title:?}"))
            .to_string();
        xdotool(&["windowfocus", "--sync", &xid], context);
        pump_events(3);
        let focused = xdotool(&["getwindowfocus"], context);
        assert_eq!(
            focused, xid,
            "{context}: test window must own X input focus for real key events"
        );
        xid
    }

    fn tab_to_dnd_switch(state: &Rc<RefCell<AppState>>, xid: &str, context: &str) -> usize {
        let root = state.borrow().root.clone();
        if focused_key(root.upcast_ref()).as_deref() == Some("focus:action:dnd-manual") {
            return 0;
        }
        let mut focusables = Vec::new();
        collect_focusables(root.upcast_ref(), &mut focusables);
        let limit = focusables.len() + 2;
        for tabs in 1..=limit {
            send_real_key(xid, "Tab", context);
            pump_events(2);
            if focused_key(root.upcast_ref()).as_deref() == Some("focus:action:dnd-manual") {
                return tabs;
            }
        }
        panic!(
            "{context}: real Tab did not reach focus:action:dnd-manual after {limit} presses (focused {:?})",
            focused_key(root.upcast_ref())
        );
    }

    fn send_real_key(xid: &str, key: &str, context: &str) {
        xdotool(&["windowfocus", "--sync", xid], context);
        pump_events(1);
        xdotool(&["key", "--clearmodifiers", "--delay", "25", key], context);
    }

    fn wait_for_real_key_dnd(state: &Rc<RefCell<AppState>>, expected_manual: bool, context: &str) {
        let initial = state.borrow().controller.dnd_status().manual;
        assert_ne!(
            initial, expected_manual,
            "{context}: real Space must change the confirmed manual DND value"
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            pump_events(1);
            if controls::poll(state) {
                refresh(state);
                pump_events(4);
            }
            if state.borrow().controller.dnd_status().manual == expected_manual {
                return;
            }
            if Instant::now() >= deadline {
                break;
            }
        }
        assert_eq!(
            state.borrow().controller.dnd_status().manual,
            expected_manual,
            "{context}: real Space on the focused DND switch must toggle manual Do-Not-Disturb to {expected_manual}"
        );
    }

    fn xdotool(args: &[&str], context: &str) -> String {
        let output = Command::new("xdotool").args(args).output().unwrap_or_else(|error| {
            panic!(
                "{context}: real keyboard evidence requires xdotool in PATH (CI installs it): {error}"
            )
        });
        assert!(
            output.status.success(),
            "{context}: xdotool {} failed with {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn accessible_property_matches(
        widget: &Widget,
        property: gtk4::ffi::GtkAccessibleProperty,
        expected: &str,
    ) -> bool {
        let expected = std::ffi::CString::new(expected).expect("accessible property has no NUL");
        unsafe {
            let message = gtk4::ffi::gtk_test_accessible_check_property(
                widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
                property,
                expected.as_ptr(),
            );
            if message.is_null() {
                true
            } else {
                glib::ffi::g_free(message as *mut _);
                false
            }
        }
    }

    fn accessible_state_is(
        widget: &Widget,
        state: gtk4::ffi::GtkAccessibleState,
        value: i32,
    ) -> bool {
        unsafe {
            let message = gtk4::ffi::gtk_test_accessible_check_state(
                widget.as_ptr() as *mut gtk4::ffi::GtkAccessible,
                state,
                value,
            );
            if message.is_null() {
                true
            } else {
                glib::ffi::g_free(message as *mut _);
                false
            }
        }
    }

    fn has_ancestor_class(widget: &Widget, class: &str) -> bool {
        let mut current = Some(widget.clone());
        while let Some(candidate) = current {
            if candidate.has_css_class(class) {
                return true;
            }
            current = candidate.parent();
        }
        false
    }

    struct TestRaster {
        width: usize,
        height: usize,
        pixels: Vec<[u8; 4]>,
    }

    fn rasterize_test_widget(window: &ApplicationWindow, widget: &Widget) -> TestRaster {
        let width = widget.width();
        let height = widget.height();
        assert!(width > 0 && height > 0, "widget has a real allocation");
        let renderer = window
            .native()
            .and_then(|native| native.renderer())
            .expect("realized window exposes a renderer");
        let paintable = gtk4::WidgetPaintable::new(Some(widget));
        let snapshot = gtk4::Snapshot::new();
        paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
        let node = snapshot.to_node().expect("snapshot produces a render node");
        let texture = renderer.render_texture(&node, None);
        let stride = texture.width() as usize * 4;
        let mut data = vec![0u8; stride * texture.height() as usize];
        texture.download(&mut data, stride);
        let pixels = data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|channel| [channel[2], channel[1], channel[0], channel[3]])
            .collect();
        TestRaster {
            width: texture.width() as usize,
            height: texture.height() as usize,
            pixels,
        }
    }

    #[allow(deprecated)]
    fn resolve_system_color(style: &gtk4::StyleContext, name: &str) -> [u8; 3] {
        let color = style
            .lookup_color(name)
            .unwrap_or_else(|| panic!("GTK theme resolves {name}"));
        [
            (color.red() * 255.0).round() as u8,
            (color.green() * 255.0).round() as u8,
            (color.blue() * 255.0).round() as u8,
        ]
    }

    #[allow(deprecated)]
    fn switch_expected_colors(
        theme: ThemeMode,
        checked: bool,
        track: &Widget,
    ) -> ([u8; 3], [u8; 3], [u8; 3]) {
        match (theme, checked) {
            (ThemeMode::Light, false) => {
                ([0xD7, 0xDC, 0xE8], [0xFF, 0xFF, 0xFF], [0x5D, 0x64, 0x70])
            }
            (ThemeMode::Light, true) => {
                ([0x00, 0x67, 0xC0], [0x00, 0x67, 0xC0], [0xFF, 0xFF, 0xFF])
            }
            (ThemeMode::Dark, false) => {
                ([0x4A, 0x4D, 0x54], [0x2B, 0x2D, 0x31], [0xC4, 0xC7, 0xCC])
            }
            (ThemeMode::Dark, true) => ([0x8A, 0xB4, 0xF8], [0x8A, 0xB4, 0xF8], [0x14, 0x24, 0x3A]),
            (ThemeMode::HighContrast, false) => {
                let style = track.style_context();
                let canvas = resolve_system_color(&style, "theme_bg_color");
                let text = resolve_system_color(&style, "theme_fg_color");
                (text, canvas, text)
            }
            (ThemeMode::HighContrast, true) => {
                let style = track.style_context();
                let highlight = resolve_system_color(&style, "theme_selected_bg_color");
                let highlight_text = resolve_system_color(&style, "theme_selected_fg_color");
                (highlight, highlight, highlight_text)
            }
        }
    }

    fn assert_pixel_color(
        raster: &TestRaster,
        x: usize,
        y: usize,
        expected: [u8; 3],
        context: &str,
    ) {
        assert!(
            x < raster.width && y < raster.height,
            "{context}: sample ({x}, {y}) outside {}x{}",
            raster.width,
            raster.height
        );
        let pixel = raster.pixels[y * raster.width + x];
        assert_eq!(
            pixel[3], 255,
            "{context}: pixel ({x}, {y}) must be opaque, got {pixel:?}"
        );
        for channel in 0..3 {
            assert!(
                (i32::from(pixel[channel]) - i32::from(expected[channel])).abs() <= 1,
                "{context}: pixel ({x}, {y}) expected {expected:?}, got {pixel:?}"
            );
        }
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

    fn panel_geometry_checks(application: &Application) {
        let cases = [
            (
                PanelEdge::Bottom,
                PanelThickness::Thin,
                (0.0, 800.0 - 44.0, 1280.0, 44.0),
            ),
            (
                PanelEdge::Bottom,
                PanelThickness::Standard,
                (0.0, 800.0 - 48.0, 1280.0, 48.0),
            ),
            (
                PanelEdge::Bottom,
                PanelThickness::Wide,
                (0.0, 800.0 - 64.0, 1280.0, 64.0),
            ),
            (
                PanelEdge::Top,
                PanelThickness::Thin,
                (0.0, 0.0, 1280.0, 44.0),
            ),
            (
                PanelEdge::Top,
                PanelThickness::Standard,
                (0.0, 0.0, 1280.0, 48.0),
            ),
            (
                PanelEdge::Top,
                PanelThickness::Wide,
                (0.0, 0.0, 1280.0, 64.0),
            ),
            (
                PanelEdge::Left,
                PanelThickness::Thin,
                (0.0, 0.0, 44.0, 800.0),
            ),
            (
                PanelEdge::Left,
                PanelThickness::Standard,
                (0.0, 0.0, 48.0, 800.0),
            ),
            (
                PanelEdge::Left,
                PanelThickness::Wide,
                (0.0, 0.0, 64.0, 800.0),
            ),
            (
                PanelEdge::Right,
                PanelThickness::Thin,
                (1280.0 - 44.0, 0.0, 44.0, 800.0),
            ),
            (
                PanelEdge::Right,
                PanelThickness::Standard,
                (1280.0 - 48.0, 0.0, 48.0, 800.0),
            ),
            (
                PanelEdge::Right,
                PanelThickness::Wide,
                (1280.0 - 64.0, 0.0, 64.0, 800.0),
            ),
        ];
        for scale in [1.0_f64, 2.0] {
            for (edge, thickness, expected) in cases {
                let state = build_state_for_test(application, Scenario::Ready);
                set_output_scale(&state, scale);
                let (logical_width, logical_height, physical_width, physical_height) =
                    assert_output_scale_condition(&state, scale);
                assert_eq!(
                    (logical_width, logical_height),
                    (1280.0, 800.0),
                    "logical output size must stay fixed at output scale {scale}"
                );
                if scale == 2.0 {
                    assert_eq!(
                        (physical_width, physical_height),
                        (2560.0, 1600.0),
                        "output scale 2.0 must map 1280x800 logical to 2560x1600 physical"
                    );
                }
                apply_panel_preferences(&state, edge, thickness);
                let root = state.borrow().root.clone();
                let panel = widget_named(root.upcast_ref(), "panel")
                    .unwrap_or_else(|| panic!("missing panel for {edge:?}/{thickness:?}@{scale}x"));
                let context = format!("{edge:?}/{thickness:?}@output-scale-{scale}");
                assert_bounds(&panel, root.upcast_ref(), &context, expected);

                let direct = match panel
                    .first_child()
                    .and_then(|child| child.downcast::<gtk4::Fixed>().ok())
                {
                    Some(fixed) => children(fixed.upcast_ref()),
                    None => children(&panel),
                };
                for child in direct {
                    assert_inside(
                        bounds_in(&child, &panel),
                        (0.0, 0.0, expected.2, expected.3),
                        &format!("{context} child {}", child.widget_name()),
                    );
                }

                let (px, py, pw, ph) = expected;
                let (inside, outside) = match edge {
                    PanelEdge::Bottom => ((px + pw / 2.0, py + 0.5), (px + pw / 2.0, py - 0.5)),
                    PanelEdge::Top => (
                        (px + pw / 2.0, py + ph - 0.5),
                        (px + pw / 2.0, py + ph + 0.5),
                    ),
                    PanelEdge::Left => (
                        (px + pw - 0.5, py + ph / 2.0),
                        (px + pw + 0.5, py + ph / 2.0),
                    ),
                    PanelEdge::Right => ((px + 0.5, py + ph / 2.0), (px - 0.5, py + ph / 2.0)),
                };
                assert!(
                    pick_hits_panel(root.upcast_ref(), &panel, inside.0, inside.1),
                    "{context}: pick at inside edge {inside:?} must hit the panel"
                );
                assert!(
                    !pick_hits_panel(root.upcast_ref(), &panel, outside.0, outside.1),
                    "{context}: pick outside edge {outside:?} must not hit the panel"
                );
                assert!(
                    pick_hits_panel(root.upcast_ref(), &panel, px + pw / 2.0, py + ph / 2.0),
                    "{context}: center pick must hit the panel"
                );

                state.borrow().window.destroy();
                pump_events(1);
            }
        }
    }

    fn compact_taskbar_checks(application: &Application) {
        let state = build_state_for_test(application, Scenario::TaskbarOverflow);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("compact panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "488 bottom panel",
            (0.0, 432.0, 488.0, 48.0),
        );
        let launch = widget_named(root.upcast_ref(), "focus:panel-launch").expect("launch");
        assert_bounds(
            &launch,
            root.upcast_ref(),
            "488 launch",
            (8.0, 436.0, 40.0, 40.0),
        );
        let workspace =
            widget_named(root.upcast_ref(), "focus:panel-workspace").expect("workspace capsule");
        assert_bounds(
            &workspace,
            root.upcast_ref(),
            "488 workspace capsule",
            (56.0, 439.0, 48.0, 34.0),
        );
        for descendant in descendants(&workspace) {
            assert_inside(
                bounds_in(&descendant, &workspace),
                (0.0, 0.0, 48.0, 34.0),
                &format!("workspace descendant {}", descendant.widget_name()),
            );
        }
        let pills = widgets_with_class(&workspace, "ws-marker-pill");
        assert_eq!(pills.len(), 1, "compact capsule shows the active marker");
        assert_bounds(&pills[0], &workspace, "active pill", (6.0, 14.0, 24.0, 6.0));
        let dots = widgets_with_class(&workspace, "ws-marker-dot");
        assert_eq!(dots.len(), 1, "compact capsule shows one inactive dot");
        assert_bounds(&dots[0], &workspace, "inactive dot", (36.0, 14.0, 6.0, 6.0));

        let mut slots: Vec<(f64, Widget)> = widgets_with_class(root.upcast_ref(), "task-button")
            .into_iter()
            .map(|widget| (bounds_in(&widget, root.upcast_ref()).0, widget))
            .collect();
        let more = widget_named(root.upcast_ref(), "focus:task-more").expect("overflow more");
        slots.push((bounds_in(&more, root.upcast_ref()).0, more));
        slots.sort_by(|left, right| left.0.partial_cmp(&right.0).expect("finite x"));
        assert_eq!(slots.len(), 5, "four task groups plus overflow");
        let mut previous_right = 104.0;
        for (index, (_, slot)) in slots.iter().enumerate() {
            let bounds = bounds_in(slot, root.upcast_ref());
            assert_bounds(
                slot,
                root.upcast_ref(),
                &format!("task slot {index}"),
                (bounds.0, 436.0, 40.0, 40.0),
            );
            let minimum_gap = if index == 0 { 8.0 } else { 4.0 };
            assert!(
                bounds.0 - previous_right >= minimum_gap - 0.05,
                "task slot {index} starts at {} after {previous_right}, gap below {minimum_gap}",
                bounds.0
            );
            previous_right = bounds.0 + bounds.2;
        }
        assert_eq!(
            slots.last().expect("overflow slot").1.widget_name(),
            "focus:task-more"
        );
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn write_temp_icon(label: &str, color: (f64, f64, f64)) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "luwe-shell-test-icon-{label}-{}.png",
            std::process::id()
        ));
        fn crc32(bytes: &[u8]) -> u32 {
            let mut crc = 0xffff_ffffu32;
            for byte in bytes {
                crc ^= *byte as u32;
                for _ in 0..8 {
                    crc = if crc & 1 != 0 {
                        (crc >> 1) ^ 0xedb8_8320
                    } else {
                        crc >> 1
                    };
                }
            }
            !crc
        }
        fn adler32(bytes: &[u8]) -> u32 {
            let (mut low, mut high) = (1u32, 0u32);
            for byte in bytes {
                low = (low + *byte as u32) % 65521;
                high = (high + low) % 65521;
            }
            (high << 16) | low
        }
        fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut out = Vec::with_capacity(data.len() + 12);
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            let mut crc_input = kind.to_vec();
            crc_input.extend_from_slice(data);
            out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
            out
        }
        let rgb = [
            (color.0 * 255.0).round() as u8,
            (color.1 * 255.0).round() as u8,
            (color.2 * 255.0).round() as u8,
        ];
        let width = 8usize;
        let height = 8usize;
        let mut raw = Vec::with_capacity((width * 3 + 1) * height);
        for _ in 0..height {
            raw.resize(raw.len() + 1, 0);
            for _ in 0..width {
                raw.extend_from_slice(&rgb);
            }
        }
        let mut deflate = vec![0x78, 0x01];
        deflate.push(0x01);
        deflate.extend_from_slice(&(raw.len() as u16).to_le_bytes());
        deflate.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
        deflate.extend_from_slice(&raw);
        deflate.extend_from_slice(&adler32(&raw).to_be_bytes());
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(width as u32).to_be_bytes());
        ihdr.extend_from_slice(&(height as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
        png.extend(chunk(b"IHDR", &ihdr));
        png.extend(chunk(b"IDAT", &deflate));
        png.extend(chunk(b"IEND", &[]));
        std::fs::write(&path, png).expect("write icon PNG");
        path
    }

    fn icon_app(id: &str, name: &str, icon: Option<&str>) -> luwe_shell_core::model::AppEntry {
        luwe_shell_core::model::AppEntry {
            app_id: AppId::from(id),
            name: name.into(),
            sort_key: name.into(),
            keywords: Vec::new(),
            categories: vec![luwe_shell_core::model::AppCategory::Utility],
            icon_name: icon.map(str::to_string),
            visible: true,
            launchable: true,
            invalid_reason: None,
        }
    }

    fn icon_has_rgb(window: &ApplicationWindow, icon: &gtk4::Image, color: (u8, u8, u8)) -> bool {
        let size = icon.pixel_size();
        let (width, height, pixels) = render_widget_pixels(window, icon.upcast_ref());
        assert_eq!((width, height), (size, size));
        let matches = pixels
            .iter()
            .filter(|&&pixel| {
                let r = ((pixel >> 16) & 0xff) as u8;
                let g = ((pixel >> 8) & 0xff) as u8;
                let b = (pixel & 0xff) as u8;
                match color {
                    (255, 0, 0) => r > 200 && g < 80 && b < 80,
                    (0, 0, 255) => b > 200 && r < 80 && g < 80,
                    _ => g > 150 && r < 80 && b < 80,
                }
            })
            .count();
        matches > (size * size / 2) as usize
    }

    fn icon_checks(application: &Application) {
        use luwe_shell_core::ids::AppId;

        let palette = contrast::palette(ThemeMode::Light);
        assert_eq!(icons::app_icon("files", "文件"), Icon::Files);
        assert_eq!(icons::app_icon("unknown-app", "未知应用"), Icon::Generic);
        let missing = icons::app_icon_widget(
            "unknown-app",
            "未知应用",
            Some("luwe-missing-theme-icon"),
            20,
            palette.panel_icon,
        );
        assert_eq!(missing.widget_name(), "app-icon:fallback");
        let none = icons::app_icon_widget("unknown-app", "未知应用", None, 20, palette.panel_icon);
        assert_eq!(none.widget_name(), "app-icon:fallback");

        let red = write_temp_icon("red", (1.0, 0.0, 0.0));
        let blue = write_temp_icon("blue", (0.0, 0.0, 1.0));
        let green = write_temp_icon("green", (0.0, 0.8, 0.0));
        let red_text = red.to_string_lossy().into_owned();
        let blue_text = blue.to_string_lossy().into_owned();
        let green_text = green.to_string_lossy().into_owned();
        let apps = vec![
            icon_app("org.example.Paint.desktop", "Paint", Some(&red_text)),
            icon_app("org.example.paint.desktop", "Paint lower", Some(&blue_text)),
            icon_app("org.example.Canvas", "Canvas", Some(&blue_text)),
            icon_app("org.example.Alias.desktop", "Alias", Some(&green_text)),
            icon_app("org.example.Missing.desktop", "Missing", None),
        ];
        assert_eq!(
            matching_app_icon(&apps, "org.example.Paint.desktop"),
            Some(red_text.as_str()),
            "a full AppId must match the directory entry's full AppId first"
        );
        assert_eq!(
            matching_app_icon(&apps, "org.example.Paint"),
            Some(red_text.as_str()),
            "a plain lookup must match a .desktop entry through the shared alias"
        );
        assert_eq!(
            matching_app_icon(&apps, "org.example.Canvas"),
            Some(blue_text.as_str()),
            "a plain AppId must match its plain directory entry"
        );
        assert_eq!(
            matching_app_icon(&apps, "org.example.Canvas.desktop"),
            Some(blue_text.as_str()),
            "a .desktop lookup must match a plain directory entry through the shared alias"
        );
        assert_eq!(
            matching_app_icon(&apps, "org.example.Alias"),
            Some(green_text.as_str())
        );
        assert_eq!(
            matching_app_icon(&apps, "org.example.Missing.desktop"),
            None
        );
        assert_eq!(matching_app_icon(&apps, "org.example.Unknown"), None);
        let precedence = vec![
            icon_app("org.example.Paint", "Paint plain", Some(&blue_text)),
            icon_app(
                "org.example.Paint.desktop",
                "Paint desktop",
                Some(&red_text),
            ),
        ];
        assert_eq!(
            matching_app_icon(&precedence, "org.example.Paint.desktop"),
            Some(red_text.as_str()),
            "exact full AppId must win over an alias with the same base"
        );
        assert_eq!(
            matching_app_icon(&precedence, "org.example.Paint"),
            Some(blue_text.as_str())
        );
        let exact_missing = vec![
            icon_app("org.example.Ghost.desktop", "Ghost", None),
            icon_app("org.example.Ghost", "Ghost plain", Some(&red_text)),
        ];
        assert_eq!(
            matching_app_icon(&exact_missing, "org.example.Ghost.desktop"),
            None,
            "an exact entry without artwork must not borrow another app's icon"
        );
        let case_conflict = vec![
            icon_app("org.example.Paint.desktop", "Paint upper", Some(&red_text)),
            icon_app("org.example.paint.desktop", "Paint lower", Some(&blue_text)),
        ];
        for ordered in [
            case_conflict.clone(),
            case_conflict.into_iter().rev().collect::<Vec<_>>(),
        ] {
            assert_eq!(
                matching_app_icon(&ordered, "org.example.Paint"),
                Some(red_text.as_str()),
                "same-case canonical alias must win regardless of directory order"
            );
            assert_eq!(
                matching_app_icon(&ordered, "org.example.paint"),
                Some(blue_text.as_str()),
                "same-case canonical alias must win regardless of directory order"
            );
            assert_eq!(
                matching_app_icon(&ordered, "org.example.PAINT"),
                None,
                "a folded alias matching two distinct apps must not borrow either icon"
            );
        }
        let plain_conflict = vec![
            icon_app("org.example.Plain", "Plain upper", Some(&red_text)),
            icon_app("org.example.plain", "Plain lower", Some(&blue_text)),
        ];
        assert_eq!(
            matching_app_icon(&plain_conflict, "org.example.PLAIN"),
            None,
            "a folded full-id match shared by two apps must not pick the first"
        );
        let missing_conflict = vec![
            icon_app("org.example.Missing.desktop", "Missing upper", None),
            icon_app(
                "org.example.missing.desktop",
                "Missing lower",
                Some(&green_text),
            ),
        ];
        assert_eq!(
            matching_app_icon(&missing_conflict, "org.example.Missing"),
            None,
            "an exact-case alias without artwork must fall back instead of borrowing a fold match"
        );
        assert_eq!(
            matching_app_icon(&missing_conflict, "org.example.missing"),
            Some(green_text.as_str()),
            "the unique exact-case alias with artwork still resolves"
        );
        assert_eq!(
            matching_app_icon(&missing_conflict, "org.example.MISSING"),
            None,
            "a folded alias shared by two apps must not borrow artwork"
        );

        let state = build_state_for_test(application, Scenario::LauncherHome);
        {
            let mut app = state.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.launcher.apps.extend(apps.clone());
            snapshot.launcher.pinned.extend([
                AppId::from("org.example.Paint.desktop"),
                AppId::from("org.example.Canvas"),
                AppId::from("org.example.Alias"),
                AppId::from("org.example.Alias.desktop"),
                AppId::from("org.example.Missing.desktop"),
                AppId::from("org.example.paint.desktop"),
            ]);
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let window = state.borrow().window.clone();

        for (app_id, color, label) in [
            ("org.example.Paint.desktop", (255, 0, 0), "dark-suffixed"),
            ("org.example.Canvas", (0, 0, 255), "plain"),
            ("org.example.Alias.desktop", (0, 204, 0), "alias"),
        ] {
            let card = widget_named(root.upcast_ref(), &format!("launcher-app:{app_id}"))
                .or_else(|| {
                    widget_named(root.upcast_ref(), &format!("focus:launcher-app:{app_id}"))
                })
                .unwrap_or_else(|| panic!("missing launcher card for {app_id}"));
            let originals = widgets_named(&card, "app-icon:original");
            assert_eq!(
                originals.len(),
                1,
                "{label} launcher card must reuse its original artwork"
            );
            let image = originals[0]
                .downcast_ref::<gtk4::Image>()
                .expect("launcher original image");
            assert_eq!(image.pixel_size(), 40);
            assert!(
                icon_has_rgb(&window, image, color),
                "{label} launcher artwork at {app_id} must keep its own 40 px colour"
            );
            for (other_id, other_color) in [
                ("org.example.Paint.desktop", (255, 0, 0)),
                ("org.example.Canvas", (0, 0, 255)),
                ("org.example.Alias.desktop", (0, 204, 0)),
            ] {
                if other_id != app_id {
                    assert!(
                        !icon_has_rgb(&window, image, other_color),
                        "{label} launcher artwork must not borrow {other_id}'s colour"
                    );
                }
            }
        }
        let missing_card = widget_named(
            root.upcast_ref(),
            "focus:launcher-app:org.example.Missing.desktop",
        )
        .expect("missing artwork launcher card");
        assert!(
            widgets_named(&missing_card, "app-icon:original").is_empty()
                && widgets_named(&missing_card, "app-icon:fallback").len() == 1,
            "missing launcher artwork must fall back to the built-in glyph"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_for_test(application, Scenario::Ready);
        {
            let mut app = state.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.launcher.apps.extend(apps);
            snapshot.launcher.pinned.extend([
                AppId::from("org.example.Paint.desktop"),
                AppId::from("org.example.Canvas"),
                AppId::from("org.example.Alias"),
                AppId::from("org.example.Alias.desktop"),
                AppId::from("org.example.Missing.desktop"),
                AppId::from("org.example.paint.desktop"),
                AppId::from("org.example.Paint"),
                AppId::from("org.example.paint"),
                AppId::from("org.example.PAINT"),
            ]);
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let window = state.borrow().window.clone();
        for (task_id, color, size, label, expected_original) in [
            (
                "org.example.Paint.desktop",
                (255, 0, 0),
                20,
                "full desktop id",
                true,
            ),
            ("org.example.Canvas", (0, 0, 255), 20, "plain id", true),
            (
                "org.example.Alias",
                (0, 204, 0),
                20,
                "plain lookup matching .desktop entry",
                true,
            ),
            (
                "org.example.Missing.desktop",
                (0, 0, 0),
                20,
                "missing artwork",
                false,
            ),
            (
                "org.example.Paint",
                (255, 0, 0),
                20,
                "plain alias with same-case canonical conflict",
                true,
            ),
            (
                "org.example.paint",
                (0, 0, 255),
                20,
                "plain alias resolving the lower-case canonical entry",
                true,
            ),
            (
                "org.example.PAINT",
                (0, 0, 0),
                20,
                "ambiguous folded alias",
                false,
            ),
        ] {
            let task = widget_named(root.upcast_ref(), &format!("focus:task:{task_id}"))
                .unwrap_or_else(|| panic!("missing task button for {task_id}"));
            if expected_original {
                let originals = widgets_named(&task, "app-icon:original");
                assert_eq!(
                    originals.len(),
                    1,
                    "{label} taskbar button must reuse its original artwork"
                );
                let image = originals[0]
                    .downcast_ref::<gtk4::Image>()
                    .expect("taskbar original image");
                assert_eq!(image.pixel_size(), size);
                assert!(
                    icon_has_rgb(&window, image, color),
                    "{label} taskbar artwork at {task_id} must keep its own {size} px colour"
                );
                assert!(
                    widgets_named(&task, "app-icon:fallback").is_empty(),
                    "{label} taskbar button must not also draw the fallback glyph"
                );
            } else {
                assert!(
                    widgets_named(&task, "app-icon:original").is_empty()
                        && widgets_named(&task, "app-icon:fallback").len() == 1,
                    "{label} taskbar button must fall back to the built-in glyph"
                );
            }
        }
        let canvas_task =
            widget_named(root.upcast_ref(), "focus:task:org.example.Canvas").expect("Canvas task");
        let canvas_originals = widgets_named(&canvas_task, "app-icon:original");
        let canvas_image = canvas_originals[0]
            .downcast_ref::<gtk4::Image>()
            .expect("Canvas image");
        assert!(
            !icon_has_rgb(&window, canvas_image, (255, 0, 0)),
            "plain Canvas task must not render Paint's red artwork"
        );
        let paint_task = widget_named(root.upcast_ref(), "focus:task:org.example.Paint.desktop")
            .expect("Paint task");
        let paint_originals = widgets_named(&paint_task, "app-icon:original");
        let paint_image = paint_originals[0]
            .downcast_ref::<gtk4::Image>()
            .expect("Paint image");
        assert!(
            !icon_has_rgb(&window, paint_image, (0, 0, 255)),
            "Paint task must not render Canvas's blue artwork"
        );
        let plain_paint_task = widget_named(root.upcast_ref(), "focus:task:org.example.Paint")
            .expect("plain Paint alias task");
        let plain_paint_originals = widgets_named(&plain_paint_task, "app-icon:original");
        let plain_paint_image = plain_paint_originals[0]
            .downcast_ref::<gtk4::Image>()
            .expect("plain Paint image");
        assert!(
            !icon_has_rgb(&window, plain_paint_image, (0, 0, 255)),
            "plain Paint alias task must keep its own red artwork instead of the lower-case blue entry"
        );
        let lower_paint_task = widget_named(root.upcast_ref(), "focus:task:org.example.paint")
            .expect("lower-case Paint alias task");
        let lower_paint_originals = widgets_named(&lower_paint_task, "app-icon:original");
        let lower_paint_image = lower_paint_originals[0]
            .downcast_ref::<gtk4::Image>()
            .expect("lower-case Paint image");
        assert!(
            !icon_has_rgb(&window, lower_paint_image, (255, 0, 0)),
            "lower-case Paint alias task must not borrow the upper-case red entry"
        );

        state.borrow().window.destroy();
        pump_events(1);
        let _ = std::fs::remove_file(&red);
        let _ = std::fs::remove_file(&blue);
        let _ = std::fs::remove_file(&green);
    }

    fn accent_columns_in_row(pixels: &[u32], width: i32, y: i32) -> Vec<i32> {
        let accent = rgb_key(contrast::palette(ThemeMode::Light).accent);
        (0..width)
            .filter(|&x| pixel_rgb(pixels, width, x, y) == accent)
            .collect()
    }

    fn accent_rows_in_column(pixels: &[u32], width: i32, height: i32, x: i32) -> Vec<i32> {
        let accent = rgb_key(contrast::palette(ThemeMode::Light).accent);
        (0..height)
            .filter(|&y| pixel_rgb(pixels, width, x, y) == accent)
            .collect()
    }

    struct StripExpectation {
        size: (i32, i32),
        edge: PanelEdge,
        columns: (usize, i32, i32),
        rows: (usize, i32, i32),
    }

    fn assert_preview_strip(
        window: &ApplicationWindow,
        preview: &Widget,
        context: &str,
        expected: StripExpectation,
    ) {
        let (width, height, pixels) = render_widget_pixels(window, preview);
        assert_eq!(
            (width, height),
            expected.size,
            "{context}: preview box must stay at the 1:4 viewport size"
        );
        let column_row = match expected.edge {
            PanelEdge::Top => 8,
            PanelEdge::Bottom => height - 8,
            PanelEdge::Left | PanelEdge::Right => height / 2,
        };
        let columns = accent_columns_in_row(&pixels, width, column_row);
        assert_eq!(
            columns.len(),
            expected.columns.0,
            "{context}: preview strip columns"
        );
        assert_eq!(
            (
                *columns.first().expect("accent start"),
                *columns.last().expect("accent end")
            ),
            (expected.columns.1, expected.columns.2),
            "{context}: preview strip column extent"
        );
        let row_column = match expected.edge {
            PanelEdge::Top | PanelEdge::Bottom => width / 2,
            PanelEdge::Left => 5,
            PanelEdge::Right => width - 5,
        };
        let rows = accent_rows_in_column(&pixels, width, height, row_column);
        assert_eq!(rows.len(), expected.rows.0, "{context}: preview strip rows");
        assert_eq!(
            (
                *rows.first().expect("accent top"),
                *rows.last().expect("accent bottom")
            ),
            (expected.rows.1, expected.rows.2),
            "{context}: preview strip row extent"
        );
    }

    fn assert_bottom_standard_boundary(
        root: &Widget,
        panel: &Widget,
        context: &str,
        root_pickable: bool,
    ) {
        assert_bounds(panel, root, context, (0.0, 432.0, 640.0, 48.0));
        if root_pickable {
            assert!(
                pick_hits_panel(root, panel, 320.0, 432.5),
                "{context}: hit just inside the bottom panel boundary must reach the panel"
            );
            assert!(
                !pick_hits_panel(root, panel, 320.0, 431.5),
                "{context}: hit just above the bottom panel boundary must not reach the panel"
            );
        }
    }

    fn panel_settings_checks(application: &Application) {
        let state = build_state_for_test(application, Scenario::PanelSettings);
        {
            let app = state.borrow();
            assert_eq!(app.controller.panel_preview().edge, PanelEdge::Left);
            assert_eq!(
                app.controller.panel_preview().thickness,
                PanelThickness::Thin
            );
            assert_eq!(
                app.controller.active_panel_preferences().edge,
                PanelEdge::Bottom
            );
            assert_eq!(
                app.controller.active_panel_preferences().thickness,
                PanelThickness::Standard
            );
            assert!(app.controller.panel_settings_dirty());
        }
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("underlying panel");
        assert_bottom_standard_boundary(
            root.upcast_ref(),
            &panel,
            "effective panel before candidate",
            false,
        );
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("preview");
        let preview_bounds = bounds_in(&preview, root.upcast_ref());
        assert_inside(
            preview_bounds,
            (0.0, 0.0, root.width() as f64, root.height() as f64),
            "preview box",
        );
        let window = state.borrow().window.clone();
        assert_preview_strip(
            &window,
            &preview,
            "640x480 left thin preview",
            StripExpectation {
                size: (160, 120),
                edge: PanelEdge::Left,
                columns: (10, 1, 10),
                rows: (118, 1, 118),
            },
        );

        {
            let mut app = state.borrow_mut();
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Right;
            prefs.thickness = PanelThickness::Wide;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("preview");
        let window = state.borrow().window.clone();
        assert_preview_strip(
            &window,
            &preview,
            "640x480 right wide preview",
            StripExpectation {
                size: (160, 120),
                edge: PanelEdge::Right,
                columns: (15, 144, 158),
                rows: (118, 1, 118),
            },
        );
        {
            let app = state.borrow();
            assert_eq!(
                app.controller.active_panel_preferences().edge,
                PanelEdge::Bottom,
                "previewing a candidate must not change the effective edge"
            );
            assert_eq!(
                app.controller.active_panel_preferences().thickness,
                PanelThickness::Standard,
                "previewing a candidate must not change the effective thickness"
            );
            assert!(app.controller.panel_settings_dirty());
        }
        let panel = widget_named(root.upcast_ref(), "panel").expect("underlying panel");
        assert_bottom_standard_boundary(
            root.upcast_ref(),
            &panel,
            "effective panel after candidate preview",
            false,
        );

        {
            let mut app = state.borrow_mut();
            app.controller.back();
            let active = app.controller.active_panel_preferences();
            assert_eq!(active.edge, PanelEdge::Bottom);
            assert_eq!(active.thickness, PanelThickness::Standard);
            assert_eq!(
                app.controller.panel_preview(),
                &active,
                "cancelling panel settings must discard the candidate preview"
            );
            assert!(!app.controller.panel_settings_dirty());
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("cancelled panel");
        assert_bottom_standard_boundary(root.upcast_ref(), &panel, "cancelled panel", true);

        {
            let mut app = state.borrow_mut();
            app.controller
                .open_panel_settings(FocusSource::PanelQuickSettings);
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Top;
            prefs.thickness = PanelThickness::Wide;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("preview");
        let window = state.borrow().window.clone();
        assert_preview_strip(
            &window,
            &preview,
            "640x480 top wide preview",
            StripExpectation {
                size: (160, 120),
                edge: PanelEdge::Top,
                columns: (158, 1, 158),
                rows: (15, 1, 15),
            },
        );
        {
            let mut app = state.borrow_mut();
            let error = app
                .controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, None)
                .expect_err("unconfirmed candidate must be rejected");
            assert!(
                error.contains("保留生效设置") || error.contains("没有输出确认"),
                "unexpected rejection reason: {error}"
            );
            assert!(app
                .controller
                .panel_apply_error()
                .is_some_and(
                    |reason| reason.contains("保留生效设置") || reason.contains("没有输出确认")
                ));
            assert!(!app.controller.panel_apply_results().is_empty());
            assert!(app
                .controller
                .panel_apply_results()
                .iter()
                .all(|result| !result.applied));
            assert_eq!(
                app.controller.active_panel_preferences().edge,
                PanelEdge::Bottom
            );
            assert_eq!(
                app.controller.active_panel_preferences().thickness,
                PanelThickness::Standard
            );
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let texts = label_texts(root.upcast_ref());
        assert!(
            texts
                .iter()
                .any(|text| text.contains("保留生效设置") || text.contains("没有输出确认")),
            "rendered panel settings must state the rejection reason: {texts:?}"
        );
        let panel = widget_named(root.upcast_ref(), "panel").expect("rejected panel");
        assert_bottom_standard_boundary(root.upcast_ref(), &panel, "rejected panel", false);
        {
            let mut app = state.borrow_mut();
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("rejected panel after close");
        assert_bottom_standard_boundary(
            root.upcast_ref(),
            &panel,
            "rejected panel after close",
            true,
        );

        {
            let mut app = state.borrow_mut();
            app.controller
                .open_panel_settings(FocusSource::PanelQuickSettings);
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Right;
            prefs.thickness = PanelThickness::Wide;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        confirm_panel_presentation(&state, PanelEdge::Right, PanelThickness::Wide);
        {
            let mut app = state.borrow_mut();
            app.controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, None)
                .expect("apply panel settings");
            assert!(!app.controller.panel_settings_dirty());
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("applied panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "effective panel after apply",
            (576.0, 0.0, 64.0, 480.0),
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 576.5, 240.0),
            "effective right panel must receive hits just inside its inner edge"
        );
        assert!(
            !pick_hits_panel(root.upcast_ref(), &panel, 575.5, 240.0),
            "hits outside the effective panel boundary must not reach the panel"
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 639.5, 240.0),
            "effective right panel must receive hits at the output edge"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state =
            build_state_with_options(application, Scenario::PanelSettings, 1280, 800, false);
        let root = state.borrow().root.clone();
        let window = state.borrow().window.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("wide underlying panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280 effective panel before candidate",
            (0.0, 752.0, 1280.0, 48.0),
        );
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("1280 preview");
        assert_preview_strip(
            &window,
            &preview,
            "1280x800 left thin preview",
            StripExpectation {
                size: (320, 200),
                edge: PanelEdge::Left,
                columns: (10, 1, 10),
                rows: (198, 1, 198),
            },
        );
        {
            let mut app = state.borrow_mut();
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Right;
            prefs.thickness = PanelThickness::Wide;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("1280 preview");
        let window = state.borrow().window.clone();
        assert_preview_strip(
            &window,
            &preview,
            "1280x800 right wide preview",
            StripExpectation {
                size: (320, 200),
                edge: PanelEdge::Right,
                columns: (15, 304, 318),
                rows: (198, 1, 198),
            },
        );
        let panel = widget_named(root.upcast_ref(), "panel").expect("1280 effective panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280 effective panel during preview",
            (0.0, 752.0, 1280.0, 48.0),
        );
        confirm_panel_presentation(&state, PanelEdge::Right, PanelThickness::Wide);
        {
            let mut app = state.borrow_mut();
            app.controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, None)
                .expect("apply 1280 panel settings");
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("1280 applied panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280 effective panel after apply",
            (1216.0, 0.0, 64.0, 800.0),
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 1216.5, 400.0),
            "1280 right panel must receive hits just inside its inner edge"
        );
        assert!(
            !pick_hits_panel(root.upcast_ref(), &panel, 1215.5, 400.0),
            "1280 hits outside the right panel boundary must miss"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state =
            build_state_with_options(application, Scenario::PanelSettings, 1280, 800, false);
        set_output_scale(&state, 2.0);
        let scale_condition = assert_output_scale_condition(&state, 2.0);
        assert_eq!(
            scale_condition,
            (1280.0, 800.0, 2560.0, 1600.0),
            "1280x800 logical output at scale 2.0 must cover 2560x1600 physical pixels"
        );
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("scaled effective panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280@2x effective panel before candidate",
            (0.0, 752.0, 1280.0, 48.0),
        );
        {
            let mut app = state.borrow_mut();
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("1280@2x exposed panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280@2x exposed effective panel",
            (0.0, 752.0, 1280.0, 48.0),
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 640.0, 752.5),
            "1280@2x panel must receive hits 0.5 logical px inside its boundary"
        );
        assert!(
            !pick_hits_panel(root.upcast_ref(), &panel, 640.0, 751.5),
            "1280@2x panel must not receive hits 0.5 logical px outside its boundary"
        );
        {
            let mut app = state.borrow_mut();
            app.controller
                .open_panel_settings(FocusSource::PanelQuickSettings);
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Left;
            prefs.thickness = PanelThickness::Thin;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let window = state.borrow().window.clone();
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("1280@2x preview");
        assert_preview_strip(
            &window,
            &preview,
            "1280x800@2x left thin preview",
            StripExpectation {
                size: (320, 200),
                edge: PanelEdge::Left,
                columns: (10, 1, 10),
                rows: (198, 1, 198),
            },
        );
        {
            let mut app = state.borrow_mut();
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = PanelEdge::Right;
            prefs.thickness = PanelThickness::Wide;
            app.controller.preview_panel_preferences(prefs);
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let preview = widget_named(root.upcast_ref(), "panel-preview").expect("1280@2x preview");
        assert_preview_strip(
            &window,
            &preview,
            "1280x800@2x right wide preview",
            StripExpectation {
                size: (320, 200),
                edge: PanelEdge::Right,
                columns: (15, 304, 318),
                rows: (198, 1, 198),
            },
        );
        let panel = widget_named(root.upcast_ref(), "panel").expect("1280@2x effective panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280@2x effective panel during preview",
            (0.0, 752.0, 1280.0, 48.0),
        );
        confirm_panel_presentation(&state, PanelEdge::Right, PanelThickness::Wide);
        {
            let mut app = state.borrow_mut();
            app.controller
                .apply_panel_settings(PanelApplyScope::ThisLogin, None)
                .expect("apply 1280@2x panel settings");
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("1280@2x applied panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "1280@2x effective panel after apply",
            (1216.0, 0.0, 64.0, 800.0),
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 1216.5, 400.0),
            "1280@2x right panel must receive hits just inside its inner edge"
        );
        assert!(
            !pick_hits_panel(root.upcast_ref(), &panel, 1215.5, 400.0),
            "1280@2x hits outside the right panel boundary must miss"
        );
        assert_eq!(
            assert_output_scale_condition(&state, 2.0),
            scale_condition,
            "output scale condition must stay fixed across preview and apply"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_for_test(application, Scenario::PanelSettingsPartial);
        {
            let mut app = state.borrow_mut();
            let results = app.controller.panel_apply_results();
            assert!(results.iter().any(|result| result.applied));
            assert!(results.iter().any(|result| !result.applied));
            assert!(app
                .controller
                .panel_apply_message()
                .is_some_and(|message| message.contains("部分输出")));
            assert_eq!(
                app.controller.active_panel_preferences().edge,
                PanelEdge::Left
            );
            assert_eq!(
                app.controller.active_panel_preferences().thickness,
                PanelThickness::Thin
            );
            app.controller.back();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("partial applied panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "partially applied effective panel",
            (0.0, 0.0, 44.0, 480.0),
        );
        assert!(
            pick_hits_panel(root.upcast_ref(), &panel, 43.5, 240.0),
            "partially applied left panel must receive hits just inside its inner edge"
        );
        assert!(
            !pick_hits_panel(root.upcast_ref(), &panel, 44.5, 240.0),
            "partially applied left panel must not receive hits outside its inner edge"
        );
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn reduced_motion_checks(application: &Application) {
        let state = build_state_for_test(application, Scenario::ReducedMotion);
        {
            let app = state.borrow();
            assert!(
                app.root.has_css_class("reduced-motion"),
                "the reduced-motion entry point must mark the rendered shell root"
            );
            assert!(
                !app.controller
                    .display()
                    .is_some_and(|display| display.reduce_transparency),
                "reduced motion must not be implemented as reduced transparency"
            );
        }
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn widget_opacities(widgets: &[Widget]) -> Vec<f64> {
        widgets.iter().map(Widget::opacity).collect()
    }

    fn iterate_once() {
        let context = glib::MainContext::default();
        if context.pending() {
            let _ = context.iteration(false);
        }
        std::thread::sleep(Duration::from_millis(4));
    }

    fn motion_timing_checks(application: &Application) {
        assert_eq!(theme::OVERLAY_FADE_IN_MS, 160);
        assert_eq!(theme::OVERLAY_FADE_OUT_MS, 120);
        let settle_started = Instant::now();
        while settle_started.elapsed() < Duration::from_millis(300) {
            pump_events(1);
        }

        let state = build_state_with_options(application, Scenario::Ready, 640, 480, false);
        pump_events(10);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let targets = widgets_with_class(root.upcast_ref(), "overlay-fade");
        assert_eq!(targets.len(), 2, "scrim and card are the fade targets");
        assert!(
            widget_opacities(&targets)
                .iter()
                .all(|opacity| *opacity < 0.01),
            "a normal open must begin at zero opacity: {:?}",
            widget_opacities(&targets)
        );
        let open_started = Instant::now();
        let mut open_mid = false;
        let mut open_ms = None;
        while open_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            let opacities = widget_opacities(&targets);
            if opacities
                .iter()
                .any(|opacity| *opacity > 0.05 && *opacity < 0.95)
            {
                open_mid = true;
            }
            if opacities.iter().all(|opacity| *opacity > 0.99) {
                open_ms = Some(open_started.elapsed().as_millis());
                break;
            }
        }
        let open_ms = open_ms.expect("normal overlay fade-in must complete");
        assert!(
            open_mid,
            "normal fade-in must pass through intermediate opacity, not cut immediately"
        );
        assert!(
            open_ms >= 150,
            "normal overlay fade-in must take about 160 ms, completed in {open_ms} ms"
        );

        {
            let mut app = state.borrow_mut();
            assert!(app.controller.open_notifications(FocusSource::PanelBell));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let outgoing = widgets_named(root.upcast_ref(), "transition-out");
        assert_eq!(
            outgoing.len(),
            1,
            "switching overlays must keep the old content for fade-out"
        );
        assert!(
            !outgoing[0].is_sensitive(),
            "the fading-out surface must stop receiving input immediately"
        );
        let incoming: Vec<Widget> = widgets_with_class(root.upcast_ref(), "overlay-fade")
            .into_iter()
            .filter(|widget| !is_descendant_of(widget, &outgoing[0]))
            .collect();
        assert_eq!(incoming.len(), 2);
        assert!(
            widget_opacities(&incoming)
                .iter()
                .all(|opacity| *opacity < 0.01),
            "switching overlays must fade the new surface in from zero"
        );
        let switch_started = Instant::now();
        let mut switch_saw_both = false;
        let mut switch_done = false;
        let mut switch_ms = None;
        while switch_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            let outgoing_opacity = outgoing[0].opacity();
            let incoming_opacity = incoming[0].opacity();
            if outgoing_opacity > 0.05
                && outgoing_opacity < 0.95
                && incoming_opacity > 0.05
                && incoming_opacity < 0.95
            {
                switch_saw_both = true;
            }
            if widgets_named(root.upcast_ref(), "transition-out").is_empty()
                && widget_opacities(&incoming)
                    .iter()
                    .all(|opacity| *opacity > 0.99)
            {
                switch_done = true;
                switch_ms = Some(switch_started.elapsed().as_millis());
                break;
            }
        }
        assert!(
            switch_saw_both,
            "overlay switch must overlap outgoing fade-out and incoming fade-in"
        );
        assert!(switch_done, "overlay switch must remove outgoing content");
        let switch_ms = switch_ms.expect("overlay switch finished");
        assert!(
            switch_ms >= 140,
            "overlay switch must run the 160 ms fade-in and 120 ms fade-out, finished in {switch_ms} ms"
        );

        {
            let mut app = state.borrow_mut();
            app.controller.back();
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let outgoing = widgets_named(root.upcast_ref(), "transition-out");
        assert_eq!(
            outgoing.len(),
            1,
            "closing an overlay must keep the old content for fade-out"
        );
        assert!(
            (outgoing[0].opacity() - 1.0).abs() < 0.01,
            "fade-out must start from the visible surface"
        );
        let close_started = Instant::now();
        let mut close_mid = false;
        let mut close_ms = None;
        while close_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            if widgets_named(root.upcast_ref(), "transition-out").is_empty() {
                close_ms = Some(close_started.elapsed().as_millis());
                break;
            }
            let opacity = outgoing[0].opacity();
            if opacity > 0.05 && opacity < 0.95 {
                close_mid = true;
            }
        }
        let close_ms = close_ms.expect("normal overlay fade-out must complete and detach");
        assert!(
            close_mid,
            "normal fade-out must pass through intermediate opacity"
        );
        assert!(
            close_ms >= 110,
            "normal overlay fade-out must take about 120 ms, completed in {close_ms} ms"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_with_options(application, Scenario::Ready, 640, 480, true);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        let reduced_open_started = Instant::now();
        refresh(&state);
        let root = state.borrow().root.clone();
        let reduced_open = widgets_with_class(root.upcast_ref(), "overlay-fade");
        assert_eq!(reduced_open.len(), 2);
        assert!(
            widget_opacities(&reduced_open)
                .iter()
                .all(|opacity| (*opacity - 1.0).abs() < 0.01),
            "reduced motion must cut in the overlay at full opacity"
        );
        let reduced_open_ms = reduced_open_started.elapsed().as_millis();
        {
            let mut app = state.borrow_mut();
            app.controller.back();
        }
        let reduced_close_started = Instant::now();
        refresh(&state);
        let root = state.borrow().root.clone();
        assert!(
            widgets_named(root.upcast_ref(), "transition-out").is_empty(),
            "reduced motion must cut closed content out without a transition"
        );
        let reduced_close_ms = reduced_close_started.elapsed().as_millis();
        assert_eq!(state.borrow().controller.overlay(), None);
        assert!(
            reduced_open_ms < 80 && reduced_close_ms < 80,
            "reduced motion must cut overlays without running a transition: open={reduced_open_ms} ms close={reduced_close_ms} ms"
        );
        eprintln!(
            "motion timing: normal open={open_ms}ms switch={switch_ms}ms close={close_ms}ms; reduced open={reduced_open_ms}ms close={reduced_close_ms}ms"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_for_test(application, Scenario::Ready);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let mid_started = Instant::now();
        while mid_started.elapsed() < Duration::from_millis(500) {
            iterate_once();
            if widgets_with_class(root.upcast_ref(), "overlay-fade")
                .first()
                .is_some_and(|widget| widget.opacity() > 0.0 && widget.opacity() < 1.0)
            {
                break;
            }
        }
        assert!(
            widgets_with_class(root.upcast_ref(), "overlay-fade")
                .first()
                .is_some_and(|widget| widget.opacity() > 0.0 && widget.opacity() < 1.0),
            "revocation test must begin while a fade-in is mid-transition"
        );
        {
            let mut app = state.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.locked = true;
            app.controller.apply_snapshot(snapshot);
            assert!(app.controller.blocked_reason().is_some());
            assert_eq!(app.controller.overlay(), None);
        }
        let revoked_at = Instant::now();
        refresh(&state);
        let redirect_ms = revoked_at.elapsed().as_millis();
        let root = state.borrow().root.clone();
        assert!(
            widgets_named(root.upcast_ref(), "transition-out").is_empty(),
            "revocation must withdraw old content immediately without a fade-out"
        );
        assert!(
            widgets_with_class(root.upcast_ref(), "overlay-fade").is_empty(),
            "revoked overlay must not remain as a fading surface"
        );
        assert!(
            redirect_ms < 100,
            "revocation must not wait on motion: took {redirect_ms} ms"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_with_options(application, Scenario::Ready, 640, 480, false);
        pump_events(10);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let initial_targets = widgets_with_class(root.upcast_ref(), "overlay-fade");
        let refreshed_open_started = Instant::now();
        let mut open_before_refresh = None;
        while refreshed_open_started.elapsed() < Duration::from_millis(400) {
            iterate_once();
            if let Some(target) = initial_targets.first() {
                let opacity = target.opacity();
                if opacity > 0.08 && opacity < 0.85 {
                    open_before_refresh = Some(opacity);
                    break;
                }
            }
        }
        let open_before_refresh =
            open_before_refresh.expect("fade-in must reach an intermediate opacity before refresh");
        refresh(&state);
        let refreshed_targets = widgets_with_class(root.upcast_ref(), "overlay-fade");
        assert_eq!(
            refreshed_targets.len(),
            2,
            "ordinary refresh must rebuild both fade targets"
        );
        let open_after_refresh = refreshed_targets[0].opacity();
        assert!(
            open_after_refresh > 0.05 && open_after_refresh < 0.95,
            "ordinary refresh mid fade-in must keep an intermediate opacity, got {open_after_refresh}"
        );
        assert!(
            (open_after_refresh - open_before_refresh).abs() < 0.25,
            "ordinary refresh must continue fade-in from its original start: before={open_before_refresh} after={open_after_refresh}"
        );
        let mut refreshed_open_ms = None;
        while refreshed_open_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            if widget_opacities(&refreshed_targets)
                .iter()
                .all(|opacity| *opacity > 0.98)
            {
                refreshed_open_ms = Some(refreshed_open_started.elapsed().as_millis());
                break;
            }
        }
        let refreshed_open_ms = refreshed_open_ms.expect("refreshed fade-in must complete");
        assert!(
            refreshed_open_ms >= 150,
            "refreshed fade-in must retain the ~160 ms duration, completed in {refreshed_open_ms} ms"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_with_options(application, Scenario::Ready, 640, 480, false);
        pump_events(10);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let first_targets = widgets_with_class(root.upcast_ref(), "overlay-fade");
        let first_settled = Instant::now();
        while first_settled.elapsed() < Duration::from_millis(700) {
            iterate_once();
            if widget_opacities(&first_targets)
                .iter()
                .all(|opacity| *opacity > 0.98)
            {
                break;
            }
        }
        assert!(widget_opacities(&first_targets)
            .iter()
            .all(|opacity| *opacity > 0.98));
        {
            let mut app = state.borrow_mut();
            assert!(app.controller.open_notifications(FocusSource::PanelBell));
        }
        refresh(&state);
        let refreshed_switch_started = Instant::now();
        let mut switch_both_mid = false;
        while refreshed_switch_started.elapsed() < Duration::from_millis(400) {
            iterate_once();
            let outgoing_widgets = widgets_named(root.upcast_ref(), "transition-out");
            let incoming_widgets: Vec<Widget> =
                widgets_with_class(root.upcast_ref(), "overlay-fade")
                    .into_iter()
                    .filter(|widget| {
                        outgoing_widgets
                            .first()
                            .is_none_or(|outgoing| !is_descendant_of(widget, outgoing))
                    })
                    .collect();
            if let Some(outgoing) = outgoing_widgets.first() {
                if incoming_widgets.len() == 2 {
                    let outgoing_opacity = outgoing.opacity();
                    let incoming_opacity = incoming_widgets[0].opacity();
                    if outgoing_opacity > 0.08
                        && outgoing_opacity < 0.85
                        && incoming_opacity > 0.08
                        && incoming_opacity < 0.85
                    {
                        switch_both_mid = true;
                        break;
                    }
                }
            }
        }
        assert!(
            switch_both_mid,
            "overlay switch must reach intermediate opacity on both layers before refresh"
        );
        refresh(&state);
        let outgoing_after = widgets_named(root.upcast_ref(), "transition-out");
        assert_eq!(
            outgoing_after.len(),
            1,
            "ordinary refresh must keep the outgoing surface attached during fade-out"
        );
        assert!(
            !outgoing_after[0].is_sensitive(),
            "the refreshed outgoing surface must stay insensitive"
        );
        assert!(
            outgoing_after[0].opacity() > 0.05 && outgoing_after[0].opacity() < 0.95,
            "ordinary refresh must not reset the outgoing fade-out opacity, got {}",
            outgoing_after[0].opacity()
        );
        let incoming_after: Vec<Widget> = widgets_with_class(root.upcast_ref(), "overlay-fade")
            .into_iter()
            .filter(|widget| !is_descendant_of(widget, &outgoing_after[0]))
            .collect();
        assert_eq!(
            incoming_after.len(),
            2,
            "ordinary refresh must rebuild both incoming fade targets"
        );
        assert!(
            widget_opacities(&incoming_after)
                .iter()
                .all(|opacity| *opacity > 0.05 && *opacity < 0.95),
            "ordinary refresh must not snap the incoming surface to full opacity: {:?}",
            widget_opacities(&incoming_after)
        );
        let mut refreshed_switch_ms = None;
        while refreshed_switch_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            if widgets_named(root.upcast_ref(), "transition-out").is_empty()
                && widget_opacities(&incoming_after)
                    .iter()
                    .all(|opacity| *opacity > 0.98)
            {
                refreshed_switch_ms = Some(refreshed_switch_started.elapsed().as_millis());
                break;
            }
        }
        let refreshed_switch_ms =
            refreshed_switch_ms.expect("refreshed overlay switch must complete");
        assert!(
            refreshed_switch_ms >= 140,
            "refreshed overlay switch must retain the fade timing, finished in {refreshed_switch_ms} ms"
        );
        state.borrow().window.destroy();
        pump_events(1);

        let state = build_state_with_options(application, Scenario::Ready, 640, 480, false);
        pump_events(10);
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh(&state);
        let root = state.borrow().root.clone();
        let close_targets = widgets_with_class(root.upcast_ref(), "overlay-fade");
        let close_settled = Instant::now();
        while close_settled.elapsed() < Duration::from_millis(700) {
            iterate_once();
            if widget_opacities(&close_targets)
                .iter()
                .all(|opacity| *opacity > 0.98)
            {
                break;
            }
        }
        assert!(widget_opacities(&close_targets)
            .iter()
            .all(|opacity| *opacity > 0.98));
        {
            let mut app = state.borrow_mut();
            app.controller.back();
        }
        refresh(&state);
        let refreshed_close_started = Instant::now();
        let mut close_before_refresh = None;
        while refreshed_close_started.elapsed() < Duration::from_millis(400) {
            iterate_once();
            if let Some(outgoing) = widgets_named(root.upcast_ref(), "transition-out").first() {
                let opacity = outgoing.opacity();
                if opacity > 0.08 && opacity < 0.85 {
                    close_before_refresh = Some(opacity);
                    break;
                }
            }
        }
        let close_before_refresh = close_before_refresh
            .expect("fade-out must reach an intermediate opacity before refresh");
        refresh(&state);
        let outgoing_after = widgets_named(root.upcast_ref(), "transition-out");
        assert_eq!(
            outgoing_after.len(),
            1,
            "ordinary refresh must keep the closing surface attached"
        );
        assert!(
            !outgoing_after[0].is_sensitive(),
            "the closing surface must remain insensitive after refresh"
        );
        let close_after_refresh = outgoing_after[0].opacity();
        assert!(
            close_after_refresh > 0.05 && close_after_refresh < 0.95,
            "ordinary refresh mid fade-out must keep an intermediate opacity, got {close_after_refresh}"
        );
        assert!(
            (close_after_refresh - close_before_refresh).abs() < 0.25,
            "ordinary refresh must continue fade-out from its original start: before={close_before_refresh} after={close_after_refresh}"
        );
        let mut refreshed_close_ms = None;
        while refreshed_close_started.elapsed() < Duration::from_millis(1200) {
            iterate_once();
            if widgets_named(root.upcast_ref(), "transition-out").is_empty() {
                refreshed_close_ms = Some(refreshed_close_started.elapsed().as_millis());
                break;
            }
        }
        let refreshed_close_ms =
            refreshed_close_ms.expect("refreshed fade-out must complete and detach");
        assert!(
            refreshed_close_ms >= 110,
            "refreshed fade-out must retain the ~120 ms duration, completed in {refreshed_close_ms} ms"
        );
        eprintln!(
            "ordinary-refresh motion timing: fade-in={refreshed_open_ms}ms switch={refreshed_switch_ms}ms fade-out={refreshed_close_ms}ms"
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
