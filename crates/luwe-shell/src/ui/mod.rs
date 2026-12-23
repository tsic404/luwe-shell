pub mod controls;
pub mod overlays;
pub mod shell2;
pub mod widgets;

use std::cell::RefCell;
use std::collections::BTreeMap;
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
use luwe_shell_core::architecture::assembly::{DefaultAssembly, QuickTriggerBinding};
use luwe_shell_core::architecture::config::UserProfile;
use luwe_shell_core::architecture::geometry::TaskbarGroupLayout;
use luwe_shell_core::architecture::login_input::{
    Context, LoginAction, ObjectId, PanelHostTarget, Rect as LoginRect,
};
use luwe_shell_core::architecture::runtime::{MultiOutputRuntime, SeatTopology};
use luwe_shell_core::contrast;
use luwe_shell_core::format::{self, FormattedClock};
use luwe_shell_core::ids::AppId;
use luwe_shell_core::model::{DisplayPreferences, PanelEdge, SharingMode, Size, ThemeMode};
use luwe_shell_core::panel::{self, TaskGroup};
use luwe_shell_core::quick;
use luwe_shell_core::shell::{FocusRequest, FocusSource, Overlay as ShellOverlay, ShellController};

use crate::capture::{CaptureAdapter, CaptureProvider};
use crate::config::{Scenario, UiConfig};
use crate::demo;
use crate::formal;
use crate::icons::{self, Icon};
use crate::login_source::{LoginRuntime, StartupInput};
use crate::panel_wayland::PanelAttachOutcome;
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
    /// Original primary-window root retained for the unverified local
    /// fallback while formal output surfaces live in their own windows.
    pub local_root: GtkBox,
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
    pub shell2: Option<shell2::Shell2State>,
    pub assembly: Option<DefaultAssembly>,
    pub capture: Option<CaptureAdapter>,
    pub profile_file: formal::ProfileLoad,
    /// Output whose brightness card shows its in-card adjustment detail.
    pub brightness_editing: Option<String>,
    /// Quick-scroll offset from before the brightness detail opened.
    brightness_return_offset: Option<f64>,
    /// Verified Seatloom output frames supplied by the formal startup seam.
    pub verified_outputs: BTreeMap<String, Size>,
    /// Formal login input (C-218–C-222); `None` only for explicit demo
    /// fixtures or the screenshot capture path.
    pub login: Option<LoginRuntime>,
    /// Current verified projection from the formal login state.
    pub login_outputs:
        BTreeMap<String, luwe_shell_core::architecture::login_input::VerifiedOutputFacts>,
    /// True when the formal login has no verified output facts.
    pub login_unverified: bool,
    /// True when the formal login has a verified empty output view.
    pub login_verified_empty: bool,
    /// Presentation surfaces mounted for the current runtime output instances,
    /// keyed by output and native member window. `window = None` is the
    /// output's desktop surface; `Some` is one panel member Window.
    pub surfaces: BTreeMap<HostKey, SurfaceInstance>,
    /// Host whose presentation surface is currently displayed.
    pub active_host: Option<HostKey>,
    /// Output for which the last refresh rendered the active page.
    rendered_surface: Option<String>,
    /// Host holding one presentation page per mounted output.
    pub surface_host: GtkBox,
    /// Persistent Core runtime so instance generations survive topology updates
    /// and reconnect allocates a fresh instance for the returning output.
    pub output_runtime: Option<MultiOutputRuntime>,
    pub output_runtime_topology: Option<SeatTopology>,
    /// Per-output quick-settings popup instances, keyed by output ID.
    pub quick_instances: BTreeMap<String, QuickPopupInstance>,
    /// Output whose quick-settings instance is currently presented.
    pub active_quick_output: Option<String>,
    /// Focus key restored while switching between output instances.
    pub focus_override: Option<String>,
    /// Path typed into the editor's save-as recovery field.
    pub save_as_path: String,
    last_allocated_size: (i32, i32),
    caption_height: i32,
    overlay_motion: Rc<RefCell<OverlayMotion>>,
    self_ref: std::rc::Weak<RefCell<AppState>>,
    destroyed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickPopupInstance {
    pub binding: QuickTriggerBinding,
    pub stack: Vec<ShellOverlay>,
    pub focus: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HostKey {
    pub output_id: String,
    pub window: Option<ObjectId>,
}

impl HostKey {
    pub fn desktop(output_id: impl Into<String>) -> Self {
        Self {
            output_id: output_id.into(),
            window: None,
        }
    }

    pub fn member(output_id: impl Into<String>, window: ObjectId) -> Self {
        Self {
            output_id: output_id.into(),
            window: Some(window),
        }
    }
}

/// One presentation surface mounted for an authorized output or member
/// Window. The mounted page and trigger entry belong to this host instance.
pub struct SurfaceInstance {
    pub host: HostKey,
    pub surface_output: String,
    pub binding: Option<QuickTriggerBinding>,
    pub page: GtkBox,
    /// Native host window for formal login surfaces. `None` only in demo
    /// mode where pages share the primary application window.
    pub window: Option<gtk4::Window>,
    pub member: Option<PanelHostTarget>,
    pub output_generation: Option<String>,
    pub panel_wayland: Option<luwe_shell_core::architecture::login_input::Endpoint>,
}

/// The output and trigger binding a rendered panel/entry belongs to. Every
/// entry widget captures its own binding instead of reading a single
/// startup-selected value.
#[derive(Clone, Debug)]
pub struct SurfaceView {
    pub output_id: String,
    pub binding: Option<QuickTriggerBinding>,
    pub host: Option<HostKey>,
    pub panel_window: Option<ObjectId>,
    pub member_rect: Option<LoginRect>,
}

impl AppState {
    /// The logical size actually allocated to the shell surface. Breakpoints
    /// are judged from this value, not from the startup configuration.
    pub(super) fn allocated_surface_size(&self) -> luwe_shell_core::model::Size {
        let (mut width, mut height) = observed_surface_size(self);
        if width <= 0 || height <= 0 {
            width = self.config.width;
            height = self.config.height;
        }
        let caption = if self.config.caption && self.caption_height > 0 {
            self.caption_height
        } else {
            0
        };
        luwe_shell_core::model::Size::new(
            f64::from(width.max(1)),
            f64::from((height - caption).max(1)),
        )
    }
}

fn observed_surface_size(app: &AppState) -> (i32, i32) {
    let window = active_host_window(app);
    let (surface_w, surface_h) = window
        .as_ref()
        .and_then(|window| window.surface())
        .map(|surface| (surface.width(), surface.height()))
        .unwrap_or((0, 0));
    let (window_w, window_h) = window
        .as_ref()
        .map(|window| (window.width(), window.height()))
        .unwrap_or((0, 0));
    (
        app.root.width().max(window_w).max(surface_w),
        app.root.height().max(window_h).max(surface_h),
    )
}

fn active_host_window(app: &AppState) -> Option<gtk4::Window> {
    if let Some(output_id) = app.active_host.as_ref().map(|host| &host.output_id) {
        if let Some(surface) = app.surfaces.get(&HostKey::desktop(output_id.clone())) {
            if let Some(window) = &surface.window {
                return Some(window.clone());
            }
        }
    }
    Some(app.window.clone().upcast())
}

pub(crate) fn active_output_id(app: &AppState) -> Option<&str> {
    app.active_host.as_ref().map(|host| host.output_id.as_str())
}

pub(crate) fn desktop_surfaces<'a>(
    app: &'a AppState,
) -> impl Iterator<Item = (&'a HostKey, &'a SurfaceInstance)> + 'a {
    app.surfaces
        .iter()
        .filter(|(_, surface)| surface.member.is_none())
}

pub(crate) fn panel_member_surfaces<'a>(
    app: &'a AppState,
) -> impl Iterator<Item = (&'a HostKey, &'a SurfaceInstance)> + 'a {
    app.surfaces
        .iter()
        .filter(|(_, surface)| surface.member.is_some())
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

pub fn run(startup: StartupInput) -> Result<(), String> {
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
    let startup_slot = Rc::new(RefCell::new(Some(startup)));
    application.connect_activate(move |application| {
        let Some(startup) = startup_slot.borrow_mut().take() else {
            return;
        };
        if let Err(error) = build_window(application, &activate_config, startup, &activate_outcome)
        {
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

/// The formal desktop scenarios are instantiated from the frozen default
/// assembly (M-201/M-202): unknown providers become local placeholders and
/// never block the rest of the desktop (AC-200). Fixture scenarios keep
/// their scripted demo snapshots.
fn initial_shell(
    scenario: Scenario,
    mut profile_file: formal::ProfileLoad,
    startup_outputs: Option<&[formal::VerifiedOutput]>,
    capture_provider: Option<Box<dyn CaptureProvider>>,
) -> (
    ShellController,
    Option<DefaultAssembly>,
    shell2::Shell2State,
    formal::ProfileLoad,
    Option<CaptureAdapter>,
    Vec<formal::VerifiedOutput>,
) {
    if formal::is_formal_scenario(scenario) {
        let prepare = |profile: &UserProfile, provider: Option<Box<dyn CaptureProvider>>| {
            match startup_outputs {
                Some(outputs) => formal::prepare_with_startup_inputs(
                    profile,
                    1,
                    demo::formal_read_model(1),
                    outputs,
                    provider,
                ),
                None => formal::prepare(profile, 1),
            }
        };
        match prepare(&profile_file.profile, capture_provider) {
            Ok(mut formal) => {
                formal::apply_scenario_display(&mut formal.controller, scenario);
                (
                    formal.controller,
                    Some(formal.assembly),
                    formal.shell2,
                    profile_file,
                    Some(formal.capture),
                    formal.verified_outputs,
                )
            }
            Err(errors) => {
                let error = errors.join("；");
                profile_file = formal::ProfileLoad::unreadable(
                    profile_file.path.clone(),
                    match profile_file.error {
                        Some(previous) => format!("{previous}；{error}"),
                        None => error,
                    },
                );
                match prepare(&UserProfile::default(), None) {
                    Ok(mut fallback) => {
                        formal::apply_scenario_display(&mut fallback.controller, scenario);
                        (
                            fallback.controller,
                            Some(fallback.assembly),
                            fallback.shell2,
                            profile_file,
                            Some(fallback.capture),
                            fallback.verified_outputs,
                        )
                    }
                    Err(default_errors) => {
                        let mut controller = ShellController::new();
                        controller.report_error(default_errors.join("；"));
                        (
                            controller,
                            None,
                            shell2::Shell2State::new(),
                            profile_file,
                            None,
                            Vec::new(),
                        )
                    }
                }
            }
        }
    } else {
        let mut controller = ShellController::new();
        demo::configure(&mut controller, scenario);
        (
            controller,
            None,
            shell2::Shell2State::new(),
            profile_file,
            None,
            Vec::new(),
        )
    }
}

pub(crate) struct WindowOptions {
    pub install_stylesheet: bool,
    pub install_timer: bool,
    pub schedule_output: bool,
    pub test_mode: bool,
    pub capture_outcome: Rc<RefCell<Option<String>>>,
}

fn build_window(
    application: &Application,
    config: &Rc<UiConfig>,
    startup: StartupInput,
    capture_outcome: &Rc<RefCell<Option<String>>>,
) -> Result<(), String> {
    let profile_file = formal::load_profile_for_config(config);
    if let Some(error) = &profile_file.error {
        eprintln!("luwe-shell: {error}");
    }
    let options = WindowOptions {
        install_stylesheet: true,
        install_timer: true,
        schedule_output: true,
        test_mode: false,
        capture_outcome: Rc::clone(capture_outcome),
    };
    let _state = build_window_state(
        application,
        config.as_ref().clone(),
        profile_file,
        startup,
        options,
    )?;
    Ok(())
}

fn build_window_state(
    application: &Application,
    config: UiConfig,
    mut profile_file: formal::ProfileLoad,
    startup: StartupInput,
    options: WindowOptions,
) -> Result<Rc<RefCell<AppState>>, String> {
    let scenario = config.scenario;
    let (mut controller, assembly, mut session, profile_file, capture, verified_outputs, login) =
        match startup {
            StartupInput::Login(runtime) => {
                let build_capture = || CaptureAdapter::new(runtime.capture_provider());
                if formal::is_formal_scenario(scenario) {
                    let result = formal::prepare_with_login_state(
                        &profile_file.profile,
                        1,
                        demo::formal_read_model(1),
                        &runtime.state,
                        build_capture(),
                    );
                    match result {
                        Ok(mut formal_shell) => {
                            formal::apply_scenario_display(&mut formal_shell.controller, scenario);
                            (
                                formal_shell.controller,
                                Some(formal_shell.assembly),
                                formal_shell.shell2,
                                profile_file,
                                Some(formal_shell.capture),
                                Vec::new(),
                                Some(runtime),
                            )
                        }
                        Err(errors) => {
                            let error = errors.join("；");
                            let path = profile_file.path.clone();
                            let previous = profile_file.error.take();
                            profile_file = formal::ProfileLoad::unreadable(
                                path,
                                match previous {
                                    Some(previous) => format!("{previous}；{error}"),
                                    None => error,
                                },
                            );
                            match formal::prepare_with_login_state(
                                &UserProfile::default(),
                                1,
                                demo::formal_read_model(1),
                                &runtime.state,
                                build_capture(),
                            ) {
                                Ok(mut fallback) => {
                                    formal::apply_scenario_display(
                                        &mut fallback.controller,
                                        scenario,
                                    );
                                    (
                                        fallback.controller,
                                        Some(fallback.assembly),
                                        fallback.shell2,
                                        profile_file,
                                        Some(fallback.capture),
                                        Vec::new(),
                                        Some(runtime),
                                    )
                                }
                                Err(default_errors) => {
                                    let mut controller = ShellController::new();
                                    controller.report_error(default_errors.join("；"));
                                    (
                                        controller,
                                        None,
                                        shell2::Shell2State::new(),
                                        profile_file,
                                        None,
                                        Vec::new(),
                                        Some(runtime),
                                    )
                                }
                            }
                        }
                    }
                } else {
                    let mut controller = ShellController::new();
                    demo::configure(&mut controller, scenario);
                    (
                        controller,
                        None,
                        shell2::Shell2State::new(),
                        profile_file,
                        Some(build_capture()),
                        Vec::new(),
                        Some(runtime),
                    )
                }
            }
            StartupInput::Demo {
                outputs,
                width_override,
                capture_provider,
            } => {
                let startup_outputs = if formal::is_formal_scenario(scenario) {
                    match outputs {
                        Some(value) => Some(value),
                        None => {
                            let snapshot = demo::formal_read_model(1);
                            let mut outputs = demo::fixture_login_outputs(&snapshot);
                            if width_override {
                                if let Some(first) = outputs.first_mut() {
                                    first.logical_size = Size::new(
                                        f64::from(config.width),
                                        f64::from(config.height),
                                    );
                                }
                            }
                            Some(outputs)
                        }
                    }
                } else {
                    None
                };
                let (controller, assembly, session, profile_file, capture, verified_outputs) =
                    initial_shell(
                        scenario,
                        profile_file,
                        startup_outputs.as_deref(),
                        capture_provider,
                    );
                (
                    controller,
                    assembly,
                    session,
                    profile_file,
                    capture,
                    verified_outputs,
                    None,
                )
            }
        };
    let snapshot_theme = controller
        .display()
        .map(|display| display.theme)
        .unwrap_or(ThemeMode::Light);
    session.editor_visible = scenario == Scenario::Shell2Editor;
    if scenario == Scenario::Shell2Playground {
        session.playground = Some(session.editor.open_playground());
        session.playground_visible = true;
    }
    let shell2 = Some(session);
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
    if options.test_mode && scenario == Scenario::Recovery {
        demo::recover(&mut controller);
        controller.push_toast("已恢复当前状态", true);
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
    if options.install_stylesheet {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&theme::stylesheet(&display_prefs));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let window = ApplicationWindow::builder()
        .application(application)
        .title("LUWE Shell")
        .default_width(config.width)
        .default_height(config.height)
        .build();
    if options.test_mode || config.screenshot_dir.is_some() {
        window.set_size_request(config.width, config.height);
    }
    let surface_host = GtkBox::new(Orientation::Vertical, 0);
    surface_host.set_hexpand(true);
    surface_host.set_vexpand(true);
    window.set_child(Some(&surface_host));
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("shell-root");
    root.set_hexpand(true);
    root.set_vexpand(true);
    if config.reduced_motion {
        root.add_css_class("reduced-motion");
    }

    let (calendar_year, calendar_month) = current_calendar_month(&controller);
    let base_now = controller.now();
    let mut login_outputs = BTreeMap::new();
    let mut login_unverified = false;
    let mut login_verified_empty = false;
    if let Some(login_runtime) = &login {
        for facts in login_runtime.state.verified_outputs() {
            login_outputs.insert(facts.output_id().to_string(), facts);
        }
        login_unverified = !login_runtime.state.has_verified_scope();
        login_verified_empty = login_runtime.state.has_verified_empty();
    }
    let local_root = root.clone();
    let state = Rc::new(RefCell::new(AppState {
        config: config.clone(),
        scenario,
        controller,
        theme: effective_theme,
        sdk: Vec::new(),
        root,
        local_root,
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
        capture_outcome: Rc::clone(&options.capture_outcome),
        started_at: Instant::now(),
        base_now,
        content: None,
        presented_overlay: None,
        brightness_editing: None,
        brightness_return_offset: None,
        has_rendered: false,
        shell2,
        assembly,
        capture,
        verified_outputs: verified_outputs
            .into_iter()
            .map(|fact| (fact.output_id, fact.logical_size))
            .collect(),
        login,
        login_outputs,
        login_unverified,
        login_verified_empty,
        surfaces: BTreeMap::new(),
        active_host: None,
        rendered_surface: None,
        surface_host,
        output_runtime: None,
        output_runtime_topology: None,
        quick_instances: BTreeMap::new(),
        active_quick_output: None,
        focus_override: None,
        save_as_path: String::new(),
        profile_file,
        last_allocated_size: (0, 0),
        caption_height: 0,
        overlay_motion: Rc::new(RefCell::new(OverlayMotion::default())),
        self_ref: std::rc::Weak::new(),
        destroyed: false,
    }));
    state.borrow_mut().self_ref = Rc::downgrade(&state);

    install_key_controller(window.upcast_ref::<gtk4::Window>(), &state, None);
    install_map_focus(window.upcast_ref::<gtk4::Window>(), &state);
    install_allocation_observer(window.upcast_ref::<gtk4::Window>(), &state);
    {
        let mut app = state.borrow_mut();
        shell2::sync_quick_instances(&mut app);
    }
    let present_primary = {
        let app = state.borrow();
        app.login.is_none() || app.surfaces.is_empty()
    };
    if present_primary {
        window.present();
    }
    refresh(&state);
    if state.borrow().login.is_some() && poll_login_runtime(&state) {
        refresh(&state);
    }
    if options.install_timer {
        install_poll_timer(&state);
    }
    if options.test_mode {
        drain_main_events(10);
    }
    if options.schedule_output {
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
            glib::timeout_add_local_once(Duration::from_millis(800), move || {
                capture_and_finish(&state);
            });
        }
    }

    Ok(state)
}

fn drain_main_events(iterations: usize) {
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

fn poll_login_runtime(state: &Rc<RefCell<AppState>>) -> bool {
    let (changed, attaches) = {
        let mut app = state.borrow_mut();
        let AppState {
            login, assembly, ..
        } = &mut *app;
        let Some(login) = login.as_mut() else {
            return false;
        };
        let mut changed = login.poll();
        if let Some(assembly) = assembly.as_ref() {
            changed |= login.plan_and_dispatch(assembly);
        }
        let attaches = login.take_attaches();
        (changed, attaches)
    };
    let mut attached_any = false;
    for action in attaches {
        let LoginAction::AttachHost {
            scope,
            output_id,
            window,
            host,
            binding_id,
            panel_wayland,
        } = &action
        else {
            continue;
        };
        let target = {
            let app = state.borrow();
            let Some(login) = app.login.as_ref() else {
                break;
            };
            let Some(assembly) = app.assembly.as_ref() else {
                break;
            };
            login
                .state
                .host_targets_for_output(output_id, assembly)
                .into_iter()
                .find(|candidate| &candidate.window == window)
        };
        let Some(target) = target else {
            let mut app = state.borrow_mut();
            if let Some(login) = app.login.as_mut() {
                login.state.apply_attach_failure(
                    scope,
                    output_id,
                    window,
                    luwe_shell_core::architecture::login_input::Reason::NotAvailable,
                );
            }
            let key = HostKey::member(output_id.clone(), window.clone());
            if let Some(old) = app.surfaces.remove(&key) {
                if let Some(old_window) = old.window {
                    old_window.destroy();
                }
            }
            attached_any = true;
            continue;
        };
        let current_panel = {
            let app = state.borrow();
            app.login
                .as_ref()
                .and_then(|login| login.state.panel_wayland_for_output(output_id))
        };
        if current_panel.as_ref() != Some(panel_wayland) {
            let mut app = state.borrow_mut();
            if let Some(login) = app.login.as_mut() {
                login.state.apply_attach_failure(
                    scope,
                    output_id,
                    window,
                    luwe_shell_core::architecture::login_input::Reason::StaleGeneration,
                );
            }
            if let Some(old) = app
                .surfaces
                .remove(&HostKey::member(output_id.clone(), window.clone()))
            {
                if let Some(old_window) = old.window {
                    old_window.destroy();
                }
            }
            attached_any = true;
            continue;
        }
        let display = {
            let mut app = state.borrow_mut();
            let Some(login) = app.login.as_mut() else {
                break;
            };
            let display = login.source.borrow_mut().panel_display(panel_wayland);
            display
        };
        let _outcome = if let Some(display) = display {
            let (page, gt_window) = {
                let width = target.rect.width.max(1) as i32;
                let height = target.rect.height.max(1) as i32;
                let page = GtkBox::new(Orientation::Vertical, 0);
                page.set_widget_name(&format!("surface:{output_id}:{}", target.window));
                page.add_css_class("panel-member-root");
                page.set_hexpand(true);
                page.set_vexpand(true);
                let window_title = format!("LUWE Panel {} — {output_id}", target.window);
                let gt_window = gtk4::Window::builder()
                    .title(window_title)
                    .default_width(width)
                    .default_height(height)
                    .build();
                if let Some(state_ref) = state.borrow().self_ref.upgrade() {
                    install_host_window(&gt_window, &state_ref, output_id.clone());
                }
                gt_window.set_display(&display);
                gt_window.set_default_size(width, height);
                gt_window.set_size_request(width, height);
                gt_window.set_child(Some(&page));
                gtk4::prelude::WidgetExt::realize(&gt_window);
                (page, gt_window)
            };
            let surface = gt_window.surface();
            if surface.is_none() || gt_window.is_mapped() {
                let mut app = state.borrow_mut();
                if let Some(login) = app.login.as_mut() {
                    login.state.apply_attach_failure(
                        scope,
                        output_id,
                        window,
                        luwe_shell_core::architecture::login_input::Reason::NotReady,
                    );
                }
                gt_window.destroy();
                attached_any = true;
                continue;
            }
            let outcome = {
                let app = state.borrow();
                let Some(login) = app.login.as_ref() else {
                    gt_window.destroy();
                    break;
                };
                let outcome = login.source.borrow_mut().attach_host(
                    scope,
                    output_id,
                    window,
                    host,
                    binding_id,
                    panel_wayland,
                    surface.as_ref(),
                );
                outcome
            };
            if outcome == PanelAttachOutcome::Attached {
                let mut app = state.borrow_mut();
                let key = HostKey::member(output_id.clone(), window.clone());
                if let Some(old) = app.surfaces.remove(&key) {
                    if let Some(old_window) = old.window {
                        old_window.destroy();
                    }
                }
                let binding = app
                    .surfaces
                    .get(&HostKey::desktop(output_id.clone()))
                    .and_then(|surface| surface.binding.clone());
                let output_generation = app
                    .login_outputs
                    .get(output_id.as_str())
                    .map(|facts| facts.output.output.generation.as_str().to_string());
                gt_window.present();
                app.surfaces.insert(
                    key.clone(),
                    SurfaceInstance {
                        host: key,
                        surface_output: output_id.clone(),
                        binding,
                        page,
                        window: Some(gt_window),
                        member: Some(target),
                        output_generation,
                        panel_wayland: Some(panel_wayland.clone()),
                    },
                );
            } else {
                gt_window.destroy();
                let mut app = state.borrow_mut();
                if let Some(login) = app.login.as_mut() {
                    let reason = match &outcome {
                        PanelAttachOutcome::Denied(_) => {
                            luwe_shell_core::architecture::login_input::Reason::NotAuthorized
                        }
                        _ => luwe_shell_core::architecture::login_input::Reason::NotReady,
                    };
                    login
                        .state
                        .apply_attach_failure(scope, output_id, window, reason);
                }
                if let Some(old) = app
                    .surfaces
                    .remove(&HostKey::member(output_id.clone(), window.clone()))
                {
                    if let Some(old_window) = old.window {
                        old_window.destroy();
                    }
                }
            }
            outcome
        } else {
            let mut app = state.borrow_mut();
            if let Some(login) = app.login.as_mut() {
                login.state.apply_attach_failure(
                    scope,
                    output_id,
                    window,
                    luwe_shell_core::architecture::login_input::Reason::NotReady,
                );
            }
            if let Some(old) = app
                .surfaces
                .remove(&HostKey::member(output_id.clone(), window.clone()))
            {
                if let Some(old_window) = old.window {
                    old_window.destroy();
                }
            }
            PanelAttachOutcome::Unavailable
        };
        attached_any = true;
    }
    let mut applied = false;
    {
        let mut app = state.borrow_mut();
        let AppState {
            login,
            controller,
            login_outputs,
            login_unverified,
            login_verified_empty,
            assembly,
            ..
        } = &mut *app;
        let Some(login) = login.as_ref() else {
            crate::panel_wayland::sync_panel_displays(&[]);
            return changed || attached_any;
        };
        if let Some(assembly) = assembly.as_ref() {
            if formal::apply_login_state(controller, &login.state, assembly) {
                applied = true;
            }
        }
        let new_outputs: BTreeMap<_, _> = login
            .state
            .verified_outputs()
            .into_iter()
            .map(|facts| (facts.output_id().to_string(), facts))
            .collect();
        let new_unverified = !login.state.has_verified_scope();
        let new_empty = login.state.has_verified_empty();
        if new_outputs.len() != login_outputs.len()
            || new_unverified != *login_unverified
            || new_empty != *login_verified_empty
            || new_outputs
                .iter()
                .any(|(id, facts)| login_outputs.get(id) != Some(facts))
        {
            *login_outputs = new_outputs;
            *login_unverified = new_unverified;
            *login_verified_empty = new_empty;
            applied = true;
        }
    }
    let panel_endpoints: Vec<luwe_shell_core::architecture::login_input::Endpoint> = {
        let app = state.borrow();
        app.login
            .as_ref()
            .and_then(|login| login.state.startup())
            .map(|startup| {
                startup
                    .seats
                    .iter()
                    .filter_map(|seat| match &seat.host {
                        luwe_shell_core::architecture::login_input::Availability::Bound {
                            value,
                        } => value.panel_wayland.bound().cloned(),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    crate::panel_wayland::sync_panel_displays(&panel_endpoints);
    changed || applied || attached_any
}

/// Drives non-blocking SDK, capture and clock updates from the GTK main loop.
/// Capture receipts are pulled here instead of depending on a render pass, so
/// a delayed provider receipt reaches the UI without another click. When the
/// session ends the old capture binding is dropped and no further events are
/// polled.
fn install_poll_timer(state: &Rc<RefCell<AppState>>) {
    let timer_state = Rc::downgrade(state);
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let Some(state) = timer_state.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if state.borrow().destroyed {
            return glib::ControlFlow::Break;
        }
        let login_changed = poll_login_runtime(&state);
        let sdk_changed = controls::poll(&state);
        let changed = {
            let mut app = state.borrow_mut();
            if app.capture.is_some() && app.controller.snapshot().is_none() {
                app.capture = None;
            }
            let context = active_capture_context(&app);
            let capture_changed = if app.controller.snapshot().is_some() {
                let AppState {
                    capture,
                    controller,
                    ..
                } = &mut *app;
                capture
                    .as_mut()
                    .is_some_and(|capture| capture.sync(controller, context.as_ref()))
            } else {
                false
            };
            let elapsed = app.started_at.elapsed().as_millis() as i64;
            let now = app.base_now + chrono::Duration::milliseconds(elapsed);
            let before_toasts = app.controller.active_toasts().len();
            let expired = app.controller.tick(now);
            let after_toasts = app.controller.active_toasts().len();
            capture_changed || !expired.is_empty() || before_toasts != after_toasts
        };
        if login_changed || sdk_changed || changed {
            queue_refresh(&state);
        }
        glib::ControlFlow::Continue
    });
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
            if state.borrow().destroyed || state.borrow().root.root().is_none() {
                return;
            }
            refresh(&state);
        });
    }
}

fn active_capture_context(app: &AppState) -> Option<Context> {
    app.active_host
        .as_ref()
        .and_then(|host| app.login_outputs.get(&host.output_id))
        .map(|facts| facts.scope.context.clone())
        .or_else(|| {
            app.login
                .as_ref()
                .and_then(|login| login.state.startup())
                .and_then(|startup| startup.seats.first())
                .map(|seat| seat.context.clone())
        })
}

/// Detaches a widget that was parented through a container caching its child
/// slot (GtkOverlay): unparenting it directly would leave that slot dangling.
pub(super) fn detach_overlay_widget(widget: &Widget) {
    let Some(parent) = widget.parent() else {
        return;
    };
    if let Some(overlay) = parent.downcast_ref::<Overlay>() {
        if overlay.child().as_ref() == Some(widget) {
            overlay.set_child(None::<&Widget>);
        } else {
            overlay.remove_overlay(widget);
        }
        return;
    }
    widget.unparent();
}

fn refresh(state: &Rc<RefCell<AppState>>) {
    let root = {
        let mut app = state.borrow_mut();
        shell2::sync_quick_instances(&mut app);
        let mapped_brightness =
            shell2::brightness_for_trigger(&app).map(|brightness| brightness.output_id.to_string());
        if app.brightness_editing.as_deref() != mapped_brightness.as_deref() {
            if app.brightness_editing.is_some() {
                app.brightness_return_offset = None;
            }
            app.brightness_editing = None;
        }
        let login_mode = app.login.is_some();
        let active_output = app.active_host.as_ref().map(|host| host.output_id.clone());
        if login_mode && active_output.is_some() {
            if app.window.is_visible() {
                app.window.set_visible(false);
            }
        } else if login_mode && !app.window.is_visible() {
            app.window.present();
        }
        if login_mode && active_output.is_none() {
            app.root = app.local_root.clone();
            if app.local_root.parent().is_none() {
                app.surface_host.append(&app.local_root);
            }
        }
        let previous_root = app.root.clone();
        if let Some(page) = active_output
            .as_ref()
            .and_then(|output_id| app.surfaces.get(&HostKey::desktop(output_id.clone())))
            .map(|surface| surface.page.clone())
        {
            app.root = page;
        }
        let active_key = active_output
            .as_ref()
            .map(|output_id| format!("{output_id}:desktop"))
            .unwrap_or_default();
        if app.rendered_surface.as_deref() != Some(active_key.as_str()) {
            if !login_mode {
                if app.surfaces.is_empty() {
                    if app.root.parent().is_none() {
                        app.surface_host.append(&app.root);
                    }
                } else if app
                    .surfaces
                    .values()
                    .all(|surface| surface.page != previous_root)
                    && previous_root.parent().is_some()
                {
                    app.surface_host.remove(&previous_root);
                }
            }
            if let Some(old) = app.content.take() {
                if old.parent().is_some() {
                    detach_overlay_widget(old.upcast_ref());
                }
            }
            app.presented_overlay = None;
            app.has_rendered = false;
            app.overlay_motion.borrow_mut().fade_in_started = None;
            app.overlay_motion.borrow_mut().fade_out = None;
            app.rendered_surface = Some(active_key.clone());
        }
        let active_view = SurfaceView {
            output_id: active_output.clone().unwrap_or_default(),
            binding: active_output
                .as_ref()
                .and_then(|output_id| app.surfaces.get(&HostKey::desktop(output_id.clone())))
                .and_then(|surface| surface.binding.clone()),
            host: active_output
                .as_ref()
                .map(|output_id| HostKey::desktop(output_id.clone())),
            panel_window: None,
            member_rect: None,
        };
        if app.config.caption {
            let mut child = app.root.first_child();
            while let Some(widget) = child {
                if widget.has_css_class("caption-bar") {
                    let (_, height, _max_height, _baseline) =
                        widget.measure(gtk4::Orientation::Vertical, -1);
                    if height > 0 {
                        app.caption_height = height;
                    }
                    break;
                }
                child = widget.next_sibling();
            }
        }
        let request = app.controller.take_focus_request();
        let previous = focused_key(previous_root.upcast_ref());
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
        let previous_quick_offset = widget_by_name(previous_root.upcast_ref(), "quick-scroll")
            .and_then(|widget| widget.downcast::<gtk4::ScrolledWindow>().ok())
            .map(|scroller| scroller.vadjustment().value())
            .unwrap_or(0.0);
        if let Some(old) = &old_content {
            if old.parent().is_some() {
                detach_overlay_widget(old.upcast_ref());
            }
        }
        let (alloc_w, alloc_h) = observed_surface_size(&app);
        if alloc_w > 0 && alloc_h > 0 {
            app.last_allocated_size = (alloc_w, alloc_h);
        }
        let overlay_motion = Rc::clone(&app.overlay_motion);
        {
            let mut motion = overlay_motion.borrow_mut();
            motion.generation += 1;
            if immediate {
                if let Some(previous) = motion.fade_out.take() {
                    if previous.content.parent().is_some() {
                        detach_overlay_widget(previous.content.upcast_ref());
                    }
                }
                motion.fade_in_started = None;
            } else if overlay_changed {
                if let Some(previous) = motion.fade_out.take() {
                    if previous.content.parent().is_some() {
                        detach_overlay_widget(previous.content.upcast_ref());
                    }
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
                        if previous.content.parent().is_some() {
                            detach_overlay_widget(previous.content.upcast_ref());
                        }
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
            build_root(
                app_ref,
                state,
                &mut sdk,
                &mut grid_columns,
                &active_view,
                true,
            )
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
                detach_overlay_widget(content.upcast_ref());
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
        let focus_override = app.focus_override.take();
        let candidates = focus_candidates(&app, &request, previous, focus_override);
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
            let stage_for_done = stage.downgrade();
            let motion_for_tick = Rc::clone(&overlay_motion);
            let generation_for_tick = generation;
            let state_for_tick = Rc::clone(state);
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
                        if let Some(stage) = stage_for_done.upgrade() {
                            stage.remove_overlay(&outgoing_for_tick);
                        }
                    }
                    {
                        let mut motion = motion_for_tick.borrow_mut();
                        if motion.generation == generation_for_tick {
                            motion.fade_out = None;
                        }
                    }
                    queue_refresh_if_reallocated(&state_for_tick);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
        if let Some(started) = fade_in_start {
            let targets = fade_targets.clone();
            let motion_for_tick = Rc::clone(&overlay_motion);
            let generation_for_tick = generation;
            let state_for_tick = Rc::clone(state);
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
                    {
                        let mut motion = motion_for_tick.borrow_mut();
                        if motion.generation == generation_for_tick {
                            motion.fade_in_started = None;
                        }
                    }
                    queue_refresh_if_reallocated(&state_for_tick);
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        }
        app.root.append(&stage);
        app.content = Some(content);
        let restore_offset = if next_overlay == Some(ShellOverlay::QuickSettings)
            && app.brightness_editing.is_none()
        {
            app.brightness_return_offset
                .take()
                .or_else(|| (previous_quick_offset > 0.05).then_some(previous_quick_offset))
        } else {
            (previous_quick_offset > 0.05).then_some(previous_quick_offset)
        };
        if let Some(offset) = restore_offset {
            if let Some(scroller) = app
                .content
                .as_ref()
                .and_then(|content| widget_by_name(content.upcast_ref(), "quick-scroll"))
                .and_then(|widget| widget.downcast::<gtk4::ScrolledWindow>().ok())
            {
                restore_scroll_offset(scroller, offset);
            }
        }
        app.presented_overlay = next_overlay;
        if app.presented_overlay != Some(ShellOverlay::QuickSettings) {
            app.brightness_editing = None;
            app.brightness_return_offset = None;
        }
        app.has_rendered = true;
        app.sdk = sdk;
        app.grid_columns = grid_columns;
        app.pending_focus = candidates;
        if login_mode {
            // Every verified output keeps one ordinary desktop window, and
            // every panel Window member keeps its own native surface. Only
            // the active output's desktop carries the popup overlay.
            let active_desktop = active_output
                .as_ref()
                .map(|output_id| HostKey::desktop(output_id.clone()));
            let mut desktops: Vec<(HostKey, String, Option<QuickTriggerBinding>, GtkBox)> =
                Vec::new();
            for (key, surface) in desktop_surfaces(&app) {
                desktops.push((
                    key.clone(),
                    surface.surface_output.clone(),
                    surface.binding.clone(),
                    surface.page.clone(),
                ));
            }
            for (key, output_id, binding, page) in desktops {
                if Some(&key) == active_desktop.as_ref() {
                    continue;
                }
                let previous_root = std::mem::replace(&mut app.root, page.clone());
                let view = SurfaceView {
                    output_id,
                    binding,
                    host: Some(key),
                    panel_window: None,
                    member_rect: None,
                };
                let mut unused_sdk = Vec::new();
                let mut unused_columns = 1usize;
                let page_content = {
                    let app_ref: &AppState = &app;
                    build_root(
                        app_ref,
                        state,
                        &mut unused_sdk,
                        &mut unused_columns,
                        &view,
                        false,
                    )
                };
                while let Some(child) = page.first_child() {
                    page.remove(&child);
                }
                if app.config.caption {
                    page.append(&caption_bar(&app));
                }
                let stage = Overlay::new();
                stage.set_hexpand(true);
                stage.set_vexpand(true);
                stage.set_child(Some(&page_content));
                page.append(&stage);
                app.root = previous_root;
            }
            let mut members: Vec<(
                HostKey,
                String,
                Option<QuickTriggerBinding>,
                GtkBox,
                PanelHostTarget,
            )> = Vec::new();
            for (key, surface) in panel_member_surfaces(&app) {
                if let Some(member) = surface.member.clone() {
                    members.push((
                        key.clone(),
                        surface.surface_output.clone(),
                        surface.binding.clone(),
                        surface.page.clone(),
                        member,
                    ));
                }
            }
            for (key, output_id, binding, page, member) in members {
                let previous_root = std::mem::replace(&mut app.root, page.clone());
                let view = SurfaceView {
                    output_id,
                    binding,
                    host: Some(key),
                    panel_window: Some(member.window.clone()),
                    member_rect: Some(member.rect),
                };
                let mut unused_sdk = Vec::new();
                let mut unused_columns = 1usize;
                let page_content = {
                    let app_ref: &AppState = &app;
                    build_root(
                        app_ref,
                        state,
                        &mut unused_sdk,
                        &mut unused_columns,
                        &view,
                        false,
                    )
                };
                while let Some(child) = page.first_child() {
                    page.remove(&child);
                }
                let stage = Overlay::new();
                stage.set_hexpand(true);
                stage.set_vexpand(true);
                stage.set_child(Some(&page_content));
                page.append(&stage);
                app.root = previous_root;
            }
            app.root = active_desktop
                .as_ref()
                .and_then(|key| app.surfaces.get(key))
                .map(|surface| surface.page.clone())
                .unwrap_or_else(|| app.local_root.clone());
            app.rendered_surface = active_output.as_ref().map(|_| active_key);
        } else {
            // Demo fixtures keep their single-window page stack.
            for (key, surface) in &app.surfaces {
                let output_id = key.output_id.as_str();
                let active = active_output.as_deref() == Some(output_id);
                surface.page.set_visible(active);
                if active {
                    continue;
                }
                let view = SurfaceView {
                    output_id: output_id.to_string(),
                    binding: surface.binding.clone(),
                    host: Some(key.clone()),
                    panel_window: None,
                    member_rect: None,
                };
                let mut unused_sdk = Vec::new();
                let mut unused_columns = 1usize;
                let page_content = {
                    let app_ref: &AppState = &app;
                    build_root(
                        app_ref,
                        state,
                        &mut unused_sdk,
                        &mut unused_columns,
                        &view,
                        false,
                    )
                };
                while let Some(child) = surface.page.first_child() {
                    surface.page.remove(&child);
                }
                if app.config.caption {
                    surface.page.append(&caption_bar(&app));
                }
                let stage = Overlay::new();
                stage.set_hexpand(true);
                stage.set_vexpand(true);
                stage.set_child(Some(&page_content));
                surface.page.append(&stage);
            }
        }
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

fn widget_by_name(root: &Widget, name: &str) -> Option<Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(candidate) = child {
        if let Some(found) = widget_by_name(&candidate, name) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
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
                scroll_focused_into_view(root.upcast_ref());
                let focused_root = root.clone();
                glib::idle_add_local_once(move || {
                    scroll_focused_into_view(focused_root.upcast_ref());
                });
                break;
            }
        }
    }
}

fn install_map_focus(window: &gtk4::Window, state: &Rc<RefCell<AppState>>) {
    let state = Rc::clone(state);
    window.connect_map(move |_| {
        let state = Rc::clone(&state);
        glib::idle_add_local_once(move || {
            let root = state.borrow().root.clone();
            apply_pending_focus(&root, &state);
        });
    });
}

fn install_allocation_observer(window: &gtk4::Window, state: &Rc<RefCell<AppState>>) {
    let observed = Rc::clone(state);
    let check_resize = Rc::new(move |_window: &gtk4::Window| {
        let mut app = observed.borrow_mut();
        let (width, height) = observed_surface_size(&app);
        if width <= 0 || height <= 0 || app.last_allocated_size == (width, height) {
            return;
        }
        // Rebuilding the tree mid-fade would drop the widgets the overlay
        // transition is animating, so wait for the fade to finish first.
        let animating = {
            let motion = app.overlay_motion.borrow();
            motion.fade_out.is_some() || motion.fade_in_started.is_some()
        };
        if animating {
            return;
        }
        app.last_allocated_size = (width, height);
        drop(app);
        queue_refresh(&observed);
    });
    window.connect_realize(move |window| {
        let Some(surface) = window.surface() else {
            return;
        };
        let window_w = window.downgrade();
        let check_w = Rc::clone(&check_resize);
        surface.connect_width_notify(move |_| {
            if let Some(window) = window_w.upgrade() {
                check_w(&window);
            }
        });
        let window_h = window.downgrade();
        let check_h = Rc::clone(&check_resize);
        surface.connect_height_notify(move |_| {
            if let Some(window) = window_h.upgrade() {
                check_h(&window);
            }
        });
    });
}

fn queue_refresh_if_reallocated(state: &Rc<RefCell<AppState>>) {
    let (width, height) = {
        let app = state.borrow();
        observed_surface_size(&app)
    };
    if width <= 0 || height <= 0 {
        return;
    }
    let reallocated = state.borrow().last_allocated_size != (width, height);
    if reallocated {
        queue_refresh(state);
    }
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
    surface: &SurfaceView,
    active: bool,
) -> GtkBox {
    if let Some(member) = surface.panel_window.as_ref() {
        return build_panel_member_root(app, state, surface, member);
    }
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    let playground_open = app
        .shell2
        .as_ref()
        .is_some_and(|shell2| shell2.playground_visible)
        || app.scenario == Scenario::Shell2Playground;
    let editor_open = app
        .shell2
        .as_ref()
        .is_some_and(|shell2| shell2.editor_visible)
        || app.scenario == Scenario::Shell2Editor;
    if playground_open {
        root.append(&shell2::build_playground(app, state));
        return root;
    }
    if editor_open {
        root.append(&shell2::build_settings_editor(app, state));
        return root;
    }
    match app.scenario {
        Scenario::Shell2QuickMissing => {
            root.append(&shell2::build_quick_all_missing_panel(
                app,
                state,
                "网络、声音、电池三项触发投影全部缺失",
            ));
            return root;
        }
        Scenario::Shell2OutputRecovery => {
            root.append(&shell2::build_output_recovery(state));
            return root;
        }
        _ => {}
    }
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
    let main = build_main(app, state, sdk, grid_columns, surface, active);
    main.set_vexpand(true);
    root.append(&main);
    root
}

fn build_panel_member_root(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    surface: &SurfaceView,
    member_id: &ObjectId,
) -> GtkBox {
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.set_widget_name(member_id.as_str());
    root.add_css_class("panel-member-root");
    root.set_hexpand(true);
    root.set_vexpand(true);
    let Some(member) = app.assembly.as_ref().and_then(|assembly| {
        assembly
            .taskbar()
            .member_specs
            .iter()
            .find(|member| member.id.as_str() == member_id.as_str())
            .cloned()
    }) else {
        return root;
    };
    let width = surface
        .member_rect
        .map(|rect| f64::from(rect.width))
        .unwrap_or(200.0);
    let height = surface
        .member_rect
        .map(|rect| f64::from(rect.height))
        .unwrap_or(64.0);
    let widget = match member.kind {
        luwe_shell_core::architecture::assembly::TaskbarMemberKind::Tasks => {
            build_split_tasks_member(app, state, member.id.as_str(), width, height)
        }
        luwe_shell_core::architecture::assembly::TaskbarMemberKind::Tray => {
            build_split_tray_member(app, state, member.id.as_str(), width, height, surface)
        }
        luwe_shell_core::architecture::assembly::TaskbarMemberKind::Other => {
            let placeholder = GtkBox::new(Orientation::Vertical, 0);
            placeholder.set_widget_name(member.id.as_str());
            placeholder.set_size_request(width.round() as i32, height.round() as i32);
            placeholder
        }
    };
    root.set_size_request(width.round() as i32, height.round() as i32);
    root.append(&widget);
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
    surface: &SurfaceView,
    active: bool,
) -> Overlay {
    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    let base = build_shell_base(app, state, surface);
    if active && app.controller.overlay().is_some() {
        base.set_sensitive(false);
    }
    overlay.set_child(Some(&base));
    if active {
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
    }
    overlay
}

fn build_shell_base(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    surface: &SurfaceView,
) -> Widget {
    let prefs = app.controller.active_panel_preferences();
    let has_panel =
        !app.controller.panel_placements().is_empty() || !app.controller.outputs().is_empty();
    let desktop = build_desktop(app, state);
    desktop.set_widget_name("window.desktop");
    if app.login.is_some() && surface.binding.is_some() && surface.panel_window.is_none() {
        desktop.set_hexpand(true);
        desktop.set_vexpand(true);
        if let (Some(login), Some(assembly)) = (app.login.as_ref(), app.assembly.as_ref()) {
            if let Some(workspace) = login
                .state
                .confirmed_workspace(surface.output_id.as_str(), assembly)
            {
                if let Some(output_size) = surface_output_size(app, surface.output_id.as_str()) {
                    let (start, top, end, bottom) =
                        workspace_margins(output_size, workspace.work_area);
                    desktop.set_margin_start(start);
                    desktop.set_margin_top(top);
                    desktop.set_margin_end(end);
                    desktop.set_margin_bottom(bottom);
                }
            }
        }
        return desktop.upcast();
    }
    if app.login.is_some() && surface.binding.is_none() {
        if let Some(assembly) = &app.assembly {
            if prefs.edge == PanelEdge::Bottom {
                return build_unverified_surface(app, state, desktop, assembly, surface);
            }
        }
    }
    if !has_panel || app.controller.panel_hidden() {
        desktop.set_hexpand(true);
        desktop.set_vexpand(true);
        return desktop.upcast();
    }
    // Assembly-driven bottom taskbar: the assembled reserve (thickness +
    // margin) is applied to the workspace allocation, and a split taskbar
    // renders two independent member surfaces instead of one full-width bar.
    if let Some(assembly) = &app.assembly {
        if prefs.edge == PanelEdge::Bottom {
            let taskbar = assembly.taskbar();
            if (panel::thickness_px(prefs.thickness) - taskbar.reserve.thickness).abs() < 0.5 {
                if let Some(output_size) = surface_output_size(app, surface.output_id.as_str()) {
                    return build_assembly_taskbar(
                        app,
                        state,
                        desktop,
                        assembly,
                        surface,
                        output_size,
                    );
                }
                return build_unverified_surface(app, state, desktop, assembly, surface);
            }
        }
    }
    let thickness = panel::thickness_px(prefs.thickness);
    let horizontal_edge = matches!(prefs.edge, PanelEdge::Bottom | PanelEdge::Top);
    let panel = if horizontal_edge {
        build_panel_horizontal(
            app,
            state,
            prefs.edge,
            thickness,
            app.allocated_surface_size().width,
            surface,
        )
    } else {
        build_panel_vertical(app, state, prefs.edge, thickness, surface)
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
        container.upcast()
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
        container.upcast()
    }
}

fn build_assembly_taskbar(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    desktop: GtkBox,
    assembly: &DefaultAssembly,
    surface: &SurfaceView,
    output_size: Size,
) -> Widget {
    let taskbar = assembly.taskbar();
    let margin = taskbar.reserve.margin.max(0.0) as i32;
    let taskbar_widget = match taskbar.layout_for_output(output_size) {
        Some(layout) => build_split_taskbar(app, state, assembly, &layout, surface),
        None => build_panel_horizontal(
            app,
            state,
            PanelEdge::Bottom,
            taskbar.reserve.thickness,
            output_size.width,
            surface,
        ),
    };
    desktop.set_vexpand(true);
    if app.login.is_some() {
        let confirmed = app.login.as_ref().and_then(|login| {
            login
                .state
                .confirmed_workspace(surface.output_id.as_str(), assembly)
        });
        if let Some(workspace) = confirmed {
            let (start, top, end, bottom) = workspace_margins(output_size, workspace.work_area);
            desktop.set_margin_start(start);
            desktop.set_margin_top(top);
            desktop.set_margin_end(end);
            desktop.set_margin_bottom(bottom);
        }
        taskbar_widget.set_halign(Align::Center);
        taskbar_widget.set_valign(Align::End);
        if margin > 0 {
            taskbar_widget.set_margin_bottom(margin);
        }
        let overlay = Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        overlay.set_child(Some(&desktop));
        overlay.add_overlay(&taskbar_widget);
        return overlay.upcast();
    }
    // The workspace boundary is adopted only when the compositor confirmed
    // this output's panel placeholder; otherwise the taskbar floats over the
    // full output instead of reserving a boundary that was never confirmed.
    if !placeholder_receipt_confirmed(app, surface.output_id.as_str()) {
        let overlay = Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        overlay.set_child(Some(&desktop));
        taskbar_widget.set_halign(Align::Center);
        taskbar_widget.set_valign(Align::End);
        overlay.add_overlay(&taskbar_widget);
        return overlay.upcast();
    }
    let container = GtkBox::new(Orientation::Vertical, 0);
    container.append(&desktop);
    if margin > 0 {
        desktop.set_margin_bottom(margin);
    }
    container.append(&taskbar_widget);
    container.set_hexpand(true);
    container.set_vexpand(true);
    container.upcast()
}

fn workspace_margins(output_size: Size, work_area: LoginRect) -> (i32, i32, i32, i32) {
    let output_width = output_size.width.round().max(0.0).min(i32::MAX as f64) as u32;
    let output_height = output_size.height.round().max(0.0).min(i32::MAX as f64) as u32;
    let start = work_area.x.min(output_width);
    let top = work_area.y.min(output_height);
    let end = output_width.saturating_sub(work_area.x.saturating_add(work_area.width));
    let bottom = output_height.saturating_sub(work_area.y.saturating_add(work_area.height));
    (start as i32, top as i32, end as i32, bottom as i32)
}

fn placeholder_receipt_confirmed(app: &AppState, output_id: &str) -> bool {
    if let Some(login) = &app.login {
        return app
            .assembly
            .as_ref()
            .is_some_and(|assembly| login.state.placeholder_confirmed(output_id, assembly));
    }
    app.controller
        .panel_placements()
        .iter()
        .find(|placement| placement.output_id.as_str() == output_id)
        .is_some_and(|placement| placement.confirmed && placement.placeholder_confirmed)
}

/// Unverified output: no formal workspace frame or reserve receipt is derived
/// from the GTK allocation; the panel simply floats over the local viewport.
fn build_unverified_surface(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    desktop: GtkBox,
    assembly: &DefaultAssembly,
    surface: &SurfaceView,
) -> Widget {
    let taskbar = assembly.taskbar();
    let width = app.allocated_surface_size().width;
    let panel = build_panel_horizontal(
        app,
        state,
        PanelEdge::Bottom,
        taskbar.reserve.thickness,
        width,
        surface,
    );
    let overlay = Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    overlay.set_child(Some(&desktop));
    panel.set_halign(Align::Center);
    panel.set_valign(Align::End);
    overlay.add_overlay(&panel);
    overlay.upcast()
}

/// The verified Seatloom frame for one output. Unverified outputs return
/// `None`, so the caller never falls back to the local GTK allocation.
fn surface_output_size(app: &AppState, output_id: &str) -> Option<Size> {
    if app.login.is_some() {
        return app
            .login_outputs
            .get(output_id)
            .filter(|facts| facts.output.panel_allowed)
            .map(|facts| facts.logical_size().as_model());
    }
    let verified = app.verified_outputs.get(output_id)?;
    app.controller
        .outputs()
        .iter()
        .find(|output| output.id.as_str() == output_id && output.enabled && output.authorized)
        .map(|output| {
            if output.logical_size.width > 0.0 && output.logical_size.height > 0.0 {
                output.logical_size
            } else {
                *verified
            }
        })
}

fn build_split_taskbar(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    assembly: &DefaultAssembly,
    layout: &TaskbarGroupLayout,
    surface: &SurfaceView,
) -> GtkBox {
    let taskbar = assembly.taskbar();
    let group = GtkBox::new(Orientation::Horizontal, 0);
    group.set_widget_name(taskbar.group_id.as_str());
    group.set_size_request(
        layout.group.width.round() as i32,
        layout.group.height.round() as i32,
    );
    group.set_hexpand(false);
    group.set_halign(Align::Center);
    let fixed = gtk4::Fixed::new();
    fixed.set_size_request(
        layout.group.width.round() as i32,
        layout.group.height.round() as i32,
    );
    for (member, placed) in taskbar.member_specs.iter().zip(layout.windows.iter()) {
        let member_width = placed.rect.width;
        let member_height = placed.rect.height;
        let widget = match member.kind {
            luwe_shell_core::architecture::assembly::TaskbarMemberKind::Tasks => {
                build_split_tasks_member(
                    app,
                    state,
                    member.id.as_str(),
                    member_width,
                    member_height,
                )
            }
            luwe_shell_core::architecture::assembly::TaskbarMemberKind::Tray => {
                build_split_tray_member(
                    app,
                    state,
                    member.id.as_str(),
                    member_width,
                    member_height,
                    surface,
                )
            }
            luwe_shell_core::architecture::assembly::TaskbarMemberKind::Other => {
                let placeholder = GtkBox::new(Orientation::Vertical, 0);
                placeholder.set_widget_name(member.id.as_str());
                placeholder
                    .set_size_request(member_width.round() as i32, member_height.round() as i32);
                placeholder
            }
        };
        fixed.put(
            &widget,
            placed.rect.x - layout.group.x,
            placed.rect.y - layout.group.y,
        );
    }
    group.append(&fixed);
    apply_assembly_panel_label(&group, app);
    group
}

fn build_split_tasks_member(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    member_id: &str,
    member_width: f64,
    thickness: f64,
) -> GtkBox {
    let member = GtkBox::new(Orientation::Vertical, 0);
    member.set_widget_name(member_id);
    member.add_css_class("panel");
    member.add_css_class("panel-bottom");
    member.set_size_request(member_width.round() as i32, thickness as i32);
    let fixed = gtk4::Fixed::new();
    fixed.set_size_request(member_width.round() as i32, thickness as i32);
    let y = ((thickness - 40.0) / 2.0).max(0.0);
    let capsule_y = ((thickness - 34.0) / 2.0).max(0.0);

    let layout = app
        .controller
        .taskbar_layout(member_width)
        .unwrap_or_else(|| {
            panel::compute_taskbar_layout(&panel::TaskbarLayoutInput {
                output_width: member_width,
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

    let mut cursor = workspace_x + workspace_width + panel::GROUP_INWARD_GAP;
    for group in app.controller.task_groups() {
        if cursor + 40.0 > member_width - 8.0 {
            break;
        }
        let button = build_task_button(app, state, &group);
        button.set_size_request(40, 40);
        fixed.put(&button, cursor, y);
        cursor += 46.0;
    }
    member.append(&fixed);
    member
}

fn build_split_tray_member(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    member_id: &str,
    member_width: f64,
    thickness: f64,
    surface: &SurfaceView,
) -> GtkBox {
    let member = GtkBox::new(Orientation::Vertical, 0);
    member.set_widget_name(member_id);
    member.add_css_class("panel");
    member.add_css_class("panel-bottom");
    member.set_size_request(member_width.round() as i32, thickness as i32);
    let fixed = gtk4::Fixed::new();
    fixed.set_size_request(member_width.round() as i32, thickness as i32);
    let y = ((thickness - 40.0) / 2.0).max(0.0);

    let all_missing =
        shell2::quick_all_missing_reason_for_surface(app, surface.binding.as_ref()).is_some();
    let compact = member_width < 220.0;
    let bell_width = 40.0;
    let clock_width = if compact { 56.0 } else { 76.0 };
    let quick_width = if all_missing || compact { 40.0 } else { 70.0 };
    let gap_clock = if compact { 8.0 } else { 12.0 };
    let gap_quick = if compact { 4.0 } else { 12.0 };

    let mut cursor = member_width - 8.0;
    cursor -= bell_width;
    let bell = build_bell_button(app, state);
    bell.set_size_request(40, 40);
    fixed.put(&bell, cursor.max(0.0), y);

    cursor -= gap_clock + clock_width;
    let clock = build_clock_button(app, state, !compact);
    clock.set_size_request(clock_width as i32, 40);
    fixed.put(&clock, cursor.max(0.0), y);

    cursor -= gap_quick + quick_width;
    let quick = build_quick_button(
        app,
        state,
        quick_width,
        surface.binding.clone(),
        surface.host.clone(),
    );
    quick.set_size_request(quick_width as i32, 40);
    fixed.put(&quick, cursor.max(0.0), y);

    member.append(&fixed);
    member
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
    output_width: f64,
    surface: &SurfaceView,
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
    panel.set_size_request(output_width.round() as i32, thickness as i32);
    let fixed = gtk4::Fixed::new();
    fixed.set_size_request(output_width.round() as i32, thickness as i32);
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
    let all_missing =
        shell2::quick_all_missing_reason_for_surface(app, surface.binding.as_ref()).is_some();
    let bell_width = 40.0;
    let clock_width = if layout.clock_date_visible {
        76.0
    } else {
        56.0
    };
    let quick_width = if all_missing || compact { 40.0 } else { 70.0 };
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
    let quick = build_quick_button(
        app,
        state,
        quick_width,
        surface.binding.clone(),
        surface.host.clone(),
    );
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
    apply_assembly_panel_label(&panel, app);
    panel
}

fn build_panel_vertical(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    edge: PanelEdge,
    thickness: f64,
    surface: &SurfaceView,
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
    let quick = build_quick_button(
        app,
        state,
        40.0,
        surface.binding.clone(),
        surface.host.clone(),
    );
    quick.set_size_request(button_width, 40);
    panel.append(&quick);
    let clock = build_clock_button(app, state, false);
    clock.set_size_request(button_width, 40);
    panel.append(&clock);
    let bell = build_bell_button(app, state);
    bell.set_size_request(button_width, 40);
    panel.append(&bell);
    apply_assembly_panel_label(&panel, app);
    panel
}

fn apply_assembly_panel_label(panel: &GtkBox, app: &AppState) {
    if let Some(assembly) = &app.assembly {
        let label = formal::layout_label(assembly);
        panel.set_tooltip_text(Some(&label));
        panel.update_property(&[Property::Label(&label), Property::Description(&label)]);
    }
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

fn build_quick_button(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    width: f64,
    binding: Option<QuickTriggerBinding>,
    host: Option<HostKey>,
) -> Button {
    if let Some(reason) = shell2::quick_all_missing_reason_for_surface(app, binding.as_ref()) {
        let palette = contrast::palette(app.theme);
        let content = horizontal(0);
        content.set_halign(Align::Center);
        content.set_valign(Align::Center);
        content.append(&icons::icon_widget(Icon::Warn, 18, palette.warning_text));
        let widget = Button::new();
        widget.set_child(Some(&content));
        widget.set_size_request(40, 40);
        wire_button(
            state,
            &widget,
            "快捷设置暂不可用",
            &reason,
            "panel-quick",
            &["panel-button", "quick-trigger-placeholder"],
            true,
            None,
            move |app| {
                app.local_error = None;
                shell2::open_quick_trigger_from_host(app, binding.clone(), host.clone());
            },
        );
        return widget;
    }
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
        move |app| {
            app.local_error = None;
            shell2::open_quick_trigger_from_host(app, binding.clone(), host.clone());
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
    let surface_width = app.allocated_surface_size().width.round() as i32;
    if matches!(overlay, ShellOverlay::QuickSettings) && surface_width <= 480 {
        let surface = GtkBox::new(Orientation::Vertical, 0);
        surface.set_widget_name("quick-overlay-surface");
        surface.add_css_class("quick-overlay");
        surface.set_accessible_role(AccessibleRole::Dialog);
        surface.update_property(&[Property::Label(&title_text), Property::Modal(true)]);
        surface.set_size_request(surface_width, -1);
        surface.set_halign(Align::Fill);
        surface.set_valign(Align::Fill);
        surface.set_hexpand(true);
        surface.set_vexpand(true);
        surface.append(&body_widget);
        return surface;
    }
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
    let width = desired_width.min((surface_width - 32).max(260));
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

fn install_key_controller(
    window: &gtk4::Window,
    state: &Rc<RefCell<AppState>>,
    output_id: Option<String>,
) {
    let controller = EventControllerKey::new();
    controller.set_propagation_phase(PropagationPhase::Capture);
    let key_state = Rc::clone(state);
    controller.connect_key_pressed(move |_, key, _code, modifiers| {
        bind_key_root(&key_state, output_id.as_deref());
        match key {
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
                    scroll_focused_into_view_now(&key_state);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
            _ => {
                let _ = modifiers;
                if matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab) {
                    let state = Rc::clone(&key_state);
                    glib::idle_add_local_once(move || {
                        scroll_focused_into_view_now(&state);
                    });
                }
                glib::Propagation::Proceed
            }
        }
    });
    window.add_controller(controller);
}

fn bind_key_root(state: &Rc<RefCell<AppState>>, output_id: Option<&str>) {
    let mut app = state.borrow_mut();
    let target = output_id
        .map(str::to_string)
        .or_else(|| active_output_id(&app).map(str::to_string));
    if let Some(target) = target {
        if let Some(surface) = app.surfaces.get(&HostKey::desktop(target)) {
            app.root = surface.page.clone();
        }
    }
}

pub(super) fn install_host_window(
    window: &gtk4::Window,
    state: &Rc<RefCell<AppState>>,
    output_id: String,
) {
    install_key_controller(window, state, Some(output_id));
    let resize_state = Rc::clone(state);
    window.connect_realize(move |window| {
        let Some(surface) = window.surface() else {
            return;
        };
        let state = Rc::clone(&resize_state);
        surface.connect_width_notify(move |_| {
            queue_refresh(&state);
        });
        let state = Rc::clone(&resize_state);
        surface.connect_height_notify(move |_| {
            queue_refresh(&state);
        });
    });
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

fn widget_contains(ancestor: &Widget, descendant: &Widget) -> bool {
    let mut current = Some(descendant.clone());
    while let Some(widget) = current {
        if widget == *ancestor {
            return true;
        }
        current = widget.parent();
    }
    false
}

fn ancestor_with_class(widget: &Widget, class: &str) -> Option<Widget> {
    let mut current = Some(widget.clone());
    while let Some(candidate) = current {
        if candidate.has_css_class(class) {
            return Some(candidate);
        }
        current = candidate.parent();
    }
    None
}

fn ancestor_named(widget: &Widget, name: &str) -> Option<Widget> {
    let mut current = Some(widget.clone());
    while let Some(candidate) = current {
        if candidate.widget_name() == name {
            return Some(candidate);
        }
        current = candidate.parent();
    }
    None
}

fn reveal_in_scroller(target: &Widget, scroller: &gtk4::ScrolledWindow) {
    let Some(bounds) = target.compute_bounds(scroller.upcast_ref::<Widget>()) else {
        return;
    };
    let adjustment = scroller.vadjustment();
    let page = adjustment.page_size();
    if page <= 0.0 {
        return;
    }
    let top = bounds.y() as f64;
    let bottom = top + bounds.height() as f64;
    let delta = if top < 0.0 {
        top
    } else if bottom > page {
        bottom - page
    } else {
        0.0
    };
    if delta.abs() <= 0.05 {
        return;
    }
    let max = (adjustment.upper() - page).max(0.0);
    let next = (adjustment.value() + delta).clamp(0.0, max);
    if (next - adjustment.value()).abs() > 0.05 {
        adjustment.set_value(next);
    }
}

fn reveal_whole_card_in_scroller(card: &Widget, scroller: &gtk4::ScrolledWindow) {
    // Focusing the nested field can auto-scroll the outer list past the card;
    // keep the whole card anchored inside its viewport instead.
    let Some(bounds) = card.compute_bounds(scroller.upcast_ref::<Widget>()) else {
        return;
    };
    let adjustment = scroller.vadjustment();
    let page = adjustment.page_size();
    if page <= 0.0 {
        return;
    }
    let height = bounds.height() as f64;
    let logical_top = bounds.y() as f64 + adjustment.value();
    let desired = if height < page {
        (logical_top + height - page).clamp(0.0, (adjustment.upper() - page).max(0.0))
    } else if logical_top < adjustment.value() {
        logical_top.max(0.0)
    } else {
        adjustment.value()
    };
    if (desired - adjustment.value()).abs() > 0.05 {
        adjustment.set_value(desired);
    }
}

fn scroll_focused_into_view(root: &Widget) {
    let Some(focused) = focused_widget(root) else {
        return;
    };
    let mut focus_target = focused.clone();
    let mut current = Some(focused.clone());
    while let Some(widget) = current {
        if widget.widget_name().starts_with("focus:") {
            focus_target = widget;
            break;
        }
        current = widget.parent();
    }
    let card = ancestor_with_class(&focus_target, "quick-card");
    let detail_scroll = ancestor_named(&focus_target, "quick-brightness-detail-scroll");
    let mut ancestor = focus_target.parent();
    while let Some(widget) = ancestor {
        if let Some(scroller) = widget.downcast_ref::<gtk4::ScrolledWindow>() {
            let target = card
                .as_ref()
                .filter(|card| widget_contains(scroller.upcast_ref(), card))
                .cloned()
                .unwrap_or_else(|| focus_target.clone());
            if detail_scroll.is_some() && target != focus_target {
                reveal_whole_card_in_scroller(&target, scroller);
            } else {
                reveal_in_scroller(&target, scroller);
            }
        }
        ancestor = widget.parent();
    }
}

fn scroll_focused_into_view_now(state: &Rc<RefCell<AppState>>) {
    let root = state.borrow().root.clone();
    scroll_focused_into_view(root.upcast_ref());
}

fn restore_scroll_offset(scroller: gtk4::ScrolledWindow, offset: f64) {
    let adjustment = scroller.vadjustment();
    let attempts = Rc::new(std::cell::Cell::new(0u8));
    glib::timeout_add_local(Duration::from_millis(1), move || {
        if adjustment.upper() > 0.0 && adjustment.page_size() > 0.0 {
            let max = (adjustment.upper() - adjustment.page_size()).max(0.0);
            adjustment.set_value(offset.clamp(0.0, max));
            return glib::ControlFlow::Break;
        }
        let count = attempts.get() + 1;
        attempts.set(count);
        if count >= 100 {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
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
    focus_override: Option<String>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    if let Some(key) = focus_override {
        if !candidates.contains(&key) {
            candidates.push(key);
        }
    }
    if let Some(key) = request_key(app, request) {
        if !candidates.contains(&key) {
            candidates.push(key);
        }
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
            let playground_open = app
                .shell2
                .as_ref()
                .is_some_and(|shell2| shell2.playground_visible)
                || matches!(app.scenario, Scenario::Shell2Playground);
            let editor_open = app
                .shell2
                .as_ref()
                .is_some_and(|shell2| shell2.editor_visible)
                || matches!(app.scenario, Scenario::Shell2Editor);
            if playground_open {
                "focus:playground-horizontal".to_string()
            } else if editor_open {
                "focus:editor-copy".to_string()
            } else if matches!(
                app.scenario,
                Scenario::Shell2QuickMissing | Scenario::Shell2OutputRecovery
            ) {
                if matches!(app.scenario, Scenario::Shell2QuickMissing) {
                    "focus:shell2-quick-missing-back".to_string()
                } else {
                    "focus:shell2-output-recovery-back".to_string()
                }
            } else if app.controller.panel_hidden() {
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
    if step == "scroll-quick-bottom" {
        let root = state.borrow().root.clone();
        if let Some(scroller) = widget_by_name(root.upcast_ref(), "quick-scroll")
            .and_then(|widget| widget.downcast::<gtk4::ScrolledWindow>().ok())
        {
            let adjustment = scroller.vadjustment();
            adjustment.set_value((adjustment.upper() - adjustment.page_size()).max(0.0));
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
    use crate::capture::{self, CaptureCapabilities, CaptureEvent, CaptureProvider};
    use crate::login_source::{LoginEvent, LoginRuntime, LoginSource};
    use luwe_shell_core::architecture::login_input::{
        Availability, ConnectionScope, Context, Counter, Edge, Endpoint, HostEndpoint, HostState,
        Id, ObjectId, Output, OutputViewRecord, PanelHost, PanelReceipt, Reason, ReceiptStatusKind,
        Rect, Ref, RefKind, Reservation, SeatBinding, Size as LoginSize, Startup, Target,
    };
    use luwe_shell_core::ids::OutputId;
    use luwe_shell_core::intent::{InteractionContext, PanelApplyScope};
    use luwe_shell_core::model::{
        BrightnessView, BrightnessWrite, CaptureCapability, PanelPlaceholder, PanelPlacement,
        PanelThickness,
    };
    use std::collections::VecDeque;
    use std::path::PathBuf;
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

    fn pump_until(timeout: Duration, mut condition: impl FnMut() -> bool, context: &str) {
        let deadline = Instant::now() + timeout;
        loop {
            pump_events(1);
            if condition() {
                return;
            }
            if Instant::now() >= deadline {
                panic!("{context}: timed out after {timeout:?}");
            }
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
        build_state_full(
            application,
            scenario,
            width,
            height,
            reduced_motion,
            theme_override,
            language,
            &UserProfile::default(),
        )
    }

    fn build_state_with_profile(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
        profile: &UserProfile,
    ) -> Rc<RefCell<AppState>> {
        build_state_full(
            application,
            scenario,
            width,
            height,
            reduced_motion,
            None,
            None,
            profile,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_state_full(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
        theme_override: Option<ThemeMode>,
        language: Option<&str>,
        profile: &UserProfile,
    ) -> Rc<RefCell<AppState>> {
        let config = UiConfig {
            scenario,
            width,
            height,
            theme_override,
            reduced_motion,
            language: language.map(str::to_string),
            screenshot_dir: None,
            profile_path: None,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        };
        let profile_file = formal::ProfileLoad {
            path: None,
            status: formal::ProfileStatus::Ephemeral,
            profile: profile.clone(),
            error: None,
        };
        let startup_outputs = default_test_outputs(scenario, width, height);
        build_state_with_startup(application, config, profile_file, Some(startup_outputs))
    }

    fn default_test_outputs(
        scenario: Scenario,
        width: i32,
        height: i32,
    ) -> Vec<formal::VerifiedOutput> {
        if !formal::is_formal_scenario(scenario) {
            return Vec::new();
        }
        let snapshot = demo::formal_read_model(1);
        let mut outputs = demo::fixture_login_outputs(&snapshot);
        if let Some(first) = outputs.first_mut() {
            first.logical_size = Size::new(f64::from(width), f64::from(height));
        }
        outputs
    }

    #[allow(clippy::too_many_arguments)]
    fn build_state_with_startup_outputs(
        application: &Application,
        scenario: Scenario,
        width: i32,
        height: i32,
        reduced_motion: bool,
        outputs: &[formal::VerifiedOutput],
    ) -> Rc<RefCell<AppState>> {
        let config = UiConfig {
            scenario,
            width,
            height,
            theme_override: None,
            reduced_motion,
            language: None,
            screenshot_dir: None,
            profile_path: None,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        };
        let profile_file = formal::ProfileLoad {
            path: None,
            status: formal::ProfileStatus::Ephemeral,
            profile: UserProfile::default(),
            error: None,
        };
        build_state_with_startup(application, config, profile_file, Some(outputs.to_vec()))
    }

    fn build_state_from_config(
        application: &Application,
        config: &UiConfig,
    ) -> Rc<RefCell<AppState>> {
        let profile_file = formal::load_profile_for_config(config);
        build_state_from_load(application, config.clone(), profile_file)
    }

    fn build_state_from_load(
        application: &Application,
        config: UiConfig,
        profile_file: formal::ProfileLoad,
    ) -> Rc<RefCell<AppState>> {
        build_state_with_startup(application, config, profile_file, None)
    }

    fn build_state_with_startup(
        application: &Application,
        config: UiConfig,
        profile_file: formal::ProfileLoad,
        startup_outputs: Option<Vec<formal::VerifiedOutput>>,
    ) -> Rc<RefCell<AppState>> {
        build_state_with_startup_options(
            application,
            config,
            profile_file,
            startup_outputs,
            None,
            false,
        )
    }

    fn build_state_with_startup_options(
        application: &Application,
        config: UiConfig,
        profile_file: formal::ProfileLoad,
        startup_outputs: Option<Vec<formal::VerifiedOutput>>,
        capture_provider: Option<Box<dyn CaptureProvider>>,
        install_timer: bool,
    ) -> Rc<RefCell<AppState>> {
        let prefs = DisplayPreferences {
            theme: config.theme_override.unwrap_or(match config.scenario {
                Scenario::Dark => ThemeMode::Dark,
                Scenario::HighContrast => ThemeMode::HighContrast,
                _ => ThemeMode::Light,
            }),
            reduce_transparency: config.scenario == Scenario::ReducedTransparency,
            ..DisplayPreferences::default()
        };
        install_test_stylesheet(&prefs);
        build_window_state(
            application,
            config,
            profile_file,
            StartupInput::Demo {
                outputs: startup_outputs,
                width_override: false,
                capture_provider,
            },
            WindowOptions {
                install_stylesheet: false,
                install_timer,
                schedule_output: false,
                test_mode: true,
                capture_outcome: Rc::new(RefCell::new(None)),
            },
        )
        .expect("test window state")
    }

    fn build_formal_capture_state(
        application: &Application,
        width: i32,
        height: i32,
        provider: TestCaptureProvider,
    ) -> Rc<RefCell<AppState>> {
        let host_generation = login_hex_id('a');
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let inner = Rc::new(RefCell::new(TestLoginState {
            startup: Some(login_test_startup(&host_generation, false, false)),
            initial_views: vec![login_verified_view(
                &host_generation,
                1,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (width.max(1) as u32, height.max(1) as u32),
                    Rect {
                        x: 0,
                        y: 0,
                        width: width.max(1) as u32,
                        height: height.max(1) as u32,
                    },
                    true,
                )],
            )],
            capture_provider: Some(provider),
            auto_bind_hosts: true,
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, width, height, inner);
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .surfaces
                    .values()
                    .any(|surface| surface.member.is_some())
            },
            "formal capture test hosts attach through the startup seam",
        );
        state
    }

    type TestSetRequest = (
        ConnectionScope,
        String,
        Target,
        ObjectId,
        Counter,
        Id,
        Edge,
        u32,
    );

    #[derive(Default)]
    struct TestLoginState {
        startup: Option<Startup>,
        initial_views: Vec<OutputViewRecord>,
        events: VecDeque<LoginEvent>,
        prepare_requests: Vec<(
            ConnectionScope,
            u64,
            Target,
            ObjectId,
            ObjectId,
            Rect,
            Counter,
        )>,
        attach_requests: Vec<(ConnectionScope, String, ObjectId, Ref, Id, bool)>,
        attach_unmapped: Vec<bool>,
        attach_endpoints: Vec<luwe_shell_core::architecture::login_input::Endpoint>,
        attach_outcome: Option<PanelAttachOutcome>,
        panel_display_unavailable: bool,
        reserve_requests: Vec<(ConnectionScope, u64, Target, ObjectId, Counter)>,
        set_requests: Vec<TestSetRequest>,
        capture_caps: Option<CaptureCapabilities>,
        capture_events: VecDeque<(Instant, CaptureEvent)>,
        screenshot_requests: Vec<(InteractionContext, u64)>,
        recording_requests: Vec<(InteractionContext, u64)>,
        stop_requests: Vec<(InteractionContext, Option<String>, u64)>,
        open_requests: Vec<(InteractionContext, String)>,
        capture_provider: Option<TestCaptureProvider>,
        derive_capture_from_startup: bool,
        auto_bind_hosts: bool,
    }

    impl TestLoginState {
        fn event(&mut self, event: LoginEvent) {
            self.events.push_back(event);
        }
    }

    struct TestLoginSource(Rc<RefCell<TestLoginState>>);

    impl LoginSource for TestLoginSource {
        fn initial_startup(&self) -> Option<Startup> {
            self.0.borrow().startup.clone()
        }

        fn initial_views(&self) -> Vec<OutputViewRecord> {
            self.0.borrow().initial_views.clone()
        }

        fn take_events(&mut self) -> Vec<LoginEvent> {
            self.0.borrow_mut().events.drain(..).collect()
        }

        fn prepare_host(
            &mut self,
            scope: &ConnectionScope,
            seq: u64,
            target: &Target,
            window: &ObjectId,
            owner: &ObjectId,
            rect: Rect,
            expected_layout_revision: Counter,
        ) {
            let mut state = self.0.borrow_mut();
            state.prepare_requests.push((
                scope.clone(),
                seq,
                target.clone(),
                window.clone(),
                owner.clone(),
                rect,
                expected_layout_revision,
            ));
            if state.auto_bind_hosts {
                state.events.push_back(LoginEvent::HostBound {
                    scope: scope.clone(),
                    seq,
                    host: Ref {
                        kind: RefKind::PanelHost,
                        id: Id::parse(&format!("{:032x}", 0xa000 + seq)).expect("host id"),
                        generation: login_hex_id('d'),
                    },
                    binding_id: Id::parse(&format!("{:032x}", 0xb000 + seq)).expect("binding id"),
                    expires_at_ns: Counter(1),
                });
            }
        }

        fn attach_host(
            &mut self,
            scope: &ConnectionScope,
            output_id: &str,
            window: &ObjectId,
            host: &Ref,
            binding_id: &Id,
            panel_wayland: &luwe_shell_core::architecture::login_input::Endpoint,
            surface: Option<&gdk::Surface>,
        ) -> PanelAttachOutcome {
            let mut state = self.0.borrow_mut();
            state.attach_requests.push((
                scope.clone(),
                output_id.to_string(),
                window.clone(),
                host.clone(),
                binding_id.clone(),
                surface.is_some(),
            ));
            state
                .attach_unmapped
                .push(surface.is_some_and(|surface| !surface.is_mapped()));
            state.attach_endpoints.push(panel_wayland.clone());
            state.attach_outcome.clone().unwrap_or_else(|| {
                if surface.is_some() {
                    PanelAttachOutcome::Attached
                } else {
                    PanelAttachOutcome::Unavailable
                }
            })
        }

        fn panel_display(
            &mut self,
            _endpoint: &luwe_shell_core::architecture::login_input::Endpoint,
        ) -> Option<gdk::Display> {
            if self.0.borrow().panel_display_unavailable {
                return None;
            }
            gdk::Display::default()
        }

        fn reserve_panel(
            &mut self,
            scope: &ConnectionScope,
            seq: u64,
            target: &Target,
            owner: &ObjectId,
            expected_layout_revision: Counter,
        ) {
            self.0.borrow_mut().reserve_requests.push((
                scope.clone(),
                seq,
                target.clone(),
                owner.clone(),
                expected_layout_revision,
            ));
        }

        fn set_panel_reservation(
            &mut self,
            scope: &ConnectionScope,
            output_id: &str,
            target: &Target,
            owner: &ObjectId,
            expected_layout_revision: Counter,
            request_id: &Id,
            edge: Edge,
            pixels: u32,
        ) {
            self.0.borrow_mut().set_requests.push((
                scope.clone(),
                output_id.to_string(),
                target.clone(),
                owner.clone(),
                expected_layout_revision,
                request_id.clone(),
                edge,
                pixels,
            ));
        }

        fn capture_capabilities(&self) -> Option<CaptureCapabilities> {
            if self.0.borrow().derive_capture_from_startup {
                return None;
            }
            self.0.borrow().capture_caps.clone()
        }

        fn derives_capture_from_startup(&self) -> bool {
            self.0.borrow().derive_capture_from_startup
        }

        fn request_screenshot(&mut self, context: &InteractionContext, request_id: u64) {
            if let Some(provider) = self.0.borrow_mut().capture_provider.as_mut() {
                provider.request_screenshot(context, request_id);
                return;
            }
            self.0
                .borrow_mut()
                .screenshot_requests
                .push((context.clone(), request_id));
        }

        fn start_recording(&mut self, context: &InteractionContext, request_id: u64) {
            if let Some(provider) = self.0.borrow_mut().capture_provider.as_mut() {
                provider.start_recording(context, request_id);
                return;
            }
            self.0
                .borrow_mut()
                .recording_requests
                .push((context.clone(), request_id));
        }

        fn stop_recording(
            &mut self,
            context: &InteractionContext,
            session_id: Option<&str>,
            request_id: u64,
        ) {
            if let Some(provider) = self.0.borrow_mut().capture_provider.as_mut() {
                provider.stop_recording(context, session_id, request_id);
                return;
            }
            self.0.borrow_mut().stop_requests.push((
                context.clone(),
                session_id.map(str::to_string),
                request_id,
            ));
        }

        fn open_screenshot(&mut self, context: &InteractionContext, location: &str) {
            if let Some(provider) = self.0.borrow_mut().capture_provider.as_mut() {
                provider.open_screenshot(context, location);
                return;
            }
            self.0
                .borrow_mut()
                .open_requests
                .push((context.clone(), location.to_string()));
        }

        fn take_capture_events(&mut self) -> Vec<CaptureEvent> {
            if let Some(provider) = self.0.borrow_mut().capture_provider.as_mut() {
                return provider.take_events();
            }
            let now = Instant::now();
            let mut state = self.0.borrow_mut();
            let mut due = Vec::new();
            let mut pending = VecDeque::new();
            while let Some((when, event)) = state.capture_events.pop_front() {
                if when <= now {
                    due.push(event);
                } else {
                    pending.push_back((when, event));
                }
            }
            state.capture_events = pending;
            due
        }
    }

    fn login_hex_id(letter: char) -> Id {
        Id::parse(&letter.to_string().repeat(32)).expect("32-hex id")
    }

    fn login_test_context() -> Context {
        Context {
            login: Ref::new(
                RefKind::Login,
                login_hex_id('1').as_str(),
                login_hex_id('2').as_str(),
            )
            .expect("login ref"),
            domain: Ref::new(
                RefKind::Domain,
                login_hex_id('3').as_str(),
                login_hex_id('4').as_str(),
            )
            .expect("domain ref"),
            seat: Ref::new(
                RefKind::Seat,
                login_hex_id('5').as_str(),
                login_hex_id('6').as_str(),
            )
            .expect("seat ref"),
            attachment_generation: login_hex_id('7'),
        }
    }

    fn login_test_startup(host_generation: &Id, screenshot: bool, recording: bool) -> Startup {
        fn unavailable<T>() -> Availability<T> {
            Availability::Unavailable {
                reason: luwe_shell_core::architecture::login_input::Reason::NotReady,
            }
        }
        Startup {
            login: login_test_context().login,
            shell_generation: login_hex_id('8'),
            session_generation: login_hex_id('9'),
            seats: vec![SeatBinding {
                context: login_test_context(),
                host: Availability::Bound {
                    value: luwe_shell_core::architecture::login_input::HostEndpoint {
                        control: luwe_shell_core::architecture::login_input::Endpoint {
                            socket_path: "/run/user/1000/luwe-host-control.sock".into(),
                            generation: login_hex_id('a'),
                        },
                        panel_wayland: Availability::Bound {
                            value: luwe_shell_core::architecture::login_input::Endpoint {
                                socket_path: "/run/user/1000/luwe-panel-wayland.sock".into(),
                                generation: login_hex_id('b'),
                            },
                        },
                        host_generation: host_generation.clone(),
                    },
                },
                screenshot: if screenshot {
                    Availability::Bound {
                        value: luwe_shell_core::architecture::login_input::PortalEndpoint {
                            bus_socket_path: "/run/user/1000/bus".into(),
                            owner: ":1.42".into(),
                            generation: login_hex_id('c'),
                        },
                    }
                } else {
                    unavailable()
                },
                screencast: if recording {
                    Availability::Bound {
                        value: luwe_shell_core::architecture::login_input::PortalEndpoint {
                            bus_socket_path: "/run/user/1000/bus".into(),
                            owner: ":1.42".into(),
                            generation: login_hex_id('d'),
                        },
                    }
                } else {
                    unavailable()
                },
                recorder: if recording {
                    Availability::Bound {
                        value: luwe_shell_core::architecture::login_input::Endpoint {
                            socket_path: "/run/user/1000/luwe-recorder.sock".into(),
                            generation: login_hex_id('e'),
                        },
                    }
                } else {
                    unavailable()
                },
            }],
        }
    }

    fn login_test_output(
        output_id: &Id,
        generation: &Id,
        size: (u32, u32),
        work_area: Rect,
        primary: bool,
    ) -> Output {
        Output {
            output: Ref {
                kind: RefKind::Output,
                id: output_id.clone(),
                generation: generation.clone(),
            },
            logical_size: LoginSize {
                width: size.0,
                height: size.1,
            },
            scale_num: 1,
            scale_den: 1,
            primary,
            panel_allowed: true,
            work_area,
            reservations: Vec::new(),
            hosts: Vec::new(),
        }
    }

    fn login_verified_view(
        host_generation: &Id,
        layout_revision: u64,
        outputs: Vec<Output>,
    ) -> OutputViewRecord {
        OutputViewRecord::Verified {
            context: login_test_context(),
            host_generation: host_generation.clone(),
            layout_revision: Counter(layout_revision),
            outputs,
        }
    }

    fn build_login_state(
        application: &Application,
        width: i32,
        height: i32,
        inner: Rc<RefCell<TestLoginState>>,
    ) -> Rc<RefCell<AppState>> {
        let config = UiConfig {
            scenario: Scenario::Ready,
            width,
            height,
            theme_override: None,
            reduced_motion: false,
            language: None,
            screenshot_dir: None,
            profile_path: None,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        };
        let profile_file = formal::ProfileLoad {
            path: None,
            status: formal::ProfileStatus::Ephemeral,
            profile: UserProfile::default(),
            error: None,
        };
        install_test_stylesheet(&DisplayPreferences::default());
        build_window_state(
            application,
            config,
            profile_file,
            StartupInput::Login(LoginRuntime::new(Box::new(TestLoginSource(inner)))),
            WindowOptions {
                install_stylesheet: false,
                install_timer: true,
                schedule_output: false,
                test_mode: true,
                capture_outcome: Rc::new(RefCell::new(None)),
            },
        )
        .expect("login window state")
    }

    fn formal_login_input_checks(application: &Application) {
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let group_owner = ObjectId::parse("group.bottom-taskbar").expect("group owner");

        // 1. No trusted startup channel: local fallback at the GTK size with
        // no formal output frames, placements, confirmations or requests.
        let unverified = Rc::new(RefCell::new(TestLoginState::default()));
        let state = build_login_state(application, 1280, 800, unverified.clone());
        {
            let app = state.borrow();
            assert!(app.login_unverified);
            assert!(!app.login_verified_empty);
            assert!(app.login_outputs.is_empty());
            assert!(app.controller.outputs().is_empty());
            assert!(app.controller.panel_placements().is_empty());
            assert!(app.surfaces.is_empty());
        }
        assert!(unverified.borrow().prepare_requests.is_empty());
        assert!(unverified.borrow().reserve_requests.is_empty());
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("local fallback panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "unverified local fallback uses the GTK viewport",
            (0.0, 800.0 - 64.0, 1280.0, 64.0),
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 2. state=verified with outputs=[] is distinct from unverified and
        // still produces no formal reserve.
        let empty = Rc::new(RefCell::new(TestLoginState::default()));
        let host_generation = login_hex_id('a');
        empty.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
        empty.borrow_mut().initial_views = vec![OutputViewRecord::Unverified {
            context: login_test_context(),
            host_generation: host_generation.clone(),
            reason: luwe_shell_core::architecture::login_input::Reason::AuthorityUnavailable,
        }];
        let state = build_login_state(application, 1280, 800, empty.clone());
        {
            let app = state.borrow();
            assert!(app.login_unverified, "state=unverified is no facts");
            assert!(!app.login_verified_empty);
            assert!(app.login_outputs.is_empty());
            assert!(app.controller.outputs().is_empty());
            assert!(app.surfaces.is_empty());
        }
        empty
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                1,
                Vec::new(),
            )));
        pump_until(
            Duration::from_secs(3),
            || state.borrow().login_verified_empty,
            "verified empty output view is distinct from unverified",
        );
        {
            let app = state.borrow();
            assert!(app.login_verified_empty);
            assert!(!app.login_unverified);
            assert!(app.login_outputs.is_empty());
            assert!(app.controller.outputs().is_empty());
            assert!(app.surfaces.is_empty());
        }
        assert!(empty.borrow().prepare_requests.is_empty());
        assert!(empty.borrow().reserve_requests.is_empty());
        state.borrow().window.destroy();
        pump_events(1);

        // 3. Verified 1920×1080 frame with an initial config width of 1280.
        let inner = Rc::new(RefCell::new(TestLoginState::default()));
        inner.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
        inner.borrow_mut().initial_views = vec![login_verified_view(
            &host_generation,
            20,
            vec![login_test_output(
                &output_id,
                &output_generation,
                (1920, 1080),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                true,
            )],
        )];
        let state = build_login_state(application, 1280, 800, inner.clone());
        {
            let app = state.borrow();
            assert!(!app.login_unverified);
            assert!(!app.login_verified_empty);
            assert_eq!(app.login_outputs.len(), 1);
            let facts = app
                .login_outputs
                .get(output_id.as_str())
                .expect("verified output");
            assert_eq!(
                facts.logical_size(),
                LoginSize {
                    width: 1920,
                    height: 1080
                }
            );
            assert_eq!(app.controller.outputs().len(), 1);
            assert_eq!(app.controller.outputs()[0].id.as_str(), output_id.as_str());
            let desktop = app
                .surfaces
                .get(&HostKey::desktop(output_id.as_str()))
                .expect("primary desktop surface");
            let desktop_window = desktop.window.as_ref().expect("desktop window");
            assert_eq!(desktop_window.size_request().0, 1920);
            assert_eq!(desktop_window.size_request().1, 1080);
            assert_eq!(
                app.surfaces.len(),
                1,
                "one desktop surface per verified output before attach"
            );
            assert!(desktop.member.is_none(), "desktop surface is not attached");
        }
        let prepare = inner.borrow().prepare_requests.clone();
        assert_eq!(
            prepare.len(),
            2,
            "each taskbar member calls prepare_host once"
        );
        let mut host_refs = Vec::new();
        for (index, (scope, seq, target, window, owner, rect, revision)) in
            prepare.iter().enumerate()
        {
            assert_eq!(target.output.id, output_id);
            assert_eq!(owner, &group_owner);
            assert_eq!(*revision, Counter(20));
            assert!(rect.nonzero());
            assert!(
                window.as_str() == "window.tasks" || window.as_str() == "window.tray",
                "unexpected panel window {window}"
            );
            let host = Ref {
                kind: RefKind::PanelHost,
                id: login_hex_id(if index == 0 { 'c' } else { 'd' }),
                generation: login_hex_id('e'),
            };
            host_refs.push(host.clone());
            inner.borrow_mut().event(LoginEvent::HostBound {
                scope: scope.clone(),
                seq: *seq,
                host,
                binding_id: Id::parse(&format!("{:032x}", 100 + index)).expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().attach_requests.len() == 2,
            "host bindings reach the dedicated panel surface attach",
        );
        {
            let source = inner.borrow();
            assert_eq!(source.attach_requests.len(), 2);
            let bindings: std::collections::BTreeSet<&Id> = source
                .attach_requests
                .iter()
                .map(|request| &request.4)
                .collect();
            assert_eq!(
                bindings.len(),
                2,
                "each taskbar member binds with a distinct binding id"
            );
            for (scope, attached_output, window, _host, _binding, has_surface) in
                &source.attach_requests
            {
                assert_eq!(attached_output, output_id.as_str());
                assert_eq!(scope.host_generation, host_generation);
                assert!(
                    *has_surface,
                    "attach receives the realized GTK host surface"
                );
                assert!(
                    window.as_str() == "window.tasks" || window.as_str() == "window.tray",
                    "unexpected attached member window {window}"
                );
            }
            assert!(
                source.attach_unmapped.iter().all(|unmapped| *unmapped),
                "every member attaches before the window is mapped"
            );
        }
        // Attach replies alone do not map a host or enable a reservation.
        pump_events(25);
        assert!(inner.borrow().reserve_requests.is_empty());

        // 4. The mapped host view advances the layout revision. Before the
        // matching confirmed receipt and view, the workspace stays 1080.
        let mapped_hosts: Vec<PanelHost> = prepare
            .iter()
            .enumerate()
            .map(|(index, (_, _, _, window, owner, rect, _))| PanelHost {
                window: window.clone(),
                owner: owner.clone(),
                host: host_refs[index].clone(),
                rect: *rect,
                state: HostState::Mapped,
            })
            .collect();
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                21,
                vec![Output {
                    hosts: mapped_hosts,
                    ..login_test_output(
                        &output_id,
                        &output_generation,
                        (1920, 1080),
                        Rect {
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                        },
                        true,
                    )
                }],
            )));
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().reserve_requests.len() == 1,
            "mapped host enables the group reservation wish",
        );
        let reserve = inner.borrow().reserve_requests[0].clone();
        assert_eq!(reserve.2.output.id, output_id);
        assert_eq!(reserve.3, group_owner);
        assert_eq!(reserve.4, Counter(21));
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("unconfirmed desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "unconfirmed reservation keeps the full 1080 workspace",
            (0.0, 0.0, 1920.0, 1080.0),
        );

        let request_id = login_hex_id('9');
        inner.borrow_mut().event(LoginEvent::ReserveGranted {
            scope: reserve.0.clone(),
            seq: reserve.1,
            request_id: request_id.clone(),
            expires_at_ns: Counter(1),
        });
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().set_requests.len() == 1,
            "request id produces set_panel_reservation",
        );
        let set = inner.borrow().set_requests[0].clone();
        assert_eq!(set.4, Counter(21));
        assert_eq!(set.5, request_id);
        assert_eq!(set.6, Edge::Bottom);
        assert_eq!(set.7, 80);
        let receipt = PanelReceipt {
            target: set.2.clone(),
            owner: set.3.clone(),
            expected_layout_revision: set.4,
            request_id: set.5.clone(),
            status: ReceiptStatusKind::Confirmed,
            decided_layout_revision: Some(Counter(22)),
            edge: Some(set.6),
            pixels: Some(set.7),
            reason: None,
        };
        inner.borrow_mut().event(LoginEvent::PanelReceipt {
            scope: set.0.clone(),
            receipt: receipt.clone(),
        });
        pump_events(30);
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let desktop = widget_named(root.upcast_ref(), "window.desktop")
            .expect("desktop before the matching view");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "confirmed receipt without the decided-revision view stays at 1080",
            (0.0, 0.0, 1920.0, 1080.0),
        );

        // 5. The view at the decided revision proves the actual reservation.
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                22,
                vec![Output {
                    work_area: Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1000,
                    },
                    reservations: vec![Reservation {
                        owner: set.3.clone(),
                        edge: set.6,
                        pixels: set.7,
                        request_id: set.5.clone(),
                        layout_revision: Counter(22),
                    }],
                    ..Output {
                        hosts: prepare
                            .iter()
                            .enumerate()
                            .map(|(index, (_, _, _, window, owner, rect, _))| PanelHost {
                                window: window.clone(),
                                owner: owner.clone(),
                                host: host_refs[index].clone(),
                                rect: *rect,
                                state: HostState::Mapped,
                            })
                            .collect(),
                        ..login_test_output(
                            &output_id,
                            &output_generation,
                            (1920, 1080),
                            Rect {
                                x: 0,
                                y: 0,
                                width: 1920,
                                height: 1080,
                            },
                            true,
                        )
                    }
                }],
            )));
        pump_events(30);
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let desktop = widget_named(root.upcast_ref(), "window.desktop").expect("confirmed desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "decided-revision view adopts the 80 px workspace reserve",
            (0.0, 0.0, 1920.0, 1000.0),
        );
        assert_eq!(
            state
                .borrow()
                .controller
                .outputs()
                .iter()
                .find(|output| output.id.as_str() == output_id.as_str())
                .map(|output| (output.logical_size.width, output.logical_size.height)),
            Some((1920.0, 1080.0))
        );

        destroy_login_state(&state);
    }

    fn destroy_login_state(state: &Rc<RefCell<AppState>>) {
        let windows = {
            let mut app = state.borrow_mut();
            app.destroyed = true;
            if let Some(content) = app.content.take() {
                if content.parent().is_some() {
                    super::detach_overlay_widget(content.upcast_ref());
                }
            }
            let mut motion = app.overlay_motion.borrow_mut();
            motion.fade_in_started = None;
            motion.fade_out = None;
            drop(motion);
            let windows: Vec<gtk4::Window> = app
                .surfaces
                .values()
                .filter_map(|surface| surface.window.clone())
                .collect();
            app.surfaces.clear();
            windows
        };
        state.borrow().window.destroy();
        for window in windows {
            window.destroy();
        }
        pump_events(1);
    }

    fn formal_login_resync_and_other_login_checks(application: &Application) {
        let host_generation = login_hex_id('a');
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let inner = Rc::new(RefCell::new(TestLoginState::default()));
        inner.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
        inner.borrow_mut().initial_views = vec![login_verified_view(
            &host_generation,
            10,
            vec![login_test_output(
                &output_id,
                &output_generation,
                (1920, 1080),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                true,
            )],
        )];
        let state = build_login_state(application, 1280, 800, inner.clone());
        assert_eq!(state.borrow().login_outputs.len(), 1);

        // A continuous replacement view keeps the verified output.
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                11,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (1920, 1080),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    true,
                )],
            )));
        pump_until(
            Duration::from_secs(3),
            || {
                state.borrow().login.as_ref().is_some_and(|login| {
                    login
                        .state
                        .verified_outputs()
                        .first()
                        .is_some_and(|facts| facts.layout_revision == Counter(11))
                })
            },
            "continuous replacement view advances the revision",
        );
        assert_eq!(state.borrow().login_outputs.len(), 1);

        // A subscription gap drops old facts until a fresh full read arrives.
        inner.borrow_mut().event(LoginEvent::Resync {
            context: login_test_context(),
            host_generation: host_generation.clone(),
        });
        pump_until(
            Duration::from_secs(3),
            || state.borrow().login_unverified && state.borrow().surfaces.is_empty(),
            "resync drops stale output facts and formal surfaces",
        );
        assert!(state.borrow().controller.outputs().is_empty());
        assert_eq!(inner.borrow().reserve_requests.len(), 0);

        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                13,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (1920, 1080),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    true,
                )],
            )));
        pump_until(
            Duration::from_secs(3),
            || state.borrow().login_outputs.len() == 1 && state.borrow().surfaces.len() == 1,
            "the new full read restores the verified output",
        );

        // Another login's registration cannot replace this session.
        let mut foreign = login_test_startup(&login_hex_id('c'), false, false);
        foreign.login = Ref::new(
            RefKind::Login,
            login_hex_id('2').as_str(),
            login_hex_id('2').as_str(),
        )
        .expect("foreign login ref");
        foreign.seats[0].context.login = foreign.login.clone();
        inner.borrow_mut().event(LoginEvent::Startup(Some(foreign)));
        pump_events(20);
        assert_eq!(state.borrow().login_outputs.len(), 1);
        assert_eq!(state.borrow().surfaces.len(), 1);

        // A host generation change invalidates the old scope; only the new
        // generation's full view can restore it.
        let new_host_generation = login_hex_id('d');
        inner
            .borrow_mut()
            .event(LoginEvent::Startup(Some(login_test_startup(
                &new_host_generation,
                false,
                false,
            ))));
        pump_until(
            Duration::from_secs(3),
            || state.borrow().login_outputs.is_empty(),
            "host generation change drops the old scope",
        );
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &new_host_generation,
                14,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (1920, 1080),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    true,
                )],
            )));
        pump_until(
            Duration::from_secs(3),
            || state.borrow().login_outputs.len() == 1 && state.borrow().surfaces.len() == 1,
            "new host generation view restores the output",
        );
        let prepare = inner.borrow().prepare_requests.clone();
        assert!(
            prepare
                .iter()
                .any(|request| request.0.host_generation == new_host_generation),
            "prepare_host follows the new host generation"
        );
        assert!(
            prepare
                .iter()
                .all(|request| request.0.host_generation != host_generation
                    || request.2.output.id == output_id),
            "old host generation only carried the earlier wishes"
        );
        destroy_login_state(&state);
    }

    fn formal_login_split_taskbar_checks(application: &Application) {
        let host_generation = login_hex_id('a');
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let group_owner = ObjectId::parse("group.bottom-taskbar").expect("group owner");
        let inner = Rc::new(RefCell::new(TestLoginState::default()));
        inner.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
        inner.borrow_mut().initial_views = vec![login_verified_view(
            &host_generation,
            20,
            vec![login_test_output(
                &output_id,
                &output_generation,
                (1920, 1080),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1080,
                },
                true,
            )],
        )];
        let state = build_login_state(application, 1280, 800, inner.clone());
        {
            let app = state.borrow();
            let desktop = app
                .surfaces
                .get(&HostKey::desktop(output_id.as_str()))
                .expect("desktop surface");
            let window = desktop.window.as_ref().expect("desktop window");
            assert_eq!(window.size_request().0, 1920);
            assert_eq!(window.size_request().1, 1080);
        }

        open_editor_for_test(&state);
        {
            let root = state.borrow().root.clone();
            find_focusable(root.upcast_ref(), "focus:editor-split-taskbar")
                .expect("formal split entry")
                .downcast::<gtk4::Button>()
                .expect("split replace button")
                .emit_clicked();
        }
        refresh_and_allocate(&state);
        {
            let root = state.borrow().root.clone();
            find_focusable(root.upcast_ref(), "focus:editor-close")
                .expect("close editor")
                .downcast::<gtk4::Button>()
                .expect("close editor button")
                .emit_clicked();
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        // Without a confirmed placeholder the workspace stays at the full
        // verified frame.
        let desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("unconfirmed desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "login unconfirmed split workspace keeps 1080",
            (0.0, 0.0, 1920.0, 1080.0),
        );

        // The mapped host view opens one reservation wish for the group.
        pump_until(
            Duration::from_secs(3),
            || {
                let source = inner.borrow();
                ["window.tasks-left", "window.tray-right"]
                    .iter()
                    .all(|window| {
                        source.prepare_requests.iter().any(|request| {
                            request.2.output.id == output_id && request.3.as_str() == *window
                        })
                    })
            },
            "split member prepare_host requests",
        );
        let prepare: Vec<_> = inner
            .borrow()
            .prepare_requests
            .iter()
            .filter(|request| {
                request.2.output.id == output_id
                    && matches!(
                        request.3.as_str(),
                        "window.tasks-left" | "window.tray-right"
                    )
            })
            .cloned()
            .collect();
        assert_eq!(prepare.len(), 2);
        let mut task_rect = None;
        let mut tray_rect = None;
        for request in &prepare {
            match request.3.as_str() {
                "window.tasks-left" => task_rect = Some(request.5),
                "window.tray-right" => tray_rect = Some(request.5),
                _ => {}
            }
        }
        assert_eq!(
            task_rect,
            Some(Rect {
                x: 654,
                y: 1080 - 64 - 16,
                width: 400,
                height: 64,
            }),
            "split tasks initial target"
        );
        assert_eq!(
            tray_rect,
            Some(Rect {
                x: 1066,
                y: 1080 - 64 - 16,
                width: 200,
                height: 64,
            }),
            "split tray initial target"
        );
        let group_center: f64 = 654.0 + (400.0 + 12.0 + 200.0) / 2.0;
        assert!(
            (group_center - 960.0).abs() < 0.05,
            "split group stays centered on the 1920 output: {group_center}"
        );
        let mut host_refs = Vec::new();
        for (index, request) in prepare.iter().enumerate() {
            let (scope, seq, _target, _window, _owner, rect, revision) = request;
            assert_eq!(*revision, Counter(20));
            assert_eq!(
                rect.y, 1000,
                "split member host rect keeps the floating bottom margin"
            );
            let host = Ref {
                kind: RefKind::PanelHost,
                id: login_hex_id(if index == 0 { 'c' } else { 'd' }),
                generation: login_hex_id('e'),
            };
            host_refs.push(host.clone());
            inner.borrow_mut().event(LoginEvent::HostBound {
                scope: scope.clone(),
                seq: *seq,
                host,
                binding_id: Id::parse(&format!("{:032x}", 200 + index)).expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().attach_requests.len() == 2,
            "split member host bindings reach attach",
        );
        {
            let source = inner.borrow();
            let bindings: std::collections::BTreeSet<&Id> = source
                .attach_requests
                .iter()
                .map(|request| &request.4)
                .collect();
            assert_eq!(bindings.len(), 2, "each member gets a distinct binding id");
            assert!(
                source.attach_unmapped.iter().all(|unmapped| *unmapped),
                "attach must happen before the member window is mapped"
            );
        }
        {
            let app = state.borrow();
            let tasks = surface_for_output_member(&app, output_id.as_str(), "window.tasks-left")
                .expect("tasks member surface");
            let tray = surface_for_output_member(&app, output_id.as_str(), "window.tray-right")
                .expect("tray member surface");
            assert_ne!(
                tasks.window.as_ref().map(|window| window.title()),
                tray.window.as_ref().map(|window| window.title()),
                "member windows are distinct native surfaces"
            );
            assert_eq!(
                tasks
                    .binding
                    .as_ref()
                    .map(|binding| binding.output_id.as_str()),
                Some(output_id.as_str())
            );
        }
        let mapped_hosts: Vec<PanelHost> = prepare
            .iter()
            .enumerate()
            .map(|(index, request)| PanelHost {
                window: request.3.clone(),
                owner: request.4.clone(),
                host: host_refs[index].clone(),
                rect: request.5,
                state: HostState::Mapped,
            })
            .collect();
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                21,
                vec![Output {
                    hosts: mapped_hosts.clone(),
                    ..login_test_output(
                        &output_id,
                        &output_generation,
                        (1920, 1080),
                        Rect {
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                        },
                        true,
                    )
                }],
            )));
        pump_until(
            Duration::from_secs(3),
            || !inner.borrow().reserve_requests.is_empty(),
            "mapped split hosts open the group reservation",
        );
        let reserve = inner.borrow().reserve_requests[0].clone();
        assert_eq!(reserve.2.output.id, output_id);
        assert_eq!(reserve.3, group_owner);
        assert_eq!(reserve.4, Counter(21));
        let request_id = login_hex_id('9');
        inner.borrow_mut().event(LoginEvent::ReserveGranted {
            scope: reserve.0.clone(),
            seq: reserve.1,
            request_id: request_id.clone(),
            expires_at_ns: Counter(1),
        });
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().set_requests.len() == 1,
            "granted split request produces set_panel_reservation",
        );
        let set = inner.borrow().set_requests[0].clone();
        assert_eq!(set.4, Counter(21));
        assert_eq!(set.5, request_id);
        assert_eq!(set.6, Edge::Bottom);
        assert_eq!(set.7, 80);
        inner.borrow_mut().event(LoginEvent::PanelReceipt {
            scope: set.0.clone(),
            receipt: PanelReceipt {
                target: set.2.clone(),
                owner: set.3.clone(),
                expected_layout_revision: set.4,
                request_id: set.5.clone(),
                status: ReceiptStatusKind::Confirmed,
                decided_layout_revision: Some(Counter(22)),
                edge: Some(set.6),
                pixels: Some(set.7),
                reason: None,
            },
        });
        pump_events(30);
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let desktop = widget_named(root.upcast_ref(), "window.desktop")
            .expect("desktop before the decided revision");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "confirmed split receipt waits for the decided-revision view",
            (0.0, 0.0, 1920.0, 1080.0),
        );

        // The decided-revision view supplies the authoritative work area.
        let authoritative_work_area = Rect {
            x: 24,
            y: 12,
            width: 1872,
            height: 976,
        };
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                22,
                vec![Output {
                    work_area: authoritative_work_area,
                    reservations: vec![Reservation {
                        owner: group_owner.clone(),
                        edge: Edge::Bottom,
                        pixels: 80,
                        request_id: set.5.clone(),
                        layout_revision: Counter(22),
                    }],
                    hosts: mapped_hosts,
                    ..login_test_output(
                        &output_id,
                        &output_generation,
                        (1920, 1080),
                        Rect {
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                        },
                        true,
                    )
                }],
            )));
        pump_until(
            Duration::from_secs(3),
            || {
                state.borrow().login.as_ref().is_some_and(|login| {
                    login.state.placeholder_confirmed(
                        output_id.as_str(),
                        state.borrow().assembly.as_ref().expect("assembly"),
                    )
                })
            },
            "verified reservation confirms the split placeholder",
        );
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let desktop = widget_named(root.upcast_ref(), "window.desktop").expect("confirmed desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "confirmed login split workspace adopts the authoritative work_area",
            (24.0, 12.0, 1872.0, 976.0),
        );

        // Effective task width 400 → 452 on the same 1920 logical output.
        let width_patch = luwe_shell_core::architecture::config::LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "window.tasks-left"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tasks-root", anchor = "bottom-start", reserve = "group-managed", width = 452 }
"#,
        )
        .expect("width replacement parses");
        {
            let mut app = state.borrow_mut();
            shell2::apply_layout_patch(&mut app, &width_patch)
                .expect("width input commits through the formal transaction");
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let left_page = member_page(&state, output_id.as_str(), "window.tasks-left");
        let right_page = member_page(&state, output_id.as_str(), "window.tray-right");
        let left = widget_named(left_page.upcast_ref(), "window.tasks-left").expect("wide tasks");
        let right = widget_named(right_page.upcast_ref(), "window.tray-right").expect("wide tray");
        assert_bounds(
            &left,
            left_page.upcast_ref(),
            "login 452 tasks member",
            (0.0, 0.0, 452.0, 64.0),
        );
        assert_bounds(
            &right,
            right_page.upcast_ref(),
            "login tray member stays 200 wide",
            (0.0, 0.0, 200.0, 64.0),
        );
        let reflowed_targets = {
            let app = state.borrow();
            app.login
                .as_ref()
                .expect("login")
                .state
                .host_targets_for_output(
                    output_id.as_str(),
                    app.assembly.as_ref().expect("assembly"),
                )
        };
        let left_target = reflowed_targets
            .iter()
            .find(|target| target.window.as_str() == "window.tasks-left")
            .expect("reflowed tasks target");
        let right_target = reflowed_targets
            .iter()
            .find(|target| target.window.as_str() == "window.tray-right")
            .expect("reflowed tray target");
        assert_eq!(
            (
                left_target.rect.x,
                left_target.rect.y,
                left_target.rect.width
            ),
            (628, 1080 - 64 - 16, 452)
        );
        assert_eq!(
            (
                right_target.rect.x,
                right_target.rect.y,
                right_target.rect.width
            ),
            (1092, 1080 - 64 - 16, 200)
        );
        let group_x = left_target.rect.x as f64;
        let group_width =
            (right_target.rect.x + right_target.rect.width - left_target.rect.x) as f64;
        assert!(
            (group_x + group_width / 2.0 - 960.0).abs() < 0.05,
            "login reflowed group stays centered on the 1920 output"
        );
        let desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("wide split desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "login reflowed desktop keeps the authoritative work_area",
            (24.0, 12.0, 1872.0, 976.0),
        );
        // The split member windows each call prepare_host once for this
        // verified output.
        let prepare = inner.borrow().prepare_requests.clone();
        for window in ["window.tasks-left", "window.tray-right"] {
            let calls: Vec<_> = prepare
                .iter()
                .filter(|request| request.2.output.id == output_id && request.3.as_str() == window)
                .collect();
            assert_eq!(
                calls.len(),
                1,
                "prepare_host once for {window}: {prepare:?}"
            );
            assert_eq!(calls[0].4, group_owner);
            assert_eq!(calls[0].6, Counter(20));
        }
        // Counterexample: keeping the old 400 px width would keep the x at
        // 654 instead of the observed 628.
        let fixed_400 = luwe_shell_core::architecture::geometry::layout_horizontal_group(
            luwe_shell_core::model::Size::new(1920.0, 1080.0),
            &[
                luwe_shell_core::architecture::geometry::TaskbarWindowSpec::flexible(
                    "window.tasks-left",
                    400.0,
                    128.0,
                    1.0,
                    64.0,
                ),
                luwe_shell_core::architecture::geometry::TaskbarWindowSpec::fixed(
                    "window.tray-right",
                    200.0,
                    64.0,
                ),
            ],
            luwe_shell_core::architecture::geometry::TASKBAR_HORIZONTAL_GAP,
            16.0,
        );
        assert_eq!(fixed_400.windows[0].rect.x, 654.0);
        assert_ne!(
            fixed_400.windows[0].rect.x,
            f64::from(left_target.rect.x),
            "fixed-400 counterexample must fail the 452 geometry assertion"
        );
        destroy_login_state(&state);
    }

    fn formal_login_two_output_checks(application: &Application) {
        let host_generation = login_hex_id('a');
        let output_a = login_hex_id('f');
        let output_b = login_hex_id('e');
        let generation_a = login_hex_id('b');
        let generation_b = login_hex_id('c');
        let full = Rect {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
        };
        let two_outputs = |inner: &Rc<RefCell<TestLoginState>>| {
            inner.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
            inner.borrow_mut().initial_views = vec![login_verified_view(
                &host_generation,
                1,
                vec![
                    login_test_output(&output_a, &generation_a, (1280, 800), full, true),
                    login_test_output(&output_b, &generation_b, (1280, 800), full, false),
                ],
            )];
        };

        let inner = Rc::new(RefCell::new(TestLoginState::default()));
        two_outputs(&inner);
        let state = build_login_state(application, 1280, 800, inner.clone());
        {
            let app = state.borrow();
            assert_eq!(
                app.surfaces.len(),
                2,
                "both authorized outputs mount a desktop surface"
            );
            assert_eq!(active_output_id(&app), Some(output_a.as_str()));
            let primary = app
                .surfaces
                .get(&HostKey::desktop(output_a.as_str()))
                .expect("primary desktop surface");
            assert!(
                primary.window.is_some(),
                "the primary output uses its own ordinary desktop window"
            );
            let sibling = app
                .surfaces
                .get(&HostKey::desktop(output_b.as_str()))
                .expect("sibling desktop surface");
            let sibling_window = sibling.window.clone().expect("second native window");
            assert_ne!(
                sibling_window.title().as_deref(),
                Some("LUWE Shell"),
                "the second output has its own native host window"
            );
        }
        let prepare = inner.borrow().prepare_requests.clone();
        assert_eq!(
            prepare.len(),
            4,
            "each output's two taskbar hosts call prepare_host once: {prepare:?}"
        );
        let mut keys = std::collections::BTreeSet::new();
        for request in &prepare {
            assert!(
                keys.insert((request.2.output.id.clone(), request.3.clone())),
                "prepare_host is bound once per output/window: {prepare:?}"
            );
            assert!(request.2.output.id == output_a || request.2.output.id == output_b);
        }
        assert!(inner.borrow().reserve_requests.is_empty());

        // Each output's host bindings attach to its own realized GTK surface.
        let prepare_snapshot = inner.borrow().prepare_requests.clone();
        for (index, request) in prepare_snapshot.iter().enumerate() {
            let host = Ref {
                kind: RefKind::PanelHost,
                id: Id::parse(&format!("{:032x}", 100 + index)).expect("host id"),
                generation: login_hex_id('d'),
            };
            inner.borrow_mut().event(LoginEvent::HostBound {
                scope: request.0.clone(),
                seq: request.1,
                host,
                binding_id: Id::parse(&format!("{:032x}", 300 + index)).expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || inner.borrow().attach_requests.len() == 4,
            "both outputs reach attach on their own realized surface",
        );
        {
            let source = inner.borrow();
            let attached_a = source
                .attach_requests
                .iter()
                .filter(|request| request.1 == output_a.as_str())
                .count();
            let attached_b = source
                .attach_requests
                .iter()
                .filter(|request| request.1 == output_b.as_str())
                .count();
            assert_eq!((attached_a, attached_b), (2, 2));
            assert!(
                source.attach_requests.iter().all(|request| request.5),
                "every attach receives its output's realized GTK surface"
            );
            let bindings: std::collections::BTreeSet<&Id> = source
                .attach_requests
                .iter()
                .map(|request| &request.4)
                .collect();
            assert_eq!(bindings.len(), 4, "all four member bindings are distinct");
            assert!(
                source.attach_unmapped.iter().all(|unmapped| *unmapped),
                "member windows are not mapped when attach runs"
            );
        }

        // Make the primary output's three trigger projections unavailable;
        // the sibling keeps its six-card root.
        {
            let mut app = state.borrow_mut();
            let mut assembly = app.assembly.take().expect("formal assembly");
            for provider in ["org.luwe.network", "org.luwe.audio", "org.luwe.battery"] {
                assembly.set_output_provider_unavailable(
                    output_a.as_str(),
                    provider,
                    "输出 a 投影缺失",
                );
            }
            app.assembly = Some(assembly);
        }
        refresh_and_allocate(&state);
        assert_eq!(active_output_id(&state.borrow()), Some(output_a.as_str()));
        let page_a = member_page(&state, output_a.as_str(), "window.tray");
        let entry_a = find_focusable(page_a.upcast_ref(), "focus:panel-quick").expect("a entry");
        assert!(entry_a.has_css_class("quick-trigger-placeholder"));
        let entry_a_bounds = bounds_in(&entry_a, page_a.upcast_ref());
        assert!(
            (entry_a_bounds.2 - 40.0).abs() < 0.5 && (entry_a_bounds.3 - 40.0).abs() < 0.5,
            "a all-missing entry keeps the 40x40 size: {entry_a_bounds:?}"
        );

        // Activate the sibling's real entry first: it opens its own six-card
        // quick settings without moving the primary output.
        let page_b = member_page(&state, output_b.as_str(), "window.tray");
        let entry_b = find_focusable(page_b.upcast_ref(), "focus:panel-quick").expect("b entry");
        assert!(!entry_b.has_css_class("quick-trigger-placeholder"));
        entry_b
            .downcast::<gtk4::Button>()
            .expect("b quick button")
            .emit_clicked();
        refresh_and_allocate(&state);
        assert_eq!(active_output_id(&state.borrow()), Some(output_b.as_str()));
        assert_eq!(
            state.borrow().active_quick_output.as_deref(),
            Some(output_b.as_str())
        );
        {
            let root = state.borrow().root.clone();
            burn_six_card_assertions(
                root.upcast_ref(),
                &widgets_with_class(root.upcast_ref(), "quick-card"),
            );
            assert_eq!(
                state
                    .borrow()
                    .controller
                    .snapshot()
                    .and_then(|snapshot| snapshot.layout.primary_output.clone())
                    .map(|output| output.as_str().to_string()),
                Some(output_a.as_str().to_string()),
                "activating b never moves the primary output"
            );
        }

        // Revoking a leaves the sibling's mounted surface, open stack and
        // active quick instance untouched.
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                2,
                vec![login_test_output(
                    &output_b,
                    &generation_b,
                    (1280, 800),
                    full,
                    false,
                )],
            )));
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .surfaces
                    .values()
                    .all(|surface| surface.surface_output != output_a.as_str())
            },
            "revoking a unmounts only its own surface",
        );
        {
            let app = state.borrow();
            assert!(!app
                .surfaces
                .contains_key(&HostKey::desktop(output_a.as_str())));
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_b.as_str())));
            assert_eq!(active_output_id(&app), Some(output_b.as_str()));
            assert_eq!(app.active_quick_output.as_deref(), Some(output_b.as_str()));
            assert_eq!(app.controller.overlay(), Some(&ShellOverlay::QuickSettings));
        }
        refresh_and_allocate(&state);
        {
            let root = state.borrow().root.clone();
            burn_six_card_assertions(
                root.upcast_ref(),
                &widgets_with_class(root.upcast_ref(), "quick-card"),
            );
        }

        // Reconnecting a uses a new output generation and new host bindings;
        // the old bindings are not reused.
        let generation_a2 = login_hex_id('d');
        inner
            .borrow_mut()
            .event(LoginEvent::OutputView(login_verified_view(
                &host_generation,
                3,
                vec![
                    login_test_output(&output_b, &generation_b, (1280, 800), full, false),
                    login_test_output(&output_a, &generation_a2, (1280, 800), full, true),
                ],
            )));
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .surfaces
                    .contains_key(&HostKey::desktop(output_a.as_str()))
            },
            "reconnecting a mounts a new surface",
        );
        let prepare = inner.borrow().prepare_requests.clone();
        assert!(
            prepare.iter().any(|request| request.2.output.id == output_a
                && request.2.output.generation == generation_a2),
            "reconnected a binds against its new output generation"
        );
        assert!(
            prepare
                .iter()
                .filter(|request| request.2.output.id == output_a)
                .all(|request| request.2.output.generation != generation_a
                    || request.0.host_generation == host_generation),
            "old a bindings remain from the first generation only"
        );
        destroy_login_state(&state);

        // panel_allowed=false keeps the output readable but sends no
        // prepare_host, attach or reservation wish.
        let denied = Rc::new(RefCell::new(TestLoginState::default()));
        denied.borrow_mut().startup = Some(login_test_startup(&host_generation, false, false));
        denied.borrow_mut().initial_views = vec![login_verified_view(
            &host_generation,
            1,
            vec![
                login_test_output(&output_a, &generation_a, (1280, 800), full, true),
                Output {
                    panel_allowed: false,
                    ..login_test_output(&output_b, &generation_b, (1280, 800), full, false)
                },
            ],
        )];
        let state = build_login_state(application, 1280, 800, denied.clone());
        assert_eq!(
            state.borrow().surfaces.len(),
            2,
            "panel_allowed=false keeps ordinary desktops but mounts no panel surface"
        );
        assert!(
            state
                .borrow()
                .surfaces
                .values()
                .all(|surface| surface.member.is_none()),
            "panel_allowed=false mounts no member surfaces"
        );
        assert!(denied
            .borrow()
            .prepare_requests
            .iter()
            .all(|request| { request.2.output.id != output_b }));
        assert!(denied.borrow().reserve_requests.is_empty());
        assert!(denied.borrow().attach_requests.is_empty());
        destroy_login_state(&state);
    }

    fn formal_panel_gate_and_attach_checks(application: &Application) {
        let host_generation = login_hex_id('a');
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let missing_panel = luwe_shell_core::architecture::login_input::Endpoint {
            socket_path: "/nonexistent/luwe-panel-wayland.sock".into(),
            generation: login_hex_id('e'),
        };
        assert!(
            crate::panel_wayland::display_for_endpoint(&missing_panel).is_none(),
            "a missing panel socket must not fall back to the default display"
        );
        let view = |host_generation: &Id| {
            login_verified_view(
                host_generation,
                20,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (1280, 800),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1280,
                        height: 800,
                    },
                    true,
                )],
            )
        };

        // No registered panel Wayland endpoint: emit zero host actions while
        // keeping the ordinary desktop window available.
        let mut unavailable = login_test_startup(&host_generation, false, false);
        let Availability::Bound { value: host } = &mut unavailable.seats[0].host else {
            panic!("test host endpoint");
        };
        host.panel_wayland = Availability::Unavailable {
            reason: luwe_shell_core::architecture::login_input::Reason::AuthorityUnavailable,
        };
        let inner = Rc::new(RefCell::new(TestLoginState {
            startup: Some(unavailable),
            initial_views: vec![view(&host_generation)],
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, inner.clone());
        {
            let app = state.borrow();
            assert_eq!(app.surfaces.len(), 1, "ordinary desktop remains");
            assert!(app
                .surfaces
                .values()
                .all(|surface| surface.member.is_none()));
        }
        assert!(
            inner.borrow().prepare_requests.is_empty(),
            "panel_wayland unavailable emits zero prepare_host calls"
        );
        assert!(inner.borrow().reserve_requests.is_empty());
        assert!(inner.borrow().attach_requests.is_empty());
        destroy_login_state(&state);

        // A denied attach destroys the member window without presenting it
        // and does not retry the same binding.
        let denied = Rc::new(RefCell::new(TestLoginState {
            startup: Some(login_test_startup(&host_generation, false, false)),
            initial_views: vec![view(&host_generation)],
            attach_outcome: Some(PanelAttachOutcome::Denied("not_authorized".into())),
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, denied.clone());
        let prepare = denied.borrow().prepare_requests.clone();
        assert_eq!(
            prepare.len(),
            2,
            "both members attempt one prepared binding"
        );
        for (index, request) in prepare.iter().enumerate() {
            denied.borrow_mut().event(LoginEvent::HostBound {
                scope: request.0.clone(),
                seq: request.1,
                host: Ref {
                    kind: RefKind::PanelHost,
                    id: Id::parse(&format!("{:032x}", 0xc000 + index)).expect("host id"),
                    generation: login_hex_id('d'),
                },
                binding_id: Id::parse(&format!("{:032x}", 0xd000 + index)).expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || denied.borrow().attach_requests.len() == 2,
            "denied attach calls reach the provider",
        );
        pump_events(25);
        {
            let app = state.borrow();
            assert!(
                app.surfaces
                    .values()
                    .all(|surface| surface.member.is_none()),
                "denied member windows are destroyed instead of presented"
            );
        }
        assert!(
            denied
                .borrow()
                .attach_unmapped
                .iter()
                .all(|unmapped| *unmapped),
            "denied attach runs while the window is still unmapped"
        );
        assert_eq!(
            denied.borrow().prepare_requests.len(),
            2,
            "a denied binding is not re-prepared in the same scope"
        );
        destroy_login_state(&state);
    }

    fn login_panel_second_context() -> Context {
        let mut context = login_test_context();
        context.seat = Ref::new(
            RefKind::Seat,
            login_hex_id('4').as_str(),
            login_hex_id('5').as_str(),
        )
        .expect("second seat ref");
        context.attachment_generation = login_hex_id('6');
        context
    }

    fn login_panel_startup(
        host_generation_a: &Id,
        host_generation_b: &Id,
        panel_a: &Endpoint,
        panel_b: &Endpoint,
    ) -> Startup {
        let mut startup = login_test_startup(host_generation_a, false, false);
        let Availability::Bound { value: host_a } = &mut startup.seats[0].host else {
            panic!("first host endpoint");
        };
        host_a.panel_wayland = Availability::Bound {
            value: panel_a.clone(),
        };
        let mut seat_b = startup.seats[0].clone();
        seat_b.context = login_panel_second_context();
        seat_b.host = Availability::Bound {
            value: HostEndpoint {
                control: Endpoint {
                    socket_path: "/run/user/1000/luwe-host-control-b.sock".into(),
                    generation: login_hex_id('7'),
                },
                panel_wayland: Availability::Bound {
                    value: panel_b.clone(),
                },
                host_generation: host_generation_b.clone(),
            },
        };
        startup.seats.push(seat_b);
        startup
    }

    fn login_scoped_view(
        context: &Context,
        host_generation: &Id,
        outputs: Vec<Output>,
    ) -> OutputViewRecord {
        OutputViewRecord::Verified {
            context: context.clone(),
            host_generation: host_generation.clone(),
            layout_revision: Counter(1),
            outputs,
        }
    }

    fn member_keys_for(app: &AppState, output_id: &str) -> Vec<HostKey> {
        app.surfaces
            .keys()
            .filter(|key| key.output_id == output_id && key.window.is_some())
            .cloned()
            .collect()
    }

    fn formal_panel_endpoint_lifecycle_checks(application: &Application) {
        let host_generation_a = login_hex_id('a');
        let host_generation_b = login_hex_id('c');
        let output_id_a = login_hex_id('f');
        let output_id_b = login_hex_id('e');
        let output_generation_a = login_hex_id('b');
        let output_generation_b = login_hex_id('d');
        let endpoint_a = Endpoint {
            socket_path: "/run/user/1000/luwe-panel-wayland.sock".into(),
            generation: login_hex_id('1'),
        };
        let endpoint_a_next = Endpoint {
            socket_path: "/run/user/1000/luwe-panel-wayland.sock".into(),
            generation: login_hex_id('2'),
        };
        let endpoint_b = Endpoint {
            socket_path: "/run/user/1000/luwe-panel-wayland-b.sock".into(),
            generation: login_hex_id('3'),
        };
        let full = Rect {
            x: 0,
            y: 0,
            width: 1280,
            height: 800,
        };
        let output_a =
            login_test_output(&output_id_a, &output_generation_a, (1280, 800), full, true);
        let output_b =
            login_test_output(&output_id_b, &output_generation_b, (1280, 800), full, false);
        let context_a = login_test_context();
        let context_b = login_panel_second_context();
        let views = || {
            vec![
                login_scoped_view(&context_a, &host_generation_a, vec![output_a.clone()]),
                login_scoped_view(&context_b, &host_generation_b, vec![output_b.clone()]),
            ]
        };

        // Initial missing endpoint: the affected seat emits no host or reserve
        // actions while its sibling seat still mounts its members.
        let mut missing = login_panel_startup(
            &host_generation_a,
            &host_generation_b,
            &endpoint_a,
            &endpoint_b,
        );
        let Availability::Bound {
            value: missing_host,
        } = &mut missing.seats[0].host
        else {
            panic!("first host endpoint");
        };
        missing_host.panel_wayland = Availability::Unavailable {
            reason: Reason::NotReady,
        };
        let missing_state = Rc::new(RefCell::new(TestLoginState {
            startup: Some(missing),
            initial_views: views(),
            auto_bind_hosts: true,
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, missing_state.clone());
        pump_until(
            Duration::from_secs(3),
            || {
                let app = state.borrow();
                member_keys_for(&app, output_id_b.as_str()).len() == 2
            },
            "missing panel Wayland endpoint keeps the sibling output mounting",
        );
        {
            let app = state.borrow();
            assert!(member_keys_for(&app, output_id_a.as_str()).is_empty());
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_a.as_str())));
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_b.as_str())));
        }
        assert!(
            missing_state
                .borrow()
                .prepare_requests
                .iter()
                .all(|request| request.0.context != context_a),
            "missing panel Wayland endpoint emits zero prepare_host calls"
        );
        assert!(
            missing_state
                .borrow()
                .attach_requests
                .iter()
                .all(|request| request.0.context != context_a),
            "missing panel Wayland endpoint emits zero attach_host calls"
        );
        assert!(missing_state
            .borrow()
            .reserve_requests
            .iter()
            .all(|request| request.0.context != context_a));
        destroy_login_state(&state);

        // Revocation: the endpoint becomes Unavailable while the output stays
        // verified with the same generation. Its member windows are destroyed;
        // the sibling seat and both ordinary desktop surfaces remain.
        let revocation = Rc::new(RefCell::new(TestLoginState {
            startup: Some(login_panel_startup(
                &host_generation_a,
                &host_generation_b,
                &endpoint_a,
                &endpoint_b,
            )),
            initial_views: views(),
            auto_bind_hosts: true,
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, revocation.clone());
        pump_until(
            Duration::from_secs(3),
            || {
                let app = state.borrow();
                member_keys_for(&app, output_id_a.as_str()).len() == 2
                    && member_keys_for(&app, output_id_b.as_str()).len() == 2
            },
            "both seats mount their member windows before revoking panel Wayland",
        );
        let (
            member_keys_a,
            old_windows_a,
            member_keys_b,
            old_windows_b,
            old_desktop_a,
            old_desktop_b,
        ) = {
            let app = state.borrow();
            let keys_a = member_keys_for(&app, output_id_a.as_str());
            let keys_b = member_keys_for(&app, output_id_b.as_str());
            let windows_a = keys_a
                .iter()
                .map(|key| {
                    app.surfaces
                        .get(key)
                        .and_then(|surface| surface.window.clone())
                        .expect("member window")
                })
                .collect::<Vec<_>>();
            let windows_b = keys_b
                .iter()
                .map(|key| {
                    app.surfaces
                        .get(key)
                        .and_then(|surface| surface.window.clone())
                        .expect("member window")
                })
                .collect::<Vec<_>>();
            for key in &keys_a {
                assert_eq!(
                    app.surfaces
                        .get(key)
                        .and_then(|surface| surface.panel_wayland.as_ref()),
                    Some(&endpoint_a),
                    "member surface records its panel Wayland endpoint"
                );
            }
            let desktop_a = app
                .surfaces
                .get(&HostKey::desktop(output_id_a.as_str()))
                .and_then(|surface| surface.window.clone());
            let desktop_b = app
                .surfaces
                .get(&HostKey::desktop(output_id_b.as_str()))
                .and_then(|surface| surface.window.clone());
            (keys_a, windows_a, keys_b, windows_b, desktop_a, desktop_b)
        };
        let before = {
            let log = revocation.borrow();
            (
                log.prepare_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.attach_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.reserve_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
            )
        };
        let mut revoked = revocation.borrow().startup.clone().expect("startup");
        let Availability::Bound {
            value: revoked_host,
        } = &mut revoked.seats[0].host
        else {
            panic!("first host endpoint");
        };
        revoked_host.panel_wayland = Availability::Unavailable {
            reason: Reason::NotReady,
        };
        revocation
            .borrow_mut()
            .event(LoginEvent::Startup(Some(revoked)));
        pump_until(
            Duration::from_secs(3),
            || {
                let app = state.borrow();
                member_keys_for(&app, output_id_a.as_str()).is_empty()
                    && member_keys_for(&app, output_id_b.as_str()).len() == 2
            },
            "revoking panel Wayland removes only that seat's member surfaces",
        );
        for window in &old_windows_a {
            assert!(
                !window.is_visible(),
                "revoking panel Wayland destroys the old member windows"
            );
        }
        {
            let app = state.borrow();
            for key in &member_keys_a {
                assert!(!app.surfaces.contains_key(key));
            }
            for key in &member_keys_b {
                let surface = app.surfaces.get(key).expect("sibling member surface");
                assert_eq!(surface.panel_wayland.as_ref(), Some(&endpoint_b));
                assert!(
                    surface
                        .window
                        .as_ref()
                        .is_some_and(|window| window.is_visible()),
                    "sibling member windows stay presented"
                );
            }
            for window in &old_windows_b {
                assert!(window.is_visible(), "sibling member windows stay presented");
            }
            assert!(old_desktop_a
                .as_ref()
                .is_some_and(|window| window.is_visible()));
            assert!(old_desktop_b
                .as_ref()
                .is_some_and(|window| window.is_visible()));
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_a.as_str())));
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_b.as_str())));
        }
        let after = {
            let log = revocation.borrow();
            (
                log.prepare_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.attach_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.reserve_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
            )
        };
        assert_eq!(
            after, before,
            "revoked scope emits zero prepare_host, attach_host or reserve_panel calls"
        );
        pump_events(30);
        let later = {
            let log = revocation.borrow();
            (
                log.prepare_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.attach_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.reserve_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
            )
        };
        assert_eq!(
            later, before,
            "revoked scope stays silent on later timer ticks"
        );
        destroy_login_state(&state);

        // Endpoint generation change: old windows and bindings are invalidated
        // first; no member window appears before the new HostBound/attach.
        let generation = Rc::new(RefCell::new(TestLoginState {
            startup: Some(login_panel_startup(
                &host_generation_a,
                &host_generation_b,
                &endpoint_a,
                &endpoint_b,
            )),
            initial_views: views(),
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, generation.clone());
        let initial_prepare = generation.borrow().prepare_requests.clone();
        assert_eq!(
            initial_prepare.len(),
            4,
            "two seats each prepare their two member hosts"
        );
        for (index, request) in initial_prepare.iter().enumerate() {
            generation.borrow_mut().event(LoginEvent::HostBound {
                scope: request.0.clone(),
                seq: request.1,
                host: Ref {
                    kind: RefKind::PanelHost,
                    id: Id::parse(&format!("{:032x}", 0x1000usize + index)).expect("host id"),
                    generation: login_hex_id('9'),
                },
                binding_id: Id::parse(&format!("{:032x}", 0x2000usize + index))
                    .expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || generation.borrow().attach_requests.len() == 4,
            "initial panel hosts attach on both seats",
        );
        let (member_keys_a, member_keys_b, old_windows_a, old_windows_b, old_bindings_a) = {
            let app = state.borrow();
            let log = generation.borrow();
            let keys_a = member_keys_for(&app, output_id_a.as_str());
            let keys_b = member_keys_for(&app, output_id_b.as_str());
            assert_eq!(keys_a.len(), 2);
            assert_eq!(keys_b.len(), 2);
            let windows_a = keys_a
                .iter()
                .map(|key| {
                    app.surfaces
                        .get(key)
                        .and_then(|surface| surface.window.clone())
                        .expect("member window")
                })
                .collect::<Vec<_>>();
            let windows_b = keys_b
                .iter()
                .map(|key| {
                    app.surfaces
                        .get(key)
                        .and_then(|surface| surface.window.clone())
                        .expect("member window")
                })
                .collect::<Vec<_>>();
            let bindings_a = log
                .attach_requests
                .iter()
                .filter(|request| {
                    request.0.context == context_a && request.1 == output_id_a.as_str()
                })
                .map(|request| request.4.clone())
                .collect::<Vec<_>>();
            assert_eq!(bindings_a.len(), 2);
            (keys_a, keys_b, windows_a, windows_b, bindings_a)
        };
        let (prepare_a_before, attach_a_before) = {
            let log = generation.borrow();
            (
                log.prepare_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
                log.attach_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count(),
            )
        };
        let mut next = generation.borrow().startup.clone().expect("startup");
        let Availability::Bound { value: next_host } = &mut next.seats[0].host else {
            panic!("first host endpoint");
        };
        next_host.panel_wayland = Availability::Bound {
            value: endpoint_a_next.clone(),
        };
        generation
            .borrow_mut()
            .event(LoginEvent::Startup(Some(next)));
        pump_until(
            Duration::from_secs(3),
            || {
                let app = state.borrow();
                member_keys_for(&app, output_id_a.as_str()).is_empty()
                    && member_keys_for(&app, output_id_b.as_str()).len() == 2
            },
            "changing panel Wayland generation destroys the old member surfaces",
        );
        for window in &old_windows_a {
            assert!(
                !window.is_visible(),
                "changing panel Wayland generation destroys the old member windows"
            );
        }
        {
            let app = state.borrow();
            for key in &member_keys_a {
                assert!(!app.surfaces.contains_key(key));
            }
            for key in &member_keys_b {
                let surface = app.surfaces.get(key).expect("sibling member surface");
                assert_eq!(surface.panel_wayland.as_ref(), Some(&endpoint_b));
                assert!(surface
                    .window
                    .as_ref()
                    .is_some_and(|window| window.is_visible()));
            }
        }
        pump_until(
            Duration::from_secs(3),
            || {
                generation
                    .borrow()
                    .prepare_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count()
                    == prepare_a_before + member_keys_a.len()
            },
            "changing panel Wayland generation re-prepares the member hosts",
        );
        assert!(
            member_keys_for(&state.borrow(), output_id_a.as_str()).is_empty(),
            "the new member window is not presented before the new binding returns"
        );
        assert_eq!(
            generation
                .borrow()
                .attach_requests
                .iter()
                .filter(|request| request.0.context == context_a)
                .count(),
            attach_a_before,
            "no attach is issued before the new host binding returns"
        );
        let new_prepare = generation
            .borrow()
            .prepare_requests
            .iter()
            .filter(|request| request.0.context == context_a)
            .skip(prepare_a_before)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(new_prepare.len(), member_keys_a.len());
        for (index, request) in new_prepare.iter().enumerate() {
            generation.borrow_mut().event(LoginEvent::HostBound {
                scope: request.0.clone(),
                seq: request.1,
                host: Ref {
                    kind: RefKind::PanelHost,
                    id: Id::parse(&format!("{:032x}", 0x3000usize + index)).expect("host id"),
                    generation: login_hex_id('9'),
                },
                binding_id: Id::parse(&format!("{:032x}", 0x4000usize + index))
                    .expect("binding id"),
                expires_at_ns: Counter(1),
            });
        }
        pump_until(
            Duration::from_secs(3),
            || {
                let attached = generation
                    .borrow()
                    .attach_requests
                    .iter()
                    .filter(|request| request.0.context == context_a)
                    .count();
                if attached != attach_a_before + new_prepare.len() {
                    return false;
                }
                let app = state.borrow();
                member_keys_for(&app, output_id_a.as_str()).len() == 2
            },
            "the new panel Wayland binding attaches and creates the member windows",
        );
        {
            let log = generation.borrow();
            let new_bindings = (0..new_prepare.len())
                .map(|index| {
                    Id::parse(&format!("{:032x}", 0x4000usize + index)).expect("binding id")
                })
                .collect::<Vec<_>>();
            let new_attaches = log
                .attach_requests
                .iter()
                .enumerate()
                .filter(|(_, request)| request.0.context == context_a)
                .skip(attach_a_before)
                .collect::<Vec<_>>();
            assert_eq!(new_attaches.len(), new_prepare.len());
            for (position, request) in &new_attaches {
                assert!(
                    !old_bindings_a.contains(&request.4),
                    "the new member attach does not reuse an old binding id"
                );
                assert!(
                    new_bindings.contains(&request.4),
                    "the new member attach uses the new binding id"
                );
                assert_eq!(
                    log.attach_endpoints[*position], endpoint_a_next,
                    "the new member attach uses the new panel Wayland endpoint"
                );
                assert!(
                    log.attach_unmapped[*position],
                    "the new member attach still runs while the window is unmapped"
                );
            }
        }
        {
            let app = state.borrow();
            let keys_a = member_keys_for(&app, output_id_a.as_str());
            assert_eq!(keys_a.len(), 2);
            for key in &keys_a {
                let surface = app.surfaces.get(key).expect("new member surface");
                assert_eq!(
                    surface.panel_wayland.as_ref(),
                    Some(&endpoint_a_next),
                    "the new member surface records the new panel Wayland generation"
                );
                assert!(
                    surface
                        .window
                        .as_ref()
                        .is_some_and(|window| window.is_visible()),
                    "the new member window is presented after attach succeeds"
                );
            }
            for key in &member_keys_b {
                let surface = app.surfaces.get(key).expect("sibling member surface");
                assert_eq!(surface.panel_wayland.as_ref(), Some(&endpoint_b));
                assert!(surface
                    .window
                    .as_ref()
                    .is_some_and(|window| window.is_visible()));
            }
            for window in &old_windows_b {
                assert!(
                    window.is_visible(),
                    "sibling output member windows stay presented across the generation change"
                );
            }
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_a.as_str())));
            assert!(app
                .surfaces
                .contains_key(&HostKey::desktop(output_id_b.as_str())));
        }
        destroy_login_state(&state);
    }

    fn formal_login_capture_registration_checks(application: &Application) {
        let host_generation = login_hex_id('a');
        let output_id = login_hex_id('f');
        let output_generation = login_hex_id('b');
        let inner = Rc::new(RefCell::new(TestLoginState {
            startup: Some(login_test_startup(&host_generation, true, false)),
            initial_views: vec![login_verified_view(
                &host_generation,
                1,
                vec![login_test_output(
                    &output_id,
                    &output_generation,
                    (1280, 800),
                    Rect {
                        x: 0,
                        y: 0,
                        width: 1280,
                        height: 800,
                    },
                    true,
                )],
            )],
            derive_capture_from_startup: true,
            ..TestLoginState::default()
        }));
        let state = build_login_state(application, 1280, 800, inner.clone());
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .controller
                    .quick_snapshot()
                    .is_some_and(|quick| {
                        quick.capture.screenshot_capability == CaptureCapability::Available
                    })
            },
            "registered screenshot endpoint opens only screenshot",
        );
        {
            let quick = state
                .borrow()
                .controller
                .quick_snapshot()
                .cloned()
                .expect("quick");
            assert_eq!(
                quick.capture.screenshot_capability,
                CaptureCapability::Available
            );
            assert!(
                !quick.capture.recording_capability.is_available(),
                "recording stays disabled without ScreenCast and recorder"
            );
        }
        inner
            .borrow_mut()
            .event(LoginEvent::Startup(Some(login_test_startup(
                &host_generation,
                true,
                true,
            ))));
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .controller
                    .quick_snapshot()
                    .is_some_and(|quick| quick.capture.recording_capability.is_available())
            },
            "verified ScreenCast and recorder open recording",
        );
        let mut recorder_missing = login_test_startup(&host_generation, true, true);
        recorder_missing.seats[0].recorder = Availability::Unavailable {
            reason: luwe_shell_core::architecture::login_input::Reason::Revoked,
        };
        inner
            .borrow_mut()
            .event(LoginEvent::Startup(Some(recorder_missing)));
        pump_until(
            Duration::from_secs(3),
            || {
                state
                    .borrow()
                    .controller
                    .quick_snapshot()
                    .is_some_and(|quick| !quick.capture.recording_capability.is_available())
            },
            "losing the recorder closes recording but not screenshot",
        );
        let quick = state
            .borrow()
            .controller
            .quick_snapshot()
            .cloned()
            .expect("quick");
        assert_eq!(
            quick.capture.screenshot_capability,
            CaptureCapability::Available
        );
        destroy_login_state(&state);
    }

    fn set_brightness_projection(
        state: &Rc<RefCell<AppState>>,
        brightness: Option<BrightnessView>,
    ) {
        let mut app = state.borrow_mut();
        let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
        snapshot.quick.brightness = brightness;
        app.controller.apply_snapshot(snapshot);
    }

    fn brightness_view_for_test(
        output: &str,
        value: u8,
        write: BrightnessWrite,
        read_authorized: bool,
        offline: bool,
        revision: u64,
        terminal_revision: Option<u64>,
    ) -> BrightnessView {
        let write_reason = match write {
            BrightnessWrite::ReadOnly => Some("当前登录仅有亮度读取权限".into()),
            BrightnessWrite::Unavailable => Some("此输出不支持亮度调整".into()),
            BrightnessWrite::Writable { .. } => None,
        };
        BrightnessView {
            output_id: OutputId::from(output),
            output_name: "内置屏".into(),
            value_percent: value,
            shared_effect: false,
            scope_label: "本登录".into(),
            read_authorized,
            write,
            write_reason,
            offline,
            revision,
            terminal_revision,
        }
    }

    fn writable_brightness_view(output: &str, value: u8, revision: u64) -> BrightnessView {
        brightness_view_for_test(
            output,
            value,
            BrightnessWrite::Writable {
                min: 10,
                max: 100,
                step: 5,
            },
            true,
            false,
            revision,
            None,
        )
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

    fn surface_page(state: &Rc<RefCell<AppState>>, output_id: &str) -> Widget {
        state
            .borrow()
            .surfaces
            .get(&HostKey::desktop(output_id))
            .expect("mounted presentation surface")
            .page
            .clone()
            .upcast()
    }

    fn member_page(state: &Rc<RefCell<AppState>>, output_id: &str, window: &str) -> Widget {
        let app = state.borrow();
        app.surfaces
            .values()
            .find(|surface| {
                surface.surface_output == output_id
                    && surface
                        .member
                        .as_ref()
                        .is_some_and(|member| member.window.as_str() == window)
            })
            .expect("mounted member surface")
            .page
            .clone()
            .upcast()
    }

    fn surface_for_output_member<'a>(
        app: &'a AppState,
        output_id: &str,
        window: &str,
    ) -> Option<&'a SurfaceInstance> {
        app.surfaces.values().find(|surface| {
            surface.surface_output == output_id
                && surface
                    .member
                    .as_ref()
                    .is_some_and(|member| member.window.as_str() == window)
        })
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
            Scenario::Shell2Editor => "桌面布局编辑器",
            Scenario::Shell2Playground => "Playground",
            Scenario::Shell2QuickMissing => "快捷设置暂不可用",
            Scenario::Shell2OutputRecovery => "多输出断屏与重接",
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
                // The 2.0 surfaces own their own first focus target.
                Scenario::Shell2Editor | Scenario::Shell2Playground => {
                    assert!(
                        focused.is_some(),
                        "{}: an informative 2.0 surface must offer a focus target",
                        scenario.name()
                    );
                }
                Scenario::Shell2QuickMissing | Scenario::Shell2OutputRecovery => {
                    assert!(
                        !focusables.is_empty(),
                        "{}: an informative 2.0 surface must render a focusable control",
                        scenario.name()
                    );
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
        formal_assembly_ui_checks(&application);
        formal_login_input_checks(&application);
        formal_login_resync_and_other_login_checks(&application);
        formal_login_split_taskbar_checks(&application);
        formal_login_two_output_checks(&application);
        formal_panel_gate_and_attach_checks(&application);
        formal_panel_endpoint_lifecycle_checks(&application);
        profile_startup_and_recovery_checks(&application);
        quick_root_geometry_checks(&application);
        quick_actions_and_projection_checks(&application);
        playground_round_trip_checks(&application);
        editor_playground_breakpoint_checks(&application);
        formal_capture_boundary_checks(&application);
        formal_login_capture_registration_checks(&application);
        brightness_control_checks(&application);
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

    fn arrow_focus_to(
        state: &Rc<RefCell<AppState>>,
        xid: &str,
        target: &str,
        context: &str,
    ) -> usize {
        let root = state.borrow().root.clone();
        if focused_key(root.upcast_ref()).as_deref() == Some(target) {
            return 0;
        }
        let mut focusables = Vec::new();
        collect_focusables(root.upcast_ref(), &mut focusables);
        let limit = focusables.len() + 2;
        for steps in 1..=limit {
            send_real_key(xid, "Right", context);
            pump_events(3);
            if focused_key(root.upcast_ref()).as_deref() == Some(target) {
                pump_events(3);
                return steps;
            }
        }
        panic!(
            "{context}: real Right did not reach {target} after {limit} presses (focused {:?})",
            focused_key(root.upcast_ref())
        );
    }

    fn tab_focus_to(
        state: &Rc<RefCell<AppState>>,
        xid: &str,
        target: &str,
        context: &str,
    ) -> usize {
        let root = state.borrow().root.clone();
        if focused_key(root.upcast_ref()).as_deref() == Some(target) {
            return 0;
        }
        let mut focusables = Vec::new();
        collect_focusables(root.upcast_ref(), &mut focusables);
        let limit = focusables.len() + 2;
        for tabs in 1..=limit {
            send_real_key(xid, "Tab", context);
            pump_events(3);
            if focused_key(root.upcast_ref()).as_deref() == Some(target) {
                pump_events(3);
                return tabs;
            }
        }
        panic!(
            "{context}: real Tab did not reach {target} after {limit} presses (focused {:?})",
            focused_key(root.upcast_ref())
        );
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

    #[test]
    fn quick_volume_accessibility_label_names_value_and_read_only() {
        assert_eq!(shell2::volume_accessible_label(60), "会话音量 60%（只读）");
    }

    fn open_quick_for_test(state: &Rc<RefCell<AppState>>) {
        {
            let mut app = state.borrow_mut();
            assert!(app
                .controller
                .open_quick_settings(FocusSource::PanelQuickSettings));
        }
        refresh_and_allocate(state);
    }

    fn open_quick_from_output_entry_for_test(state: &Rc<RefCell<AppState>>, output_id: &str) {
        let entry = panel_quick_entry_for_output(state, output_id);
        entry
            .downcast::<gtk4::Button>()
            .expect("panel quick entry button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                let app = state.borrow();
                app.controller.overlay() == Some(&ShellOverlay::QuickSettings)
                    && app.active_quick_output.as_deref() == Some(output_id)
            },
            &format!("output {output_id} quick entry opens its own quick settings"),
        );
    }

    fn panel_quick_entry_for_output(state: &Rc<RefCell<AppState>>, output_id: &str) -> Widget {
        let app = state.borrow();
        app.surfaces
            .values()
            .filter(|surface| surface.surface_output == output_id)
            .find_map(|surface| find_focusable(surface.page.upcast_ref(), "focus:panel-quick"))
            .unwrap_or_else(|| panic!("output {output_id} exposes focus:panel-quick"))
    }

    fn panel_quick_entry(state: &Rc<RefCell<AppState>>) -> Widget {
        panel_focusable(state, "focus:panel-quick")
    }

    fn panel_focusable(state: &Rc<RefCell<AppState>>, key: &str) -> Widget {
        let app = state.borrow();
        app.surfaces
            .values()
            .filter(|surface| surface.member.is_some())
            .find_map(|surface| find_focusable(surface.page.upcast_ref(), key))
            .or_else(|| {
                app.surfaces
                    .values()
                    .find_map(|surface| find_focusable(surface.page.upcast_ref(), key))
            })
            .or_else(|| find_focusable(app.root.upcast_ref(), key))
            .unwrap_or_else(|| panic!("mounted panel focus target {key}"))
    }

    fn temporary_profile_path(tag: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "luwe-shell-ui-{tag}-{}-{stamp}.toml",
            std::process::id()
        ))
    }

    fn config_for_profile(path: PathBuf) -> UiConfig {
        UiConfig {
            scenario: Scenario::Ready,
            width: 1280,
            height: 800,
            theme_override: None,
            reduced_motion: false,
            language: None,
            screenshot_dir: None,
            profile_path: Some(path),
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        }
    }

    fn replace_trigger_references(assembly: &mut DefaultAssembly, triggers: &[&str]) {
        use luwe_shell_core::architecture::config::LayoutPatch;
        let list = triggers
            .iter()
            .map(|id| format!("\"{id}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let patch = LayoutPatch::from_toml_str(&format!(
            r#"
[[objects]]
id = "widget.quick-settings-trigger"
kind = "widget"
parent = "container.tray-root"
config = {{ provider = "org.luwe.quick-settings", role = "trigger-container", popup = "popup.quick-settings", triggers = [{list}] }}
"#
        ))
        .expect("trigger reference patch parses");
        assembly
            .commit_patch(&patch, 2)
            .expect("trigger reference patch commits");
    }

    fn formal_assembly_ui_checks(application: &Application) {
        use luwe_shell_core::architecture::config::{
            WINDOWS_COMPAT_LAYOUT_ID, WINDOWS_DEFAULT_LAYOUT_ID,
        };

        // Default preset: the formal panel thickness and identity come from
        // the assembled taskbar reserve (64 thickness, 80 total reserve).
        let state = build_state_for_test(application, Scenario::Ready);
        let root = state.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("formal panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "default assembly panel",
            (0.0, 800.0 - 64.0, 1280.0, 64.0),
        );
        let desktop = widget_named(root.upcast_ref(), "window.desktop").expect("desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "default desktop reserve",
            (0.0, 0.0, 1280.0, 800.0 - 80.0),
        );
        let label = panel.tooltip_text().unwrap_or_default();
        assert!(label.contains(WINDOWS_DEFAULT_LAYOUT_ID), "{label}");
        assert!(
            label.contains("厚度 64") && label.contains("预留 80"),
            "{label}"
        );
        assert!(label.contains("成员 window.tasks"), "{label}");
        assert_eq!(
            state
                .borrow()
                .controller
                .active_panel_preferences()
                .thickness,
            PanelThickness::Wide
        );
        state.borrow().window.destroy();
        pump_events(1);

        // Compat preset on the same production path: 48/48 instead of 64/80.
        let compat = build_state_with_profile(
            application,
            Scenario::Ready,
            1280,
            800,
            false,
            &UserProfile {
                selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
                ..UserProfile::default()
            },
        );
        let root = compat.borrow().root.clone();
        let panel = widget_named(root.upcast_ref(), "panel").expect("compat panel");
        assert_bounds(
            &panel,
            root.upcast_ref(),
            "compat assembly panel",
            (0.0, 800.0 - 48.0, 1280.0, 48.0),
        );
        let label = panel.tooltip_text().unwrap_or_default();
        assert!(label.contains(WINDOWS_COMPAT_LAYOUT_ID), "{label}");
        assert!(
            label.contains("厚度 48") && label.contains("预留 48"),
            "{label}"
        );
        assert_eq!(
            compat
                .borrow()
                .controller
                .active_panel_preferences()
                .thickness,
            PanelThickness::Standard
        );
        let compat_root = compat.borrow().root.clone();
        let compat_desktop =
            widget_named(compat_root.upcast_ref(), "window.desktop").expect("compat desktop");
        assert_bounds(
            &compat_desktop,
            compat_root.upcast_ref(),
            "compat desktop reserve",
            (0.0, 0.0, 1280.0, 800.0 - 48.0),
        );
        compat.borrow().window.destroy();
        pump_events(1);

        // Split taskbar replacement through the formal editor transaction:
        // the verified startup seam supplies a 1920 logical output while the
        // CLI initial frame stays 1280, and the Core layout derives member
        // rectangles and the single 80 px group reserve from validated members.
        let mut split_outputs = demo::fixture_login_outputs(&demo::formal_read_model(1));
        split_outputs
            .iter_mut()
            .find(|output| output.output_id == "a1")
            .expect("fixture a1 output")
            .logical_size = luwe_shell_core::model::Size::new(1920.0, 1080.0);
        let split = build_state_with_startup_outputs(
            application,
            Scenario::Ready,
            1280,
            1080,
            false,
            &split_outputs,
        );
        {
            let app = split.borrow();
            assert_eq!(app.config.width, 1280, "CLI initial width stays 1280");
            let a1 = app
                .controller
                .outputs()
                .iter()
                .find(|output| output.id.as_str() == "a1")
                .expect("a1 output");
            assert_eq!(
                a1.logical_size,
                luwe_shell_core::model::Size::new(1920.0, 1080.0),
                "verified startup output logical width 1920 must not be overwritten by CLI width 1280"
            );
        }
        {
            let window = split.borrow().window.clone();
            window.set_size_request(1920, 1080);
            window.set_default_size(1920, 1080);
        }
        pump_events(15);
        refresh_and_allocate(&split);
        open_editor_for_test(&split);
        let editor_root = split.borrow().root.clone();
        find_focusable(editor_root.upcast_ref(), "focus:editor-split-taskbar")
            .expect("formal split replace entry")
            .downcast::<gtk4::Button>()
            .expect("split replace button")
            .emit_clicked();
        refresh_and_allocate(&split);
        {
            let app = split.borrow();
            let shell2 = app.shell2.as_ref().expect("shell2");
            assert!(
                shell2
                    .status
                    .as_deref()
                    .is_some_and(|status| status.contains("已应用布局替换")),
                "formal split replace must commit through the editor transaction: {:?}",
                shell2.status
            );
        }
        let editor_root = split.borrow().root.clone();
        find_focusable(editor_root.upcast_ref(), "focus:editor-close")
            .expect("close editor")
            .downcast::<gtk4::Button>()
            .expect("close editor button")
            .emit_clicked();
        refresh_and_allocate(&split);
        let root = split.borrow().root.clone();
        assert!(
            widget_named(root.upcast_ref(), "panel").is_none(),
            "split taskbar must not keep a single full-width panel"
        );
        let left = widget_named(root.upcast_ref(), "window.tasks-left").expect("split tasks");
        let right = widget_named(root.upcast_ref(), "window.tray-right").expect("split tray");
        let left_bounds = bounds_in(&left, root.upcast_ref());
        let right_bounds = bounds_in(&right, root.upcast_ref());
        assert_bounds(
            &left,
            root.upcast_ref(),
            "split tasks member",
            (654.0, 1080.0 - 64.0, 400.0, 64.0),
        );
        assert_bounds(
            &right,
            root.upcast_ref(),
            "split tray member",
            (1066.0, 1080.0 - 64.0, 200.0, 64.0),
        );
        assert!(
            (left_bounds.0 + left_bounds.2 + 12.0 - right_bounds.0).abs() < 0.05,
            "split members keep the 12 px group gap: {left_bounds:?} {right_bounds:?}"
        );
        let group =
            widget_named(root.upcast_ref(), "group.bottom-taskbar").expect("split taskbar group");
        assert_bounds(
            &group,
            root.upcast_ref(),
            "split group keeps one centered taskbar band",
            (654.0, 1080.0 - 64.0, 612.0, 64.0),
        );
        let group_bounds = bounds_in(&group, root.upcast_ref());
        assert!(
            (group_bounds.0 + group_bounds.2 / 2.0 - 960.0).abs() < 0.05,
            "split group stays centered on the 1920 output: {group_bounds:?}"
        );
        let split_desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("split desktop");
        assert_bounds(
            &split_desktop,
            root.upcast_ref(),
            "split desktop reserve counted once",
            (0.0, 0.0, 1920.0, 1080.0 - 80.0),
        );
        let label = group.tooltip_text().unwrap_or_default();
        assert!(
            label.contains("成员 window.tasks-left, window.tray-right"),
            "{label}"
        );
        assert!(
            label.contains("厚度 64") && label.contains("预留 80"),
            "{label}"
        );
        {
            let app = split.borrow();
            let assembly = app.assembly.as_ref().expect("split assembly");
            assert!(assembly.component("window.tasks-left").is_some());
            assert!(assembly.component("window.tray-right").is_some());
            assert!(assembly.component("window.tasks").is_none());
            assert_eq!(assembly.taskbar().reserve_total, 80.0);
            assert_eq!(
                assembly
                    .quick_settings_host_window()
                    .map(|window| window.as_str()),
                Some("window.tray-right"),
                "quick settings popup follows the right taskbar member"
            );
        }

        // The 80 px reserve is requested once per authorized output, and the
        // workspace boundary is adopted only after this output's placeholder
        // receipt is confirmed.
        {
            let mut app = split.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            let placement = snapshot
                .panel_placements
                .iter_mut()
                .find(|placement| placement.output_id.as_str() == "a1")
                .expect("a1 panel placement");
            placement.placeholder_confirmed = false;
            placement.placeholder_reason = Some("占位未获确认".into());
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&split);
        let root = split.borrow().root.clone();
        let unconfirmed_desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("unconfirmed desktop");
        assert_bounds(
            &unconfirmed_desktop,
            root.upcast_ref(),
            "unconfirmed placeholder receipt must not adopt the workspace boundary",
            (0.0, 0.0, 1920.0, 1080.0),
        );
        {
            let mut app = split.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            let placement = snapshot
                .panel_placements
                .iter_mut()
                .find(|placement| placement.output_id.as_str() == "a1")
                .expect("a1 panel placement");
            placement.placeholder_confirmed = true;
            placement.placeholder_reason = None;
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&split);
        let root = split.borrow().root.clone();
        let confirmed_desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("confirmed desktop");
        assert_bounds(
            &confirmed_desktop,
            root.upcast_ref(),
            "confirmed placeholder receipt adopts the 80 px workspace boundary",
            (0.0, 0.0, 1920.0, 1080.0 - 80.0),
        );

        // Effective task width 400 → 452 on the same 1920 logical output.
        let width_patch = luwe_shell_core::architecture::config::LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "window.tasks-left"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tasks-root", anchor = "bottom-start", reserve = "group-managed", width = 452 }
"#,
        )
        .expect("width replacement parses");
        {
            let mut app = split.borrow_mut();
            shell2::apply_layout_patch(&mut app, &width_patch)
                .expect("width input commits through the formal transaction");
        }
        refresh_and_allocate(&split);
        let root = split.borrow().root.clone();
        let left = widget_named(root.upcast_ref(), "window.tasks-left").expect("wide split tasks");
        let right = widget_named(root.upcast_ref(), "window.tray-right").expect("wide split tray");
        let left_bounds = bounds_in(&left, root.upcast_ref());
        let right_bounds = bounds_in(&right, root.upcast_ref());
        assert_bounds(
            &left,
            root.upcast_ref(),
            "452 tasks member",
            (628.0, 1080.0 - 64.0, 452.0, 64.0),
        );
        assert_bounds(
            &right,
            root.upcast_ref(),
            "tray member stays 200 wide",
            (1092.0, 1080.0 - 64.0, 200.0, 64.0),
        );
        assert!(
            (left_bounds.0 + left_bounds.2 + 12.0 - right_bounds.0).abs() < 0.05,
            "reflowed members keep the 12 px group gap: {left_bounds:?} {right_bounds:?}"
        );
        let group =
            widget_named(root.upcast_ref(), "group.bottom-taskbar").expect("wide split group");
        let group_bounds = bounds_in(&group, root.upcast_ref());
        assert_bounds(
            &group,
            root.upcast_ref(),
            "reflowed split group",
            (628.0, 1080.0 - 64.0, 664.0, 64.0),
        );
        assert!(
            (group_bounds.0 + group_bounds.2 / 2.0 - 960.0).abs() < 0.05,
            "reflowed group stays centered on the 1920 output: {group_bounds:?}"
        );
        let split_desktop =
            widget_named(root.upcast_ref(), "window.desktop").expect("wide split desktop");
        assert_bounds(
            &split_desktop,
            root.upcast_ref(),
            "reflowed desktop reserve still counted once",
            (0.0, 0.0, 1920.0, 1080.0 - 80.0),
        );
        let desktop_bounds = bounds_in(&split_desktop, root.upcast_ref());
        {
            let app = split.borrow();
            let assembly = app.assembly.as_ref().expect("split assembly");
            let taskbar = assembly.taskbar();
            assert_eq!(taskbar.member_specs[0].window.preferred_width, 452.0);
            assert_eq!(taskbar.member_specs[1].window.preferred_width, 200.0);
            assert_eq!(
                taskbar
                    .layout_for_output(luwe_shell_core::model::Size::new(1920.0, 1080.0))
                    .expect("core layout")
                    .center_x(),
                960.0
            );
            let outputs = [
                (luwe_shell_core::model::Size::new(1920.0, 1080.0), true),
                (luwe_shell_core::model::Size::new(1280.0, 720.0), true),
                (luwe_shell_core::model::Size::new(800.0, 600.0), false),
            ];
            let layouts = taskbar.layouts_for_authorized_outputs(&outputs);
            assert_eq!(
                layouts.len(),
                2,
                "each authorized output gets its own member layout"
            );
            assert!(
                layouts.iter().all(|layout| layout.reserve.total() == 80.0),
                "each authorized output reserves the group once: {layouts:?}"
            );
            assert_eq!(taskbar.reserve_for_authorized_output(true), Some(80.0));
            assert_eq!(taskbar.reserve_for_authorized_output(false), None);

            // Isolated counterexample: keeping the old fixed 400 width would
            // make the second geometry assertion (628/1092) fail.
            let fixed_400 = luwe_shell_core::architecture::geometry::layout_horizontal_group(
                luwe_shell_core::model::Size::new(1920.0, 1080.0),
                &[
                    luwe_shell_core::architecture::geometry::TaskbarWindowSpec::flexible(
                        "window.tasks-left",
                        400.0,
                        128.0,
                        1.0,
                        64.0,
                    ),
                    luwe_shell_core::architecture::geometry::TaskbarWindowSpec::fixed(
                        "window.tray-right",
                        200.0,
                        64.0,
                    ),
                ],
                luwe_shell_core::architecture::geometry::TASKBAR_HORIZONTAL_GAP,
                16.0,
            );
            assert_eq!(fixed_400.windows[0].rect.x, 654.0);
            assert_ne!(
                fixed_400.windows[0].rect.x, left_bounds.0,
                "fixed-400 counterexample must fail the 452 geometry assertion"
            );
        }

        // From the current validated split layout, submit an illegal
        // replacement that still parents the popup on the old task window.
        let illegal = luwe_shell_core::architecture::config::LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "popup.quick-settings"
kind = "popup"
parent = "window.tasks-left"
config = { layout = "layout.quick-settings-grid", local_state = "state.quick-settings" }
"#,
        )
        .expect("illegal replacement parses");
        {
            let mut app = split.borrow_mut();
            let errors = shell2::apply_layout_patch(&mut app, &illegal)
                .expect_err("popup must stay on the right taskbar member");
            assert!(
                errors.iter().any(|line| line.contains("window.tray-right")),
                "diagnostic must name the required popup host: {errors:?}"
            );
            if let Some(shell2) = &mut app.shell2 {
                shell2.status = Some(errors.join("；"));
            }
        }
        refresh_and_allocate(&split);
        let root_after = split.borrow().root.clone();
        assert_eq!(
            bounds_in(
                &widget_named(root_after.upcast_ref(), "window.tasks-left")
                    .expect("left after reject"),
                root_after.upcast_ref(),
            ),
            left_bounds,
            "rejected replacement keeps the 452 tasks member"
        );
        assert_eq!(
            bounds_in(
                &widget_named(root_after.upcast_ref(), "window.tray-right")
                    .expect("right after reject"),
                root_after.upcast_ref(),
            ),
            right_bounds,
            "rejected replacement keeps the tray member"
        );
        assert_eq!(
            bounds_in(
                &widget_named(root_after.upcast_ref(), "group.bottom-taskbar")
                    .expect("group after reject"),
                root_after.upcast_ref(),
            ),
            group_bounds,
            "rejected replacement keeps the centered group"
        );
        assert_eq!(
            bounds_in(
                &widget_named(root_after.upcast_ref(), "window.desktop")
                    .expect("desktop after reject"),
                root_after.upcast_ref(),
            ),
            desktop_bounds,
            "rejected replacement keeps every rendered split member and reserve"
        );
        {
            let app = split.borrow();
            let assembly = app.assembly.as_ref().expect("split assembly");
            assert_eq!(
                assembly
                    .quick_settings_host_window()
                    .map(|window| window.as_str()),
                Some("window.tray-right")
            );
            assert_eq!(assembly.taskbar().reserve_total, 80.0);
            assert_eq!(
                app.shell2
                    .as_ref()
                    .expect("shell2")
                    .editor
                    .working()
                    .object("window.tasks-left")
                    .and_then(|window| window.config_f64("width")),
                Some(452.0),
                "rejected replacement leaves the editor draft on the accepted layout"
            );
        }
        open_editor_for_test(&split);
        let editor_root = split.borrow().root.clone();
        let diagnostics = widget_named(editor_root.upcast_ref(), "editor-diagnostics")
            .expect("editor diagnostics after rejection");
        assert!(
            label_texts(&diagnostics)
                .iter()
                .any(|line| line.contains("window.tray-right")),
            "editor renders the rejection diagnostic: {:?}",
            label_texts(&diagnostics)
        );
        split.borrow().window.destroy();
        pump_events(1);

        // Unknown provider: the assembled placeholder state reaches the
        // rendered quick-settings card while the other cards stay live.
        let profile = UserProfile::from_toml_str(
            r#"
selected_layout = "layout.windows-default"

[[overrides]]
layout_id = "layout.windows-default"
object_id = "widget.network"
path = ["config", "provider"]
value = "org.example.missing-network"
"#,
        )
        .expect("profile with unknown provider");
        let degraded =
            build_state_with_profile(application, Scenario::Ready, 1280, 800, false, &profile);
        open_quick_for_test(&degraded);
        let root = degraded.borrow().root.clone();
        let reason = degraded
            .borrow()
            .assembly
            .as_ref()
            .and_then(|assembly| assembly.component("widget.network"))
            .and_then(|component| component.state.reason())
            .expect("network placeholder reason")
            .to_string();
        let network =
            widget_named(root.upcast_ref(), "quick-card:widget.network").expect("network card");
        assert!(
            network.has_css_class("quick-card-placeholder"),
            "network card must be a placeholder"
        );
        let texts = label_texts(&network);
        assert!(
            texts.iter().any(|text| text.contains(&reason)),
            "placeholder reason must render: {texts:?}"
        );
        let audio = widget_named(root.upcast_ref(), "quick-card:widget.audio").expect("audio card");
        assert!(
            !audio.has_css_class("quick-card-placeholder"),
            "audio card stays live next to the placeholder"
        );
        let panel = widget_named(root.upcast_ref(), "panel").expect("degraded panel");
        assert!(
            panel.tooltip_text().unwrap_or_default().contains("占位 1"),
            "{:?}",
            panel.tooltip_text()
        );
        degraded.borrow().window.destroy();
        pump_events(1);

        // A saved profile round-trips through disk: the editor writes the
        // selected preset and a real user difference, then the production
        // profile loader and a fresh launch read both back.
        let path = temporary_profile_path("profile-round-trip");
        let _ = std::fs::remove_file(&path);
        let saved = build_state_from_config(application, &config_for_profile(path.clone()));
        assert_eq!(
            saved.borrow().profile_file.status,
            formal::ProfileStatus::Missing
        );
        open_editor_for_test(&saved);
        let saved_root = saved.borrow().root.clone();
        find_focusable(saved_root.upcast_ref(), "focus:editor-preset-compat")
            .expect("compat preset button")
            .downcast::<gtk4::Button>()
            .expect("compat preset button")
            .emit_clicked();
        refresh_and_allocate(&saved);
        let saved_root = saved.borrow().root.clone();
        find_focusable(saved_root.upcast_ref(), "focus:editor-copy")
            .expect("copy object button")
            .downcast::<gtk4::Button>()
            .expect("copy object button")
            .emit_clicked();
        refresh_and_allocate(&saved);
        let saved_root = saved.borrow().root.clone();
        find_focusable(saved_root.upcast_ref(), "focus:editor-save")
            .expect("save differences button")
            .downcast::<gtk4::Button>()
            .expect("save differences button")
            .emit_clicked();
        refresh_and_allocate(&saved);
        assert_eq!(
            saved.borrow().profile_file.status,
            formal::ProfileStatus::Loaded
        );
        let stored = std::fs::read_to_string(&path).expect("saved profile file");
        assert!(
            stored.contains(WINDOWS_COMPAT_LAYOUT_ID),
            "saved profile keeps the selected preset: {stored}"
        );
        let reloaded = formal::read_profile_file(&path).expect("saved profile parses");
        assert_eq!(
            reloaded.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
        assert!(
            !reloaded.objects.is_empty(),
            "the copied editor object must persist as a user difference"
        );
        let loaded = formal::load_profile_for_config(&config_for_profile(path.clone())).profile;
        assert_eq!(loaded, reloaded);
        let reloaded_state =
            build_state_from_config(application, &config_for_profile(path.clone()));
        let reloaded_root = reloaded_state.borrow().root.clone();
        let reloaded_desktop =
            widget_named(reloaded_root.upcast_ref(), "window.desktop").expect("reloaded desktop");
        assert_bounds(
            &reloaded_desktop,
            reloaded_root.upcast_ref(),
            "reloaded compat desktop reserve",
            (0.0, 0.0, 1280.0, 800.0 - 48.0),
        );
        let copied_id = reloaded.objects[0].id.clone();
        assert!(
            reloaded_state
                .borrow()
                .assembly
                .as_ref()
                .expect("reloaded assembly")
                .component(copied_id.as_str())
                .is_some(),
            "the reopened assembly must instantiate the saved user difference {copied_id}"
        );
        saved.borrow().window.destroy();
        reloaded_state.borrow().window.destroy();
        pump_events(1);
        let _ = std::fs::remove_file(&path);

        // Formal startup reads preset and user differences from the resolved
        // profile path before assembling the desktop.
        let startup_path = temporary_profile_path("profile-startup");
        let _ = std::fs::remove_file(&startup_path);
        let startup_profile = UserProfile::from_toml_str(
            r#"
selected_layout = "layout.windows-compat"

[[overrides]]
layout_id = "layout.windows-compat"
object_id = "widget.network"
path = ["config", "provider"]
value = "org.example.missing-network"
"#,
        )
        .expect("parse startup profile");
        formal::write_profile(&startup_path, &startup_profile).expect("write startup profile");
        let startup_config = config_for_profile(startup_path.clone());
        let loaded_startup = formal::load_profile_for_config(&startup_config).profile;
        assert_eq!(loaded_startup, startup_profile);
        let startup = build_state_from_config(application, &startup_config);
        let startup_root = startup.borrow().root.clone();
        let startup_desktop =
            widget_named(startup_root.upcast_ref(), "window.desktop").expect("startup desktop");
        assert_bounds(
            &startup_desktop,
            startup_root.upcast_ref(),
            "startup compat desktop reserve",
            (0.0, 0.0, 1280.0, 800.0 - 48.0),
        );
        open_quick_for_test(&startup);
        let startup_root = startup.borrow().root.clone();
        let network = widget_named(startup_root.upcast_ref(), "quick-card:widget.network")
            .expect("startup network card");
        assert!(
            network.has_css_class("quick-card-placeholder"),
            "startup user override must reach the assembled quick card"
        );
        let audio = widget_named(startup_root.upcast_ref(), "quick-card:widget.audio")
            .expect("startup audio card");
        assert!(
            !audio.has_css_class("quick-card-placeholder"),
            "the other cards stay live for an unknown provider override"
        );
        startup.borrow().window.destroy();
        pump_events(1);
        let _ = std::fs::remove_file(&startup_path);
    }

    fn profile_startup_and_recovery_checks(application: &Application) {
        use luwe_shell_core::architecture::config::WINDOWS_COMPAT_LAYOUT_ID;

        // Startup with no profile: new account gets the 64/80 default and the
        // first ordinary save may create the resolved path.
        let missing_path = temporary_profile_path("startup-missing");
        let _ = std::fs::remove_file(&missing_path);
        let missing =
            build_state_from_config(application, &config_for_profile(missing_path.clone()));
        {
            let app = missing.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Missing);
            assert!(app.profile_file.ordinary_save_allowed());
            let assembly = app.assembly.as_ref().expect("default assembly");
            assert_eq!(assembly.taskbar().reserve.thickness, 64.0);
            assert_eq!(assembly.taskbar().reserve_total, 80.0);
        }
        let root = missing.borrow().root.clone();
        let desktop = widget_named(root.upcast_ref(), "window.desktop").expect("missing desktop");
        assert_bounds(
            &desktop,
            root.upcast_ref(),
            "new-account default reserve",
            (0.0, 0.0, 1280.0, 800.0 - 80.0),
        );
        missing.borrow().window.destroy();
        pump_events(1);

        // Startup with a healthy compat profile containing an override:
        // both the 48/48 reserve and the override survive new and reopened
        // launches through the production config loader.
        let healthy_path = temporary_profile_path("startup-compat");
        let _ = std::fs::remove_file(&healthy_path);
        let healthy_source = r#"
selected_layout = "layout.windows-compat"

[[overrides]]
layout_id = "layout.windows-compat"
object_id = "widget.network"
path = ["config", "provider"]
value = "org.example.missing-network"
"#;
        std::fs::write(&healthy_path, healthy_source).expect("write healthy profile");
        for launch in ["new", "reopen"] {
            let healthy =
                build_state_from_config(application, &config_for_profile(healthy_path.clone()));
            {
                let app = healthy.borrow();
                assert_eq!(
                    app.profile_file.status,
                    formal::ProfileStatus::Loaded,
                    "{launch}: healthy profile loads"
                );
                assert_eq!(
                    app.profile_file.profile.overrides.len(),
                    1,
                    "{launch}: original override persists"
                );
                let assembly = app.assembly.as_ref().expect("compat assembly");
                assert_eq!(
                    assembly.taskbar().reserve.thickness,
                    48.0,
                    "{launch}: compat thickness"
                );
                assert_eq!(
                    assembly.taskbar().reserve_total,
                    48.0,
                    "{launch}: compat reserve"
                );
                assert_eq!(assembly.document().layout_id, WINDOWS_COMPAT_LAYOUT_ID);
            }
            let root = healthy.borrow().root.clone();
            let desktop =
                widget_named(root.upcast_ref(), "window.desktop").expect("compat desktop");
            assert_bounds(
                &desktop,
                root.upcast_ref(),
                "compat startup desktop",
                (0.0, 0.0, 1280.0, 800.0 - 48.0),
            );
            open_quick_for_test(&healthy);
            let root = healthy.borrow().root.clone();
            let network =
                widget_named(root.upcast_ref(), "quick-card:widget.network").expect("network card");
            assert!(
                network.has_css_class("quick-card-placeholder"),
                "{launch}: saved override still reaches the assembled card"
            );
            healthy.borrow().window.destroy();
            pump_events(1);
        }

        // Writable but corrupt TOML: startup falls back to the default view,
        // marks the profile unloaded and blocks ordinary saves to that path.
        let corrupt_path = temporary_profile_path("startup-corrupt");
        let corrupt_bytes = "selected_layout = \"layout.windows-compat\"\nbroken = [";
        std::fs::write(&corrupt_path, corrupt_bytes).expect("write corrupt profile");
        let corrupt =
            build_state_from_config(application, &config_for_profile(corrupt_path.clone()));
        // Isolated counterexample: mapping a read/parse error to a writable
        // default would make the same corrupt file allow ordinary saves.
        let legacy_writable_default = formal::ProfileLoad {
            path: Some(corrupt_path.clone()),
            status: formal::ProfileStatus::Missing,
            profile: UserProfile::default(),
            error: None,
        };
        assert!(
            legacy_writable_default.ordinary_save_allowed(),
            "counterexample: error → writable default permits saving"
        );
        {
            let app = corrupt.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Unreadable);
            assert!(
                app.profile_file
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("无法解析")),
                "corrupt profile records the parse failure: {:?}",
                app.profile_file.error
            );
            assert!(!app.profile_file.ordinary_save_allowed());
            let assembly = app.assembly.as_ref().expect("default fallback assembly");
            assert_eq!(assembly.taskbar().reserve.thickness, 64.0);
            assert_eq!(assembly.taskbar().reserve_total, 80.0);
        }
        open_editor_for_test(&corrupt);
        let root = corrupt.borrow().root.clone();
        let save = widget_named(root.upcast_ref(), "focus:editor-save").expect("save button");
        assert!(
            !save.is_sensitive(),
            "ordinary save stays disabled while the profile is unloaded"
        );
        assert!(
            save.tooltip_text()
                .unwrap_or_default()
                .contains("配置未加载"),
            "disabled save states the reason: {:?}",
            save.tooltip_text()
        );
        let diagnostics =
            widget_named(root.upcast_ref(), "editor-diagnostics").expect("editor diagnostics");
        assert!(
            label_texts(&diagnostics)
                .iter()
                .any(|text| text.contains("配置未加载")),
            "editor surfaces the profile load failure: {:?}",
            label_texts(&diagnostics)
        );
        save.downcast::<gtk4::Button>()
            .expect("save button")
            .emit_clicked();
        refresh_and_allocate(&corrupt);
        assert_eq!(
            std::fs::read_to_string(&corrupt_path).expect("corrupt bytes"),
            corrupt_bytes,
            "saving a corrupt profile must leave its bytes untouched"
        );
        {
            let app = corrupt.borrow();
            let status = app
                .shell2
                .as_ref()
                .and_then(|shell2| shell2.status.as_deref())
                .unwrap_or_default();
            assert!(
                !status.contains("已保存"),
                "corrupt save must not report success: {status}"
            );
        }

        // Save-as refuses an existing file (including the corrupt original)
        // and creates only a brand new path.
        let root = corrupt.borrow().root.clone();
        widget_named(root.upcast_ref(), "focus:editor-save-as-path")
            .expect("save-as path entry")
            .downcast::<gtk4::Entry>()
            .expect("save-as entry")
            .set_text(corrupt_path.to_str().expect("utf-8 path"));
        pump_events(1);
        let root = corrupt.borrow().root.clone();
        widget_named(root.upcast_ref(), "focus:editor-save-as")
            .expect("save-as button")
            .downcast::<gtk4::Button>()
            .expect("save-as button")
            .emit_clicked();
        refresh_and_allocate(&corrupt);
        assert_eq!(
            std::fs::read_to_string(&corrupt_path).expect("corrupt bytes"),
            corrupt_bytes,
            "save-as must never overwrite an existing file"
        );
        {
            let app = corrupt.borrow();
            assert_eq!(
                app.profile_file.path.as_deref(),
                Some(corrupt_path.as_path())
            );
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Unreadable);
            let status = app
                .shell2
                .as_ref()
                .and_then(|shell2| shell2.status.as_deref())
                .unwrap_or_default();
            assert!(
                status.contains("不能覆盖") || status.contains("已存在"),
                "save-as states why the existing path was refused: {status}"
            );
        }

        let new_path = temporary_profile_path("startup-save-as");
        let _ = std::fs::remove_file(&new_path);
        let root = corrupt.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:editor-preset-compat")
            .expect("compat preset button")
            .downcast::<gtk4::Button>()
            .expect("compat preset button")
            .emit_clicked();
        refresh_and_allocate(&corrupt);
        let root = corrupt.borrow().root.clone();
        widget_named(root.upcast_ref(), "focus:editor-save-as-path")
            .expect("new save-as path entry")
            .downcast::<gtk4::Entry>()
            .expect("save-as entry")
            .set_text(new_path.to_str().expect("utf-8 path"));
        pump_events(1);
        let root = corrupt.borrow().root.clone();
        widget_named(root.upcast_ref(), "focus:editor-save-as")
            .expect("new save-as button")
            .downcast::<gtk4::Button>()
            .expect("save-as button")
            .emit_clicked();
        refresh_and_allocate(&corrupt);
        assert_eq!(
            std::fs::read_to_string(&corrupt_path).expect("corrupt bytes"),
            corrupt_bytes,
            "save-as leaves the original corrupt profile alone"
        );
        let saved_source = std::fs::read_to_string(&new_path).expect("new profile on disk");
        assert!(
            saved_source.contains(WINDOWS_COMPAT_LAYOUT_ID),
            "save-as writes the candidate profile: {saved_source}"
        );
        {
            let app = corrupt.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Loaded);
            assert_eq!(app.profile_file.path.as_deref(), Some(new_path.as_path()));
            let assembly = app.assembly.as_ref().expect("saved-as assembly");
            assert_eq!(assembly.taskbar().reserve.thickness, 48.0);
            assert_eq!(assembly.taskbar().reserve_total, 48.0);
        }
        corrupt.borrow().window.destroy();
        pump_events(1);

        // Reopening the new path makes only that file effective.
        let reopened = build_state_from_config(application, &config_for_profile(new_path.clone()));
        {
            let app = reopened.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Loaded);
            assert_eq!(
                app.assembly
                    .as_ref()
                    .expect("reopened assembly")
                    .taskbar()
                    .reserve_total,
                48.0
            );
        }
        reopened.borrow().window.destroy();
        pump_events(1);

        // Explicit recovery path 1: repair the original file, then reload and
        // pass validation before ordinary save is re-enabled.
        let reload_path = temporary_profile_path("startup-reload");
        std::fs::write(&reload_path, corrupt_bytes).expect("write corrupt reload profile");
        let reloadable =
            build_state_from_config(application, &config_for_profile(reload_path.clone()));
        open_editor_for_test(&reloadable);
        {
            let app = reloadable.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Unreadable);
            let root = app.root.clone();
            let save = widget_named(root.upcast_ref(), "focus:editor-save").expect("save");
            assert!(!save.is_sensitive());
        }
        std::fs::write(&reload_path, healthy_source).expect("repair original profile");
        let root = reloadable.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:editor-reload")
            .expect("reload button")
            .downcast::<gtk4::Button>()
            .expect("reload button")
            .emit_clicked();
        refresh_and_allocate(&reloadable);
        {
            let app = reloadable.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Loaded);
            assert!(app.profile_file.error.is_none());
            let assembly = app.assembly.as_ref().expect("reloaded assembly");
            assert_eq!(assembly.taskbar().reserve.thickness, 48.0);
            assert_eq!(assembly.document().layout_id, WINDOWS_COMPAT_LAYOUT_ID);
        }
        let root = reloadable.borrow().root.clone();
        let save = find_focusable(root.upcast_ref(), "focus:editor-save").expect("save button");
        assert!(
            save.is_sensitive(),
            "validated reload re-enables ordinary save"
        );
        reloadable.borrow().window.destroy();
        pump_events(1);

        // Read failure (a directory at the resolved path) is distinct from a
        // missing file and also disables ordinary save.
        let unreadable_dir = temporary_profile_path("startup-read-failure");
        let _ = std::fs::remove_file(&unreadable_dir);
        std::fs::create_dir_all(&unreadable_dir).expect("create directory at profile path");
        let unreadable =
            build_state_from_config(application, &config_for_profile(unreadable_dir.clone()));
        open_editor_for_test(&unreadable);
        {
            let app = unreadable.borrow();
            assert_eq!(app.profile_file.status, formal::ProfileStatus::Unreadable);
            assert!(
                app.profile_file
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("无法读取")),
                "read failure is reported: {:?}",
                app.profile_file.error
            );
            assert!(!app.profile_file.ordinary_save_allowed());
            assert_eq!(
                app.assembly
                    .as_ref()
                    .expect("fallback assembly")
                    .taskbar()
                    .reserve_total,
                80.0
            );
            let root = app.root.clone();
            let save = widget_named(root.upcast_ref(), "focus:editor-save").expect("save");
            assert!(!save.is_sensitive());
        }
        unreadable.borrow().window.destroy();
        pump_events(1);
        let _ = std::fs::remove_dir(&unreadable_dir);
        let _ = std::fs::remove_file(&healthy_path);
        let _ = std::fs::remove_file(&corrupt_path);
        let _ = std::fs::remove_file(&new_path);
        let _ = std::fs::remove_file(&reload_path);
    }

    fn quick_root_geometry_checks(application: &Application) {
        // 376×512: full-frame single-column root, four full cards plus a
        // clipped fifth, with the sixth reachable by scrolling 128 px.
        let narrow = build_state_with_options(application, Scenario::Ready, 376, 512, false);
        open_quick_for_test(&narrow);
        let root = narrow.borrow().root.clone();
        let surface = widget_named(root.upcast_ref(), "quick-overlay-surface")
            .expect("376 quick overlay surface");
        assert_bounds(
            &surface,
            root.upcast_ref(),
            "376 quick surface",
            (0.0, 0.0, 376.0, 512.0),
        );
        assert!(
            widget_named(root.upcast_ref(), "focus:overlay-back").is_none(),
            "the 376×512 full-frame root has no legacy card header"
        );
        let scroller = widget_named(root.upcast_ref(), "quick-scroll").expect("quick scroll");
        assert_bounds(
            &scroller,
            root.upcast_ref(),
            "376 quick scroll",
            (12.0, 12.0, 352.0, 488.0),
        );
        let card_ids = [
            "widget.network",
            "widget.audio",
            "widget.bluetooth",
            "widget.do-not-disturb",
            "widget.brightness",
            "widget.capture",
        ];
        let cards: Vec<Widget> = card_ids
            .iter()
            .map(|id| {
                widget_named(root.upcast_ref(), &format!("quick-card:{id}"))
                    .unwrap_or_else(|| panic!("missing quick card {id}"))
            })
            .collect();
        burn_six_card_assertions(&surface, &cards);
        let scroller_widget = scroller
            .downcast::<gtk4::ScrolledWindow>()
            .expect("quick scroll window");
        let adjustment = scroller_widget.vadjustment();
        assert_eq!(
            (
                adjustment.upper().round() as i32,
                adjustment.page_size().round() as i32
            ),
            (616, 488),
            "376×512 content is 616 px tall inside the 488 px viewport"
        );
        for (index, card) in cards.iter().enumerate() {
            assert_bounds(
                card,
                root.upcast_ref(),
                &format!("376 single-column card {index}"),
                (68.0, 12.0 + index as f64 * 104.0, 240.0, 96.0),
            );
        }
        let audio = &cards[1];
        let volume = widget_named(audio, "quick-volume").expect("audio card owns the volume bar");
        assert!(
            is_descendant_of(&volume, audio),
            "volume bar lives inside the audio card"
        );
        let level = volume
            .clone()
            .downcast::<gtk4::LevelBar>()
            .expect("volume bar is a LevelBar");
        assert_eq!(level.value(), 60.0);
        assert_eq!(level.max_value(), 100.0);
        assert_eq!(level.mode(), gtk4::LevelBarMode::Continuous);
        let audio_bounds = bounds_in(audio, root.upcast_ref());
        let volume_bounds = bounds_in(&volume, root.upcast_ref());
        assert!(
            volume_bounds.0 >= audio_bounds.0
                && volume_bounds.1 >= audio_bounds.1
                && volume_bounds.0 + volume_bounds.2 <= audio_bounds.0 + audio_bounds.2 + 0.05,
            "volume bar stays within the audio card: {volume_bounds:?} in {audio_bounds:?}"
        );
        let audio_devices = find_focusable(audio, "focus:quick-audio-devices")
            .expect("narrow audio card exposes the audio-devices sublayer action");
        let audio_devices_bounds = bounds_in(&audio_devices, root.upcast_ref());
        assert!(
            audio_devices.is_sensitive()
                && audio_devices_bounds.1 >= audio_bounds.1 - 0.05
                && audio_devices_bounds.1 + audio_devices_bounds.3
                    <= audio_bounds.1 + audio_bounds.3 + 0.05,
            "audio-devices action stays reachable within the 96 px card: {audio_devices_bounds:?} in {audio_bounds:?}"
        );
        let texts = label_texts(&surface);
        for legacy in ["手动勿扰", "截图与录屏", "打开声音设置", "查看共享详情"]
        {
            assert!(
                !texts.iter().any(|text| text.contains(legacy)),
                "legacy quick-settings block {legacy} must be gone: {texts:?}"
            );
        }
        let capture_before = bounds_in(&cards[5], root.upcast_ref());
        assert!(
            capture_before.1 >= 500.0,
            "capture card starts below the 488 px viewport: {capture_before:?}"
        );
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
        pump_events(10);
        assert_eq!(adjustment.value().round() as i32, 128);
        let capture_after = bounds_in(&cards[5], root.upcast_ref());
        assert!(
            (capture_after.1 - 404.0).abs() < 1.0
                && (capture_after.1 + capture_after.3 - 500.0).abs() < 1.0,
            "capture card must be fully visible after scrolling: {capture_after:?}"
        );
        for focus_id in ["focus:quick-screenshot", "focus:quick-record"] {
            let action = widget_named(&cards[5], focus_id)
                .unwrap_or_else(|| panic!("scrolled capture card exposes {focus_id}"));
            let action_bounds = bounds_in(&action, root.upcast_ref());
            assert!(
                action_bounds.0 >= capture_after.0 - 0.05
                    && action_bounds.0 + action_bounds.2
                        <= capture_after.0 + capture_after.2 + 0.05
                    && action_bounds.1 >= capture_after.1 - 0.05
                    && action_bounds.1 + action_bounds.3
                        <= capture_after.1 + capture_after.3 + 0.05,
                "{focus_id} stays reachable inside the scrolled capture card: {action_bounds:?} in {capture_after:?}"
            );
        }
        let network_after = bounds_in(&cards[0], root.upcast_ref());
        assert!(
            network_after.1 + network_after.3 <= 12.0,
            "the network card is scrolled out above the viewport: {network_after:?}"
        );
        narrow.borrow().window.destroy();
        pump_events(1);

        // 384×512: the same six-card root in two columns, no scrolling.
        let wide = build_state_with_options(application, Scenario::Ready, 384, 512, false);
        open_quick_for_test(&wide);
        let root = wide.borrow().root.clone();
        let surface = widget_named(root.upcast_ref(), "quick-overlay-surface")
            .expect("384 quick overlay surface");
        assert_bounds(
            &surface,
            root.upcast_ref(),
            "384 quick surface",
            (0.0, 0.0, 384.0, 512.0),
        );
        let scroller = widget_named(root.upcast_ref(), "quick-scroll").expect("384 scroll");
        assert_bounds(
            &scroller,
            root.upcast_ref(),
            "384 quick scroll",
            (12.0, 12.0, 360.0, 488.0),
        );
        let card_ids = [
            "widget.network",
            "widget.audio",
            "widget.bluetooth",
            "widget.do-not-disturb",
            "widget.brightness",
            "widget.capture",
        ];
        let cards: Vec<Widget> = card_ids
            .iter()
            .map(|id| {
                widget_named(root.upcast_ref(), &format!("quick-card:{id}"))
                    .unwrap_or_else(|| panic!("missing 384 quick card {id}"))
            })
            .collect();
        burn_six_card_assertions(&surface, &cards);
        let row_height = (512.0 - 24.0 - 16.0) / 3.0;
        for (name, card, x, y) in [
            ("network", &cards[0], 12.0, 12.0),
            ("audio", &cards[1], 196.0, 12.0),
            ("bluetooth", &cards[2], 12.0, 12.0 + row_height + 8.0),
            ("do-not-disturb", &cards[3], 196.0, 12.0 + row_height + 8.0),
            (
                "brightness",
                &cards[4],
                12.0,
                12.0 + 2.0 * (row_height + 8.0),
            ),
            ("capture", &cards[5], 196.0, 12.0 + 2.0 * (row_height + 8.0)),
        ] {
            let actual = bounds_in(card, root.upcast_ref());
            assert!(
                (actual.0 - x).abs() < 1.0
                    && (actual.1 - y).abs() < 1.0
                    && (actual.2 - 176.0).abs() < 1.0
                    && (actual.3 - row_height).abs() < 1.0,
                "384 two-column card {name} expected ({x},{y},176,{row_height}), got {actual:?}"
            );
        }
        assert!(
            widget_named(&cards[1], "quick-volume").is_some(),
            "the audio card keeps its volume bar in the wide+tall tier"
        );
        let audio = find_focusable(&cards[1], "focus:quick-audio-devices")
            .expect("384 two-column audio card exposes focus:quick-audio-devices");
        let audio_card_bounds = bounds_in(&cards[1], root.upcast_ref());
        let audio_bounds = bounds_in(&audio, root.upcast_ref());
        assert!(
            audio.is_sensitive()
                && audio_bounds.0 >= audio_card_bounds.0 - 0.05
                && audio_bounds.0 + audio_bounds.2
                    <= audio_card_bounds.0 + audio_card_bounds.2 + 0.05
                && audio_bounds.1 >= audio_card_bounds.1 - 0.05
                && audio_bounds.1 + audio_bounds.3
                    <= audio_card_bounds.1 + audio_card_bounds.3 + 0.05,
            "focus:quick-audio-devices stays reachable inside the 384 card: {audio_bounds:?} in {audio_card_bounds:?}"
        );
        for focus_id in ["focus:quick-screenshot", "focus:quick-record"] {
            let action = widget_named(&cards[5], focus_id)
                .unwrap_or_else(|| panic!("384 two-column card exposes {focus_id}"));
            let card_bounds = bounds_in(&cards[5], root.upcast_ref());
            let action_bounds = bounds_in(&action, root.upcast_ref());
            assert!(
                action_bounds.0 >= card_bounds.0 - 0.05
                    && action_bounds.0 + action_bounds.2
                        <= card_bounds.0 + card_bounds.2 + 0.05
                    && action_bounds.1 >= card_bounds.1 - 0.05
                    && action_bounds.1 + action_bounds.3
                        <= card_bounds.1 + card_bounds.3 + 0.05,
                "{focus_id} stays reachable inside the 384 card: {action_bounds:?} in {card_bounds:?}"
            );
        }
        let scroller_widget = scroller
            .downcast::<gtk4::ScrolledWindow>()
            .expect("384 scroll window");
        let adjustment = scroller_widget.vadjustment();
        assert!(
            adjustment.upper() <= adjustment.page_size() + 1.0,
            "384×512 fits all six cards without scrolling: upper={} page={}",
            adjustment.upper(),
            adjustment.page_size()
        );
        wide.borrow().window.destroy();
        pump_events(1);

        // A missing projection keeps its slot with a reason placeholder.
        let missing = build_state_with_options(application, Scenario::Ready, 384, 512, false);
        {
            let mut app = missing.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.quick.brightness = None;
            app.controller.apply_snapshot(snapshot);
        }
        open_quick_for_test(&missing);
        let root = missing.borrow().root.clone();
        let brightness = widget_named(root.upcast_ref(), "quick-card:widget.brightness")
            .expect("brightness placeholder slot");
        assert!(
            brightness.has_css_class("quick-card-placeholder"),
            "missing brightness keeps a placeholder card"
        );
        let brightness_bounds = bounds_in(&brightness, root.upcast_ref());
        let expected_y = 12.0 + 2.0 * (row_height + 8.0);
        assert!(
            (brightness_bounds.0 - 12.0).abs() < 1.0
                && (brightness_bounds.1 - expected_y).abs() < 1.0
                && (brightness_bounds.2 - 176.0).abs() < 1.0,
            "missing slot keeps its declared position and size: {brightness_bounds:?}"
        );
        let texts = label_texts(&brightness);
        assert!(
            texts.iter().any(|text| text.contains("亮度投影不可用")),
            "missing slot shows its reason: {texts:?}"
        );
        assert!(
            !widget_named(root.upcast_ref(), "quick-card:widget.network")
                .expect("network card")
                .has_css_class("quick-card-placeholder"),
            "the other cards stay live"
        );
        missing.borrow().window.destroy();
        pump_events(1);

        // The assembly references no trigger sources while the read model
        // still carries network/volume/battery values: only the Core
        // projection can select the 40×40 entry and read-only reason panel.
        let degraded = build_state_with_options(application, Scenario::Ready, 376, 512, false);
        {
            let mut app = degraded.borrow_mut();
            let mut assembly = app.assembly.take().expect("formal assembly");
            replace_trigger_references(&mut assembly, &[]);
            app.assembly = Some(assembly);
        }
        {
            let app = degraded.borrow();
            let snapshot = app.controller.snapshot().expect("snapshot");
            assert!(!snapshot.quick.network_label.trim().is_empty());
            assert!(snapshot.quick.session_volume_percent.is_some());
            assert!(snapshot.quick.battery_percent.is_some());
            let projection = shell2::quick_trigger_projection(&app).expect("projection");
            assert!(
                projection.is_placeholder() && projection.resolved.is_empty(),
                "all trigger references are missing from the assembly: {projection:?}"
            );
        }
        refresh_and_allocate(&degraded);
        let root = degraded.borrow().root.clone();
        let quick_entry =
            find_focusable(root.upcast_ref(), "focus:panel-quick").expect("panel quick entry");
        assert!(
            quick_entry.has_css_class("quick-trigger-placeholder"),
            "all-missing entry keeps the 40×40 placeholder"
        );
        assert_bounds(
            &quick_entry,
            root.upcast_ref(),
            "all-missing 40x40 trigger",
            (
                bounds_in(&quick_entry, root.upcast_ref()).0,
                bounds_in(&quick_entry, root.upcast_ref()).1,
                40.0,
                40.0,
            ),
        );
        assert!(
            quick_entry
                .tooltip_text()
                .unwrap_or_default()
                .contains("网络、声音、电池三项触发投影全部缺失"),
            "{:?}",
            quick_entry.tooltip_text()
        );
        open_quick_for_test(&degraded);
        let root = degraded.borrow().root.clone();
        let panel =
            widget_named(root.upcast_ref(), "shell2-quick-all-missing").expect("all-missing panel");
        assert!(
            widgets_with_class(panel.upcast_ref(), "quick-card").is_empty(),
            "all-missing must not render the six-card root"
        );
        let texts = label_texts(&panel);
        assert!(
            texts.iter().any(|text| text.contains("快捷设置暂不可用")),
            "{texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|text| text.contains("网络、声音、电池三项触发投影全部缺失")),
            "{texts:?}"
        );
        let back = find_focusable(root.upcast_ref(), "focus:shell2-quick-missing-back")
            .expect("all-missing back control");
        back.downcast::<gtk4::Button>()
            .expect("back button")
            .emit_clicked();
        refresh_and_allocate(&degraded);
        assert!(
            degraded.borrow().controller.overlay().is_none(),
            "all-missing back closes the quick-settings overlay"
        );
        degraded.borrow().window.destroy();
        pump_events(1);
    }

    fn quick_actions_and_projection_checks(application: &Application) {
        // 1. Audio card opens the AudioDevices sublayer and real Escape returns
        // to the six-card quick-settings root.
        let state = build_state_with_options(application, Scenario::Ready, 384, 512, false);
        let xid = prepare_real_key_window(&state, "quick audio sublayer Escape return");
        open_quick_for_test(&state);
        let root = state.borrow().root.clone();
        let audio_card =
            widget_named(root.upcast_ref(), "quick-card:widget.audio").expect("audio card");
        let open_audio = find_focusable(&audio_card, "focus:quick-audio-devices")
            .expect("audio card exposes the audio-devices sublayer button");
        open_audio
            .downcast::<gtk4::Button>()
            .expect("audio devices button")
            .emit_clicked();
        refresh_and_allocate(&state);
        assert_eq!(
            state.borrow().controller.overlay(),
            Some(&ShellOverlay::AudioDevices),
            "clicking audio devices opens the temporary audio sublayer"
        );
        send_real_key(
            &xid,
            "Escape",
            "return from audio devices to quick settings",
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            pump_events(1);
            if state.borrow().controller.overlay() == Some(&ShellOverlay::QuickSettings) {
                break;
            }
        }
        assert_eq!(
            state.borrow().controller.overlay(),
            Some(&ShellOverlay::QuickSettings),
            "Escape from audio devices must return to the quick-settings parent overlay"
        );
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        assert_eq!(
            widgets_with_class(root.upcast_ref(), "quick-card").len(),
            6,
            "returning from audio devices restores the six-card root"
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 4. Per-output presentation instances on one Seat with primary a1:
        // both runtime outputs mount their own surface and real trigger entry;
        // a1 is all-missing while a2 stays healthy, and each is operated from
        // its own entry without touching primary_output or a shared field.
        let multi = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        {
            let mut app = multi.borrow_mut();
            let mut assembly = app.assembly.take().expect("formal assembly");
            for provider in ["org.luwe.network", "org.luwe.audio", "org.luwe.battery"] {
                assembly.set_output_provider_unavailable("a1", provider, "输出 a1 投影缺失");
            }
            app.assembly = Some(assembly);
        }
        refresh_and_allocate(&multi);
        {
            let app = multi.borrow();
            let snapshot = app.controller.snapshot().expect("snapshot");
            assert_eq!(
                snapshot
                    .layout
                    .primary_output
                    .as_ref()
                    .map(|output| output.as_str()),
                Some("a1"),
                "the primary output stays a1 throughout"
            );
            assert_eq!(snapshot.layout.outputs.len(), 2, "both outputs exist");
            assert!(
                !snapshot.quick.network_label.trim().is_empty(),
                "a1 all-missing still leaves snapshot values present"
            );
            assert!(snapshot.quick.session_volume_percent.is_some());
            assert!(snapshot.quick.battery_percent.is_some());
            assert_eq!(active_output_id(&app), Some("a1"));
            assert!(
                shell2::quick_all_missing_reason(&app).is_some(),
                "a1 has all triggers degraded in its projection"
            );
        }
        // Both output instances expose their own real entry in the same formal
        // startup; a2 is mounted alongside a1 without moving the primary.
        let a2_page = {
            let app = multi.borrow();
            let surface = app
                .surfaces
                .get(&HostKey::desktop("a2"))
                .expect("second output surface is mounted");
            surface.page.clone().upcast::<Widget>()
        };
        let a2_entry = find_focusable(a2_page.upcast_ref(), "focus:panel-quick")
            .expect("second output entry exists in its own surface");
        {
            let app = multi.borrow();
            assert_eq!(app.surfaces.len(), 2, "both output surfaces are mounted");
            for output_id in ["a1", "a2"] {
                let surface = app
                    .surfaces
                    .get(&HostKey::desktop(output_id))
                    .expect("mounted output surface");
                assert_eq!(surface.surface_output, output_id);
                assert_eq!(
                    surface.binding.as_ref().expect("output binding").output_id,
                    output_id
                );
            }
        }
        let a1_page = surface_page(&multi, "a1");
        let a1_entry =
            find_focusable(a1_page.upcast_ref(), "focus:panel-quick").expect("a1 quick entry");
        assert!(a1_entry.has_css_class("quick-trigger-placeholder"));
        let a1_bounds = bounds_in(&a1_entry, a1_page.upcast_ref());
        assert!(
            (a1_bounds.2 - 40.0).abs() < 0.5 && (a1_bounds.3 - 40.0).abs() < 0.5,
            "a1 all-missing entry keeps the 40×40 size: {a1_bounds:?}"
        );
        a1_entry
            .downcast::<gtk4::Button>()
            .expect("a1 quick button")
            .emit_clicked();
        refresh_and_allocate(&multi);
        let a1_page = surface_page(&multi, "a1");
        let reason_panel = widget_named(a1_page.upcast_ref(), "shell2-quick-all-missing")
            .expect("a1 reason panel");
        assert!(
            widgets_with_class(reason_panel.upcast_ref(), "quick-card").is_empty(),
            "a1 all-missing must not render the six-card root"
        );
        assert!(
            label_texts(&reason_panel)
                .iter()
                .any(|text| text.contains("网络、声音、电池三项触发投影全部缺失")),
            "a1 reason panel names the missing projections: {:?}",
            label_texts(&reason_panel)
        );
        {
            let app = multi.borrow();
            assert_eq!(app.active_quick_output.as_deref(), Some("a1"));
            assert_eq!(active_output_id(&app), Some("a1"));
            assert!(app.quick_instances.contains_key("a1"));
        }
        multi.borrow_mut().controller.back();
        refresh_and_allocate(&multi);
        assert!(multi.borrow().controller.overlay().is_none());

        // The a2 entry already exists in the same formal startup: each
        // output's entry carries its own Core binding.
        let (a1_projection, a2_projection) = {
            let app = multi.borrow();
            let snapshot = app.controller.snapshot().expect("snapshot");
            assert_eq!(
                snapshot
                    .layout
                    .primary_output
                    .as_ref()
                    .map(|output| output.as_str()),
                Some("a1")
            );
            let binding = app
                .surfaces
                .get(&HostKey::desktop("a2"))
                .expect("a2 surface")
                .binding
                .clone()
                .expect("a2 binding");
            assert_eq!(binding.output_id, "a2");
            assert_eq!(binding.generation, 1);
            let assembly = app.assembly.as_ref().expect("assembly");
            let runtime = shell2::output_runtime(&app).expect("core runtime");
            let a2 = assembly
                .quick_settings_projection_for_binding(&binding, runtime)
                .expect("a2 binding resolves");
            let a1 = assembly
                .quick_settings_projection_for_output("a1")
                .expect("a1 projection");
            (a1, a2)
        };
        // Isolated counterexample: querying the primary output for a2 would
        // resolve a1's all-missing placeholder and fail a2's six-card check.
        assert!(
            a1_projection.is_placeholder(),
            "counterexample: primary-output lookup for a2 must fail the six-card assertion"
        );
        assert_eq!(a2_projection.resolved.len(), 3);
        assert!(!a2_projection.is_placeholder());
        a2_entry
            .clone()
            .downcast::<gtk4::Button>()
            .expect("a2 quick button")
            .emit_clicked();
        refresh_and_allocate(&multi);
        assert_eq!(active_output_id(&multi.borrow()), Some("a2"));
        let root = multi.borrow().root.clone();
        burn_six_card_assertions(
            root.upcast_ref(),
            &widgets_with_class(root.upcast_ref(), "quick-card"),
        );
        assert!(
            !a2_entry.has_css_class("quick-trigger-placeholder"),
            "the second real entry is healthy and mounted alongside a1"
        );
        assert!(
            shell2::quick_all_missing_reason(&multi.borrow()).is_none(),
            "a2's own projection resolves the six-card root"
        );
        {
            let app = multi.borrow();
            assert_eq!(app.active_quick_output.as_deref(), Some("a2"));
            assert_eq!(
                app.quick_instances
                    .get("a2")
                    .map(|instance| instance.binding.generation),
                Some(1)
            );
        }

        // Single degraded trigger on a2 keeps its slot with reason; audio
        // service offline with the provider present is an offline state, not
        // a missing-provider placeholder.
        {
            let mut app = multi.borrow_mut();
            app.assembly
                .as_mut()
                .expect("assembly")
                .set_output_provider_unavailable("a2", "org.luwe.network", "a2 网络触发缺失");
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            for route in &mut snapshot.quick.audio.routes {
                route.offline = true;
            }
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&multi);
        assert!(shell2::quick_all_missing_reason(&multi.borrow()).is_none());
        let root = multi.borrow().root.clone();
        let net_card =
            widget_named(root.upcast_ref(), "quick-card:widget.network").expect("network slot");
        assert!(net_card.has_css_class("quick-card-placeholder"));
        assert!(label_texts(&net_card)
            .iter()
            .any(|text| text.contains("a2 网络触发缺失")));
        let audio_card =
            widget_named(root.upcast_ref(), "quick-card:widget.audio").expect("audio card");
        assert!(
            !audio_card.has_css_class("quick-card-placeholder"),
            "audio backend offline with provider present is not a provider placeholder"
        );
        let audio_texts = label_texts(&audio_card);
        assert!(
            audio_texts
                .iter()
                .any(|text| text.contains("后端离线") || text.contains("服务离线")),
            "offline audio service reports offline state: {audio_texts:?}"
        );

        // Open the audio sub-layer on a2, focus a control, then switch to a1's
        // real entry and back; each output keeps its own stack and focus.
        let root = multi.borrow().root.clone();
        find_focusable(
            &widget_named(root.upcast_ref(), "quick-card:widget.audio").expect("audio card"),
            "focus:quick-audio-devices",
        )
        .expect("audio sub-layer entry")
        .downcast::<gtk4::Button>()
        .expect("audio devices button")
        .emit_clicked();
        refresh_and_allocate(&multi);
        assert_eq!(
            multi.borrow().controller.overlay(),
            Some(&ShellOverlay::AudioDevices)
        );
        let root = multi.borrow().root.clone();
        let focused_audio =
            find_focusable(root.upcast_ref(), "focus:overlay-back").expect("audio back control");
        focused_audio.grab_focus();
        pump_events(2);
        let a2_focus = focused_key(root.upcast_ref()).expect("focused key in audio sub-layer");
        {
            let mut app = multi.borrow_mut();
            shell2::sync_quick_instances(&mut app);
            let instance = app.quick_instances.get("a2").expect("a2 popup instance");
            assert_eq!(
                instance.stack,
                vec![ShellOverlay::QuickSettings, ShellOverlay::AudioDevices]
            );
            assert_eq!(instance.focus.as_deref(), Some(a2_focus.as_str()));
        }
        let a1_binding_before_revoke = {
            let app = multi.borrow();
            app.surfaces
                .get(&HostKey::desktop("a1"))
                .expect("a1 surface")
                .binding
                .clone()
                .expect("a1 binding")
        };
        let a1_page = surface_page(&multi, "a1");
        find_focusable(a1_page.upcast_ref(), "focus:panel-quick")
            .expect("a1 real entry")
            .downcast::<gtk4::Button>()
            .expect("a1 quick button")
            .emit_clicked();
        refresh_and_allocate(&multi);
        assert_eq!(
            multi.borrow().active_quick_output.as_deref(),
            Some("a1"),
            "switching to a1's formal entry suspends a2's popup"
        );
        {
            let app = multi.borrow();
            let a2_instance = app.quick_instances.get("a2").expect("a2 instance kept");
            assert_eq!(
                a2_instance.stack,
                vec![ShellOverlay::QuickSettings, ShellOverlay::AudioDevices],
                "a2 stack survives switching to a1"
            );
            assert_eq!(a2_instance.focus.as_deref(), Some(a2_focus.as_str()));
        }
        let a2_page = surface_page(&multi, "a2");
        find_focusable(a2_page.upcast_ref(), "focus:panel-quick")
            .expect("a2 real entry")
            .downcast::<gtk4::Button>()
            .expect("a2 quick button")
            .emit_clicked();
        refresh_and_allocate(&multi);
        assert_eq!(
            multi.borrow().controller.overlay(),
            Some(&ShellOverlay::AudioDevices),
            "returning to a2 restores its audio sub-layer"
        );
        assert_eq!(
            focused_key(multi.borrow().root.upcast_ref()).as_deref(),
            Some(a2_focus.as_str()),
            "focus follows the a2 instance stack"
        );

        // Revoke a1 while a2 is open: only a1's surface and popup instance
        // are unmounted; a2's stack, focus and generation stay untouched.
        let a1_output = {
            let mut app = multi.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            let output = snapshot
                .layout
                .outputs
                .iter()
                .find(|output| output.id.as_str() == "a1")
                .cloned()
                .expect("a1 output");
            snapshot
                .layout
                .outputs
                .retain(|output| output.id.as_str() != "a1");
            app.controller.apply_snapshot(snapshot);
            output
        };
        refresh_and_allocate(&multi);
        {
            let app = multi.borrow();
            assert!(
                !app.surfaces.contains_key(&HostKey::desktop("a1")),
                "a1 surface unmounted"
            );
            assert!(
                !app.quick_instances.contains_key("a1"),
                "a1 instance revoked"
            );
            let a2_instance = app.quick_instances.get("a2").expect("a2 instance kept");
            assert_eq!(
                a2_instance.stack,
                vec![ShellOverlay::QuickSettings, ShellOverlay::AudioDevices],
                "revoking a1 must not touch a2's popup stack"
            );
            assert_eq!(
                a2_instance.focus.as_deref(),
                Some(a2_focus.as_str()),
                "revoking a1 must not touch a2's focus"
            );
            assert_eq!(a2_instance.binding.generation, 1);
            assert_eq!(app.active_quick_output.as_deref(), Some("a2"));
        }
        assert_eq!(
            multi.borrow().controller.overlay(),
            Some(&ShellOverlay::AudioDevices),
            "a2's sub-layer stays open after revoking a1"
        );
        assert_eq!(
            focused_key(multi.borrow().root.upcast_ref()).as_deref(),
            Some(a2_focus.as_str()),
            "a2's focus stays put after revoking a1"
        );

        // Reconnecting a1 mounts a fresh surface instance generation without
        // reallocating a2, and the old a1 entry can no longer trigger.
        {
            let mut app = multi.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.layout.outputs.push(a1_output);
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&multi);
        {
            let mut app = multi.borrow_mut();
            let fresh_a1 = app
                .surfaces
                .get(&HostKey::desktop("a1"))
                .expect("reconnected a1 surface")
                .binding
                .clone()
                .expect("fresh a1 binding");
            assert!(
                fresh_a1.generation > a1_binding_before_revoke.generation,
                "reconnect must use a new instance generation: {} vs {}",
                fresh_a1.generation,
                a1_binding_before_revoke.generation
            );
            let a2_instance = app.quick_instances.get("a2").expect("a2 instance");
            assert_eq!(
                a2_instance.binding.generation, 1,
                "reconnecting a1 must not reallocate a2's instance generation"
            );
            assert_eq!(a2_instance.focus.as_deref(), Some(a2_focus.as_str()));
            let assembly = app.assembly.as_ref().expect("assembly");
            let runtime = shell2::output_runtime(&app).expect("runtime");
            let stale = assembly
                .quick_settings_projection_for_binding(&a1_binding_before_revoke, runtime)
                .expect_err("old a1 binding must not validate after reconnect");
            assert!(stale.contains("过期"), "{stale}");
            assert!(
                assembly
                    .quick_settings_projection_for_binding(&fresh_a1, runtime)
                    .is_ok(),
                "fresh a1 generation resolves its projection"
            );
            shell2::open_quick_trigger(&mut app, Some(a1_binding_before_revoke.clone()));
            assert!(
                app.local_error
                    .as_deref()
                    .is_some_and(|error| error.contains("过期")),
                "a stale trigger hit must be rejected: {:?}",
                app.local_error
            );
            assert_eq!(
                app.active_quick_output.as_deref(),
                Some("a2"),
                "a stale a1 hit must not steal a2's popup"
            );
        }
        multi.borrow().window.destroy();
        pump_events(1);

        // A trigger reference removed from the assembly document keeps that
        // one card's slot with a reason while the other cards remain live,
        // even though the read model still has a network value.
        let partial = build_state_with_options(application, Scenario::Ready, 384, 512, false);
        {
            let mut app = partial.borrow_mut();
            let mut assembly = app.assembly.take().expect("formal assembly");
            replace_trigger_references(&mut assembly, &["widget.audio", "widget.battery"]);
            app.assembly = Some(assembly);
        }
        set_brightness_projection(&partial, Some(writable_brightness_view("a1", 55, 3)));
        {
            let app = partial.borrow();
            let snapshot = app.controller.snapshot().expect("snapshot");
            assert!(!snapshot.quick.network_label.trim().is_empty());
            let projection = shell2::quick_trigger_projection(&app).expect("projection");
            assert!(!projection.is_placeholder());
            assert_eq!(projection.resolved.len(), 2);
            assert!(projection.degraded.is_empty());
        }
        refresh_and_allocate(&partial);
        assert!(shell2::quick_all_missing_reason(&partial.borrow()).is_none());
        open_quick_for_test(&partial);
        let root = partial.borrow().root.clone();
        let network =
            widget_named(root.upcast_ref(), "quick-card:widget.network").expect("network slot");
        assert!(
            network.has_css_class("quick-card-placeholder"),
            "the removed network trigger keeps its slot as a placeholder"
        );
        assert!(
            label_texts(&network)
                .iter()
                .any(|text| text.contains("触发源投影已移除")),
            "{:?}",
            label_texts(&network)
        );
        for id in ["widget.audio", "widget.brightness", "widget.capture"] {
            let card = widget_named(root.upcast_ref(), &format!("quick-card:{id}"))
                .unwrap_or_else(|| panic!("live card {id}"));
            assert!(!card.has_css_class("quick-card-placeholder"));
        }
        partial.borrow().window.destroy();
        pump_events(1);

        // Provider present but service offline must stay an offline state,
        // not a missing-provider placeholder.
        let offline = build_state_with_options(application, Scenario::Ready, 384, 512, false);
        {
            let mut app = offline.borrow_mut();
            let mut snapshot = app.controller.snapshot().cloned().expect("snapshot");
            snapshot.quick.network_offline = true;
            for route in &mut snapshot.quick.audio.routes {
                route.offline = true;
            }
            app.controller.apply_snapshot(snapshot);
        }
        refresh_and_allocate(&offline);
        assert!(shell2::quick_all_missing_reason(&offline.borrow()).is_none());
        open_quick_for_test(&offline);
        let root = offline.borrow().root.clone();
        for (id, expected) in [("widget.network", "服务离线"), ("widget.audio", "后端离线")]
        {
            let card = widget_named(root.upcast_ref(), &format!("quick-card:{id}"))
                .unwrap_or_else(|| panic!("offline card {id}"));
            assert!(
                !card.has_css_class("quick-card-placeholder"),
                "{id} with provider present must not be a missing-provider placeholder"
            );
            assert!(
                label_texts(&card)
                    .iter()
                    .any(|text| text.contains(expected)),
                "{id} must report its offline service: {:?}",
                label_texts(&card)
            );
        }
        offline.borrow().window.destroy();
        pump_events(1);
    }

    fn burn_six_card_assertions(surface: &Widget, cards: &[Widget]) {
        assert_eq!(cards.len(), 6);
        assert_eq!(
            widgets_with_class(surface, "quick-card").len(),
            6,
            "quick settings renders exactly six status cards"
        );
    }

    #[derive(Default)]
    struct TestCaptureProviderLog {
        screenshot_requests: Vec<(InteractionContext, u64)>,
        recording_requests: Vec<(InteractionContext, u64)>,
        stop_requests: Vec<(InteractionContext, Option<String>, u64)>,
        open_requests: Vec<(InteractionContext, String)>,
    }

    struct TestCaptureProvider {
        log: TestCaptureLogHandle,
        events: TestCaptureEventHandle,
    }

    type TestCaptureLogHandle = Rc<RefCell<TestCaptureProviderLog>>;
    type TestCaptureEventHandle = Rc<RefCell<VecDeque<(Instant, CaptureEvent)>>>;

    const CAPTURE_RECEIPT_DELAY: Duration = Duration::from_millis(250);

    fn schedule_capture_event(
        events: &TestCaptureEventHandle,
        delay: Duration,
        event: CaptureEvent,
    ) {
        events
            .borrow_mut()
            .push_back((Instant::now() + delay, event));
    }

    impl TestCaptureProvider {
        fn new() -> (Self, TestCaptureLogHandle, TestCaptureEventHandle) {
            let log = Rc::new(RefCell::new(TestCaptureProviderLog::default()));
            let events = Rc::new(RefCell::new(VecDeque::new()));
            (
                Self {
                    log: Rc::clone(&log),
                    events: Rc::clone(&events),
                },
                log,
                events,
            )
        }
    }

    impl CaptureProvider for TestCaptureProvider {
        fn request_screenshot(&mut self, context: &InteractionContext, request_id: u64) {
            self.log
                .borrow_mut()
                .screenshot_requests
                .push((context.clone(), request_id));
        }

        fn start_recording(&mut self, context: &InteractionContext, request_id: u64) {
            self.log
                .borrow_mut()
                .recording_requests
                .push((context.clone(), request_id));
        }

        fn stop_recording(
            &mut self,
            context: &InteractionContext,
            session_id: Option<&str>,
            request_id: u64,
        ) {
            self.log.borrow_mut().stop_requests.push((
                context.clone(),
                session_id.map(str::to_string),
                request_id,
            ));
        }

        fn open_screenshot(&mut self, context: &InteractionContext, location: &str) {
            self.log
                .borrow_mut()
                .open_requests
                .push((context.clone(), location.to_string()));
        }

        fn take_events(&mut self) -> Vec<CaptureEvent> {
            let now = Instant::now();
            let mut queue = self.events.borrow_mut();
            let mut due = Vec::new();
            let mut pending = VecDeque::new();
            while let Some((when, event)) = queue.pop_front() {
                if when <= now {
                    due.push(event);
                } else {
                    pending.push_back((when, event));
                }
            }
            *queue = pending;
            due
        }
    }

    fn formal_capture_boundary_checks(application: &Application) {
        use luwe_shell_core::ids::LoginRef;
        use luwe_shell_core::intent::Intent;

        let capture_card_widget = |state: &Rc<RefCell<AppState>>| -> Option<Widget> {
            let root = state.borrow().root.clone();
            widget_named(root.upcast_ref(), "quick-card:widget.capture")
        };
        let card_texts = |state: &Rc<RefCell<AppState>>| -> Vec<String> {
            capture_card_widget(state)
                .map(|card| label_texts(&card))
                .unwrap_or_default()
        };
        let capture_action = |state: &Rc<RefCell<AppState>>, name: &str| -> Option<Widget> {
            capture_card_widget(state).and_then(|card| find_focusable(&card, name))
        };
        let click_capture_action = |state: &Rc<RefCell<AppState>>, name: &str| {
            capture_action(state, name)
                .unwrap_or_else(|| panic!("capture action {name}"))
                .downcast::<gtk4::Button>()
                .expect("capture button")
                .emit_clicked();
        };

        let (provider, log, events) = TestCaptureProvider::new();
        let state = build_formal_capture_state(application, 1280, 800, provider);
        assert!(
            state.borrow().capture.is_some(),
            "startup assembly must bind the session capture adapter"
        );
        let login = state
            .borrow()
            .controller
            .snapshot()
            .expect("formal snapshot")
            .login
            .clone();
        let expected_generation = formal::generation_u64(
            &login_test_startup(&login_hex_id('a'), false, false)
                .login
                .generation,
        );
        assert_eq!(
            login.generation, expected_generation,
            "snapshot login generation comes from the verified startup"
        );
        assert_ne!(
            login.generation, 0,
            "verified startup generation is not an absent placeholder"
        );
        assert_ne!(
            login.generation, 1,
            "the demo default generation must not leak into the formal path"
        );
        let quick_entry = panel_quick_entry(&state);
        quick_entry
            .downcast::<gtk4::Button>()
            .expect("quick entry button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                let root = state.borrow().root.clone();
                state.borrow().controller.overlay() == Some(&ShellOverlay::QuickSettings)
                    && widget_named(root.upcast_ref(), "quick-card:widget.capture").is_some()
            },
            "actual quick-settings entry opens the formal popup",
        );

        // 1. Missing endpoints stay disabled with an explicit reason and send
        // zero provider requests even when the disabled controls are activated.
        let capture_card = capture_card_widget(&state).expect("capture card");
        let screenshot =
            widget_named(&capture_card, "focus:quick-screenshot").expect("screenshot action");
        let record = widget_named(&capture_card, "focus:quick-record").expect("record action");
        assert!(
            !screenshot.is_sensitive(),
            "screenshot must stay disabled until the login capability is confirmed"
        );
        assert!(
            !record.is_sensitive(),
            "recording must stay disabled until the login capability is confirmed"
        );
        assert_eq!(
            screenshot.tooltip_text().as_deref(),
            Some(capture::UNVERIFIED_SCREENSHOT_REASON)
        );
        assert_eq!(
            record.tooltip_text().as_deref(),
            Some(capture::UNVERIFIED_RECORDING_REASON)
        );
        screenshot
            .downcast::<gtk4::Button>()
            .expect("screenshot action button")
            .emit_clicked();
        record
            .downcast::<gtk4::Button>()
            .expect("record action button")
            .emit_clicked();
        let (shot_error, record_error) = {
            let mut app = state.borrow_mut();
            app.local_error = None;
            let shot = app
                .controller
                .request_screenshot()
                .expect_err("missing screenshot capability must be rejected");
            let rec = app
                .controller
                .request_recording()
                .expect_err("missing recording capability must be rejected");
            (shot, rec)
        };
        assert_eq!(shot_error, capture::UNVERIFIED_SCREENSHOT_REASON);
        assert_eq!(record_error, capture::UNVERIFIED_RECORDING_REASON);
        pump_events(30);
        assert!(log.borrow().screenshot_requests.is_empty());
        assert!(log.borrow().recording_requests.is_empty());

        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::Capabilities {
                login: login.clone(),
                screenshot: CaptureCapability::Available,
                recording: CaptureCapability::Available,
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                capture_action(&state, "focus:quick-screenshot").is_some()
                    && capture_action(&state, "focus:quick-record").is_some()
            },
            "delayed capability receipt enables capture actions",
        );

        // 2. Only a valid screenshot receipt exposes "open", using the
        // receipt's own location.
        click_capture_action(&state, "focus:quick-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().screenshot_requests.len() == 1,
            "screenshot intent reaches the provider through the main-loop poll",
        );
        let (screenshot_context, screenshot_request) = log.borrow().screenshot_requests[0].clone();
        assert_eq!(screenshot_context.login, login);
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "open must not appear before a completed screenshot receipt"
        );
        let receipt_location = "/home/user/Pictures/截图-2026-12-24-10-00.png".to_string();
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::ScreenshotCompleted {
                login: login.clone(),
                request_id: screenshot_request,
                file_name: "截图-2026-12-24-10-00.png".into(),
                location: receipt_location.clone(),
            },
        );
        pump_until(
            Duration::from_secs(3),
            || capture_action(&state, "focus:quick-open-screenshot").is_some(),
            "delayed screenshot receipt exposes open",
        );
        click_capture_action(&state, "focus:quick-open-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().open_requests.len() == 1,
            "open-screenshot intent reaches the provider through the main-loop poll",
        );
        let open_requests = log.borrow().open_requests.clone();
        assert_eq!(open_requests.len(), 1);
        assert_eq!(open_requests[0].1, receipt_location);

        // 3. Pending, expired, cancelled and failed receipts never report
        // success; a later completed capture opens its own location.
        click_capture_action(&state, "focus:quick-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().screenshot_requests.len() == 2,
            "second screenshot request reaches the provider",
        );
        let (_, pending_request) = log.borrow().screenshot_requests[1].clone();
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a new screenshot request clears the previous result"
        );
        pump_events(35);
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a request without a receipt must not report success"
        );

        let wait_for_consumed_event = |event: CaptureEvent| {
            schedule_capture_event(&events, CAPTURE_RECEIPT_DELAY, event);
            pump_until(
                Duration::from_secs(3),
                || events.borrow().is_empty(),
                "delayed capture receipt is polled",
            );
            pump_events(3);
        };
        wait_for_consumed_event(CaptureEvent::ScreenshotCompleted {
            login: LoginRef::new(login.id.clone(), login.generation + 1),
            request_id: pending_request,
            file_name: "过期截图.png".into(),
            location: "/home/user/Pictures/过期截图.png".into(),
        });
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a receipt from another login generation must not expose open"
        );
        wait_for_consumed_event(CaptureEvent::ScreenshotCompleted {
            login: login.clone(),
            request_id: pending_request + 100,
            file_name: "过期请求.png".into(),
            location: "/home/user/Pictures/过期请求.png".into(),
        });
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a receipt for an expired request must not expose open"
        );
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::ScreenshotCancelled {
                login: login.clone(),
                request_id: pending_request,
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                card_texts(&state)
                    .iter()
                    .any(|text| text.contains("已取消截图"))
            },
            "delayed cancellation reaches the capture card",
        );
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a cancelled screenshot must not expose open"
        );

        click_capture_action(&state, "focus:quick-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().screenshot_requests.len() == 3,
            "retry screenshot request reaches the provider",
        );
        let (_, failed_request) = log.borrow().screenshot_requests[2].clone();
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::ScreenshotFailed {
                login: login.clone(),
                request_id: failed_request,
                reason: "选择目标超时".into(),
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                card_texts(&state)
                    .iter()
                    .any(|text| text.contains("截图失败：选择目标超时"))
            },
            "delayed failure reaches the capture card without reporting success",
        );
        assert!(capture_action(&state, "focus:quick-open-screenshot").is_none());

        click_capture_action(&state, "focus:quick-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().screenshot_requests.len() == 4,
            "latest screenshot request reaches the provider",
        );
        let (_, final_request) = log.borrow().screenshot_requests[3].clone();
        let final_location = "/home/user/Pictures/截图-2026-12-24-10-05.png".to_string();
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::ScreenshotCompleted {
                login: login.clone(),
                request_id: final_request,
                file_name: "截图-2026-12-24-10-05.png".into(),
                location: final_location.clone(),
            },
        );
        pump_until(
            Duration::from_secs(3),
            || capture_action(&state, "focus:quick-open-screenshot").is_some(),
            "latest screenshot receipt exposes open",
        );
        click_capture_action(&state, "focus:quick-open-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().open_requests.len() == 2,
            "open uses the latest screenshot result",
        );
        assert_eq!(log.borrow().open_requests[1].1, final_location);
        assert_ne!(final_location, receipt_location);

        // 4. Opening the ScreenCast stream alone must not report recording.
        click_capture_action(&state, "focus:quick-record");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().recording_requests.len() == 1,
            "record intent reaches the provider through the main-loop poll",
        );
        let (_, recording_request) = log.borrow().recording_requests[0].clone();
        assert!(capture_action(&state, "focus:quick-stop-recording").is_none());
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::StreamOpened {
                login: login.clone(),
                request_id: recording_request,
                session_id: "screencast-1".into(),
                target: "内置屏".into(),
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                let texts = card_texts(&state);
                texts.iter().any(|text| text.contains("正在开始录屏"))
                    && !texts.iter().any(|text| text.contains("录制中"))
                    && capture_action(&state, "focus:quick-stop-recording").is_none()
            },
            "delayed StreamOpened keeps the recorder starting",
        );
        let starting = capture_card_widget(&state)
            .and_then(|card| widget_named(&card, "focus:quick-record"))
            .expect("record action stays visible while starting");
        assert!(!starting.is_sensitive());
        assert_eq!(starting.tooltip_text().as_deref(), Some("录制状态正在变化"));

        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::RecordingConfirmed {
                login: login.clone(),
                request_id: recording_request,
                session_id: "screencast-1".into(),
                target: "内置屏".into(),
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                card_texts(&state)
                    .iter()
                    .any(|text| text.contains("录制中"))
                    && capture_action(&state, "focus:quick-stop-recording").is_some()
            },
            "delayed recorder confirmation reports recording with stop",
        );

        // 5. While recording, saving the layout, reopening quick settings and
        // stopping still works through the actual UI controls.
        let root = state.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:overlay-back")
            .expect("quick-settings close control")
            .downcast::<gtk4::Button>()
            .expect("quick close button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || state.borrow().controller.overlay().is_none(),
            "quick settings closes before opening the layout editor",
        );
        pump_events(3);
        panel_focusable(&state, "focus:panel-launch")
            .downcast::<gtk4::Button>()
            .expect("launcher button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                matches!(
                    state.borrow().controller.overlay(),
                    Some(ShellOverlay::Launcher(_))
                )
            },
            "launcher opens for the layout save",
        );
        pump_events(3);
        let root = state.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:launcher-session")
            .expect("launcher session entry")
            .downcast::<gtk4::Button>()
            .expect("launcher session button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || state.borrow().controller.overlay() == Some(&ShellOverlay::SessionMenu),
            "session menu opens",
        );
        pump_events(3);
        let root = state.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:session-open-layout-editor")
            .expect("layout editor entry")
            .downcast::<gtk4::Button>()
            .expect("layout editor button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                state
                    .borrow()
                    .shell2
                    .as_ref()
                    .is_some_and(|shell2| shell2.editor_visible)
            },
            "layout editor opens while recording",
        );
        pump_events(3);
        let root = state.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:editor-save")
            .expect("editor save action")
            .downcast::<gtk4::Button>()
            .expect("save button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                state
                    .borrow()
                    .shell2
                    .as_ref()
                    .and_then(|shell2| shell2.status.as_deref())
                    .is_some_and(|status| status.contains("已保存布局差异"))
            },
            "layout save succeeds while recording",
        );
        let root = state.borrow().root.clone();
        find_focusable(root.upcast_ref(), "focus:editor-close")
            .expect("editor close action")
            .downcast::<gtk4::Button>()
            .expect("close editor button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                state
                    .borrow()
                    .shell2
                    .as_ref()
                    .is_some_and(|shell2| !shell2.editor_visible)
            },
            "layout editor closes",
        );
        pump_events(3);
        panel_quick_entry(&state)
            .downcast::<gtk4::Button>()
            .expect("quick entry button")
            .emit_clicked();
        pump_until(
            Duration::from_secs(2),
            || {
                state.borrow().controller.overlay() == Some(&ShellOverlay::QuickSettings)
                    && card_texts(&state)
                        .iter()
                        .any(|text| text.contains("录制中"))
                    && capture_action(&state, "focus:quick-stop-recording").is_some()
            },
            "recording survives layout save and quick-settings reopen",
        );
        let expected_revision = state
            .borrow()
            .controller
            .snapshot()
            .expect("snapshot")
            .quick
            .capture
            .recording
            .revision;
        click_capture_action(&state, "focus:quick-stop-recording");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().stop_requests.len() == 1,
            "stop intent reaches the provider through the main-loop poll",
        );
        let stop_requests = log.borrow().stop_requests.clone();
        assert_eq!(stop_requests[0].1.as_deref(), Some("screencast-1"));
        let stop_request = stop_requests[0].2;
        let intents = state.borrow().controller.intents().to_vec();
        assert!(
            intents.iter().any(|intent| matches!(
                intent,
                Intent::StopRecording {
                    expected_revision: revision,
                    request_id,
                    ..
                } if *revision == expected_revision && *request_id == stop_request
            )),
            "stop must carry the confirmed recording revision: {intents:?}"
        );

        // 6. Missing or mismatched close evidence keeps the stop pending and
        // disabled; only complete evidence for this session reports stopped.
        pump_until(
            Duration::from_secs(3),
            || {
                card_texts(&state)
                    .iter()
                    .any(|text| text.contains("停止待核对"))
                    && capture_card_widget(&state).is_some_and(|card| {
                        widget_named(&card, "focus:quick-stop-recording")
                            .is_some_and(|stop| !stop.is_sensitive())
                    })
            },
            "stop without close evidence stays pending and disabled",
        );
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::StopEvidence {
                login: login.clone(),
                request_id: stop_request,
                session_id: "screencast-1".into(),
                restricted_stream_closed: true,
                recorder_closed: false,
            },
        );
        pump_until(
            Duration::from_secs(3),
            || events.borrow().is_empty(),
            "incomplete stop evidence is polled",
        );
        pump_events(3);
        assert!(
            card_texts(&state)
                .iter()
                .any(|text| text.contains("停止待核对")),
            "missing recorder close evidence must keep the pending state"
        );
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::StopEvidence {
                login: login.clone(),
                request_id: stop_request,
                session_id: "screencast-other".into(),
                restricted_stream_closed: true,
                recorder_closed: true,
            },
        );
        pump_until(
            Duration::from_secs(3),
            || events.borrow().is_empty(),
            "mismatched stop evidence is polled",
        );
        pump_events(3);
        assert!(
            card_texts(&state)
                .iter()
                .any(|text| text.contains("停止待核对")),
            "another session's close evidence must not conclude this stop"
        );
        schedule_capture_event(
            &events,
            CAPTURE_RECEIPT_DELAY,
            CaptureEvent::StopEvidence {
                login: login.clone(),
                request_id: stop_request,
                session_id: "screencast-1".into(),
                restricted_stream_closed: true,
                recorder_closed: true,
            },
        );
        pump_until(
            Duration::from_secs(3),
            || {
                card_texts(&state)
                    .iter()
                    .any(|text| text.contains("已停止"))
                    && capture_action(&state, "focus:quick-record").is_some()
                    && capture_action(&state, "focus:quick-stop-recording").is_none()
            },
            "complete close evidence marks the recording stopped",
        );

        // 7. Session end drops the capture binding and stops polling the old
        // provider; a delayed receipt cannot resurrect success.
        click_capture_action(&state, "focus:quick-screenshot");
        pump_until(
            Duration::from_secs(3),
            || log.borrow().screenshot_requests.len() == 5,
            "pending screenshot request before session end",
        );
        let (_, session_request) = log.borrow().screenshot_requests[4].clone();
        schedule_capture_event(
            &events,
            Duration::from_millis(700),
            CaptureEvent::ScreenshotCompleted {
                login: login.clone(),
                request_id: session_request,
                file_name: "会话结束后的截图.png".into(),
                location: "/home/user/Pictures/会话结束后的截图.png".into(),
            },
        );
        state.borrow_mut().controller.begin_loading();
        pump_until(
            Duration::from_secs(2),
            || state.borrow().capture.is_none(),
            "session end drops the capture binding and stops polling",
        );
        assert!(state.borrow().controller.snapshot().is_none());
        pump_events(80);
        assert!(
            state.borrow().capture.is_none(),
            "the ended session must not retain a capture binding"
        );
        assert!(
            !events.borrow().is_empty(),
            "the old capture provider must not be polled after session end"
        );
        queue_refresh(&state);
        pump_events(5);
        assert!(
            capture_action(&state, "focus:quick-open-screenshot").is_none(),
            "a receipt after session end must not report capture success"
        );
        assert_eq!(
            state.borrow().controller.overlay(),
            None,
            "session end closes overlays"
        );

        destroy_login_state(&state);
    }

    fn brightness_control_checks(application: &Application) {
        use luwe_shell_core::intent::Intent;

        let readback_text = |state: &Rc<RefCell<AppState>>| -> Option<String> {
            let root = state.borrow().root.clone();
            widget_named(root.upcast_ref(), "quick-brightness-readback")
                .and_then(|widget| widget.downcast::<Label>().ok())
                .map(|label| label.text().to_string())
        };
        let notice_text = |state: &Rc<RefCell<AppState>>| -> Option<String> {
            let root = state.borrow().root.clone();
            widget_named(root.upcast_ref(), "quick-brightness-notice")
                .and_then(|widget| widget.downcast::<Label>().ok())
                .map(|label| label.text().to_string())
        };
        let brightness_card = |state: &Rc<RefCell<AppState>>| -> Option<Widget> {
            let root = state.borrow().root.clone();
            widget_named(root.upcast_ref(), "quick-card:widget.brightness")
        };
        let brightness_submits = |state: &Rc<RefCell<AppState>>| -> Vec<(OutputId, u8, u64)> {
            state
                .borrow()
                .controller
                .intents()
                .iter()
                .filter_map(|intent| match intent {
                    Intent::SubmitBrightness {
                        output,
                        target_percent,
                        expected_revision,
                        ..
                    } => Some((output.clone(), *target_percent, *expected_revision)),
                    _ => None,
                })
                .collect()
        };
        let open_brightness_detail =
            |state: &Rc<RefCell<AppState>>, context: &str| -> gtk4::Entry {
                let card = brightness_card(state)
                    .unwrap_or_else(|| panic!("{context}: brightness card keeps its slot"));
                find_focusable(&card, "focus:quick-brightness-adjust")
                    .unwrap_or_else(|| panic!("{context}: writable brightness exposes adjust"))
                    .downcast::<gtk4::Button>()
                    .expect("brightness adjust button")
                    .emit_clicked();
                pump_until(
                    Duration::from_secs(2),
                    || {
                        let root = state.borrow().root.clone();
                        widget_named(root.upcast_ref(), "quick-brightness-detail").is_some()
                    },
                    context,
                );
                let card = brightness_card(state)
                    .unwrap_or_else(|| panic!("{context}: expanded brightness card"));
                find_focusable(&card, "focus:action:brightness")
                    .unwrap_or_else(|| panic!("{context}: brightness field"))
                    .downcast::<gtk4::Entry>()
                    .expect("brightness field entry")
            };

        // A formal a2 entry must never borrow a1's writable projection; a
        // local a1 draft must not submit after the presented output changes.
        let state = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        set_brightness_projection(&state, Some(writable_brightness_view("a1", 55, 3)));
        open_quick_from_output_entry_for_test(&state, "a2");
        pump_events(6);
        let card = brightness_card(&state).expect("a2 brightness slot");
        assert!(
            card.has_css_class("quick-card-placeholder"),
            "a2 entry must not render a1's brightness projection"
        );
        let texts = label_texts(&card);
        assert!(
            texts.iter().any(|text| text.contains("亮度映射未核实")),
            "a2 entry states why brightness has no verified mapping: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains("55")),
            "a2 entry must not display a1's demo brightness value: {texts:?}"
        );
        assert!(
            find_focusable(&card, "focus:quick-brightness-adjust").is_none(),
            "a2 entry offers no adjustment for a1's projection"
        );
        assert!(
            brightness_submits(&state).is_empty(),
            "a2 entry with a1's projection must not submit anything"
        );

        open_quick_from_output_entry_for_test(&state, "a1");
        pump_events(6);
        let entry = open_brightness_detail(&state, "a1 own projection detail");
        assert_eq!(entry.text().as_str(), "55");
        entry.set_text("70");
        entry.emit_by_name::<()>("activate", &[]);
        let a2_page = surface_page(&state, "a2");
        find_focusable(a2_page.upcast_ref(), "focus:panel-quick")
            .expect("a2 quick entry")
            .downcast::<gtk4::Button>()
            .expect("a2 quick button")
            .emit_clicked();
        assert_eq!(
            state.borrow().active_quick_output.as_deref(),
            Some("a2"),
            "the presented output switches before the queued draft is polled"
        );
        assert!(
            controls::poll(&state),
            "the queued a1 draft reaches the controls boundary"
        );
        assert!(
            brightness_submits(&state).is_empty(),
            "a local a1 draft must not submit once a2 is presented"
        );
        assert_eq!(
            state.borrow().local_error.as_deref(),
            Some("亮度投影不属于当前输出")
        );
        pump_events(10);
        assert!(
            state.borrow().brightness_editing.is_none(),
            "switching outputs closes the a1 brightness detail"
        );
        let card = brightness_card(&state).expect("a2 brightness slot after switch");
        assert!(card.has_css_class("quick-card-placeholder"));
        assert!(
            !label_texts(&card)
                .iter()
                .any(|text| text.contains("55") || text.contains("70")),
            "the switched entry shows neither the old nor the drafted value"
        );
        assert!(find_focusable(&card, "focus:quick-brightness-adjust").is_none());

        // Only the verified a2 projection enables adjustment, and the actual
        // value remains 40% until a matching terminal readback arrives.
        set_brightness_projection(&state, Some(writable_brightness_view("a2", 40, 4)));
        refresh_and_allocate(&state);
        let card = brightness_card(&state).expect("a2 writable brightness card");
        assert!(!card.has_css_class("quick-card-placeholder"));
        let texts = label_texts(&card);
        assert!(
            texts.iter().any(|text| text == "40%"),
            "a2's own projection displays its actual value: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "55%"),
            "a1's value stays out of a2's card: {texts:?}"
        );
        assert!(
            find_focusable(&card, "focus:quick-brightness-adjust").is_some(),
            "a2's writable projection exposes adjustment"
        );
        let entry = open_brightness_detail(&state, "a2 writable projection detail");
        assert_eq!(entry.text().as_str(), "40");
        assert_eq!(readback_text(&state).as_deref(), Some("40%"));
        entry.set_text("70");
        entry.emit_by_name::<()>("activate", &[]);
        assert!(
            controls::poll(&state),
            "the a2 field edit reaches the controller"
        );
        refresh_and_allocate(&state);
        assert_eq!(
            brightness_submits(&state),
            vec![(OutputId::from("a2"), 70, 4)],
            "only a2's own field submits an a2 request"
        );
        assert_eq!(
            readback_text(&state).as_deref(),
            Some("请求 70%，实际 40%"),
            "the displayed actual value stays 40% before a matching readback"
        );
        let mut confirmed = writable_brightness_view("a2", 70, 5);
        confirmed.terminal_revision = Some(5);
        set_brightness_projection(&state, Some(confirmed));
        refresh_and_allocate(&state);
        assert_eq!(readback_text(&state).as_deref(), Some("70%"));
        assert_eq!(notice_text(&state).as_deref(), Some("已调整到 70%"));
        state.borrow().window.destroy();
        pump_events(1);

        // Another output's terminal readback, an old revision and a newer
        // revision without a terminal marker must not settle a1's request.
        let state = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        set_brightness_projection(&state, Some(writable_brightness_view("a1", 55, 3)));
        open_quick_from_output_entry_for_test(&state, "a1");
        pump_events(6);
        let entry = open_brightness_detail(&state, "a1 pending readback detail");
        entry.set_text("70");
        entry.emit_by_name::<()>("activate", &[]);
        assert!(controls::poll(&state));
        refresh_and_allocate(&state);
        assert_eq!(
            brightness_submits(&state),
            vec![(OutputId::from("a1"), 70, 3)]
        );
        assert_eq!(readback_text(&state).as_deref(), Some("请求 70%，实际 55%"));

        let mut other = writable_brightness_view("a2", 70, 9);
        other.terminal_revision = Some(9);
        set_brightness_projection(&state, Some(other));
        assert!(
            state
                .borrow()
                .controller
                .brightness_state()
                .pending
                .is_some(),
            "another output's readback must not settle the pending request"
        );
        assert!(state
            .borrow()
            .controller
            .brightness_state()
            .notice
            .is_none());
        refresh_and_allocate(&state);
        assert!(
            state.borrow().brightness_editing.is_none(),
            "an a2 readback while a1 is presented closes the a1 detail"
        );
        assert_ne!(
            notice_text(&state).as_deref(),
            Some("已调整到 70%"),
            "another output's receipt must not report success"
        );

        set_brightness_projection(&state, Some(writable_brightness_view("a1", 55, 3)));
        assert!(state
            .borrow()
            .controller
            .brightness_state()
            .pending
            .is_some());
        assert!(state
            .borrow()
            .controller
            .brightness_state()
            .notice
            .is_none());

        set_brightness_projection(&state, Some(writable_brightness_view("a1", 70, 4)));
        assert!(state
            .borrow()
            .controller
            .brightness_state()
            .pending
            .is_some());
        assert!(state
            .borrow()
            .controller
            .brightness_state()
            .notice
            .is_none());

        let mut confirmed = writable_brightness_view("a1", 70, 5);
        confirmed.terminal_revision = Some(5);
        set_brightness_projection(&state, Some(confirmed));
        {
            let app = state.borrow();
            let brightness_state = app.controller.brightness_state();
            assert!(brightness_state.pending.is_none());
            assert_eq!(brightness_state.notice.as_deref(), Some("已调整到 70%"));
            assert!(brightness_state.error.is_none());
        }
        refresh_and_allocate(&state);
        let entry = open_brightness_detail(&state, "confirmed a1 readback detail");
        assert_eq!(entry.text().as_str(), "70");
        assert_eq!(readback_text(&state).as_deref(), Some("70%"));
        assert_eq!(notice_text(&state).as_deref(), Some("已调整到 70%"));
        state.borrow().window.destroy();
        pump_events(1);

        // Formal Ready starts without the demo brightness value at all.
        let missing = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        open_quick_from_output_entry_for_test(&missing, "a1");
        pump_events(6);
        let card = brightness_card(&missing).expect("missing brightness slot");
        assert!(card.has_css_class("quick-card-placeholder"));
        let texts = label_texts(&card);
        assert!(
            texts.iter().any(|text| text.contains("亮度投影不可用")),
            "formal Ready states the missing projection: {texts:?}"
        );
        assert!(!texts.iter().any(|text| text.contains("55")));
        assert!(find_focusable(&card, "focus:quick-brightness-adjust").is_none());
        missing.borrow().window.destroy();
        pump_events(1);

        // Without read permission no numeric value is shown and no adjustment
        // action appears.
        let no_read = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        set_brightness_projection(
            &no_read,
            Some(brightness_view_for_test(
                "a1",
                55,
                BrightnessWrite::Writable {
                    min: 10,
                    max: 100,
                    step: 5,
                },
                false,
                false,
                3,
                None,
            )),
        );
        open_quick_from_output_entry_for_test(&no_read, "a1");
        pump_events(6);
        let card = brightness_card(&no_read).expect("unreadable brightness card");
        let texts = label_texts(&card);
        assert!(
            texts.iter().any(|text| text == "无读取权限"),
            "an unverifiable read stays explicit: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text.contains("55")),
            "no verifiable read value means no number: {texts:?}"
        );
        assert!(
            find_focusable(&card, "focus:quick-brightness-adjust").is_none(),
            "missing read permission offers no adjust action"
        );
        assert!(brightness_submits(&no_read).is_empty());
        no_read.borrow().window.destroy();
        pump_events(1);

        // Read-only keeps the verifiable read value and the write reason.
        let read_only = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        set_brightness_projection(
            &read_only,
            Some(brightness_view_for_test(
                "a1",
                55,
                BrightnessWrite::ReadOnly,
                true,
                false,
                3,
                None,
            )),
        );
        open_quick_from_output_entry_for_test(&read_only, "a1");
        pump_events(6);
        let card = brightness_card(&read_only).expect("read-only brightness card");
        assert!(!card.has_css_class("quick-card-placeholder"));
        assert!(find_focusable(&card, "focus:quick-brightness-adjust").is_none());
        let texts = label_texts(&card);
        assert!(texts.iter().any(|text| text == "55%"));
        assert!(texts
            .iter()
            .any(|text| text.contains("当前登录仅有亮度读取权限")));
        assert!(brightness_submits(&read_only).is_empty());
        read_only.borrow().window.destroy();
        pump_events(1);

        // Offline with a verifiable read marks the value as the last observation.
        let offline = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        set_brightness_projection(
            &offline,
            Some(brightness_view_for_test(
                "a1",
                55,
                BrightnessWrite::Writable {
                    min: 10,
                    max: 100,
                    step: 5,
                },
                true,
                true,
                3,
                None,
            )),
        );
        open_quick_from_output_entry_for_test(&offline, "a1");
        pump_events(6);
        let card = brightness_card(&offline).expect("offline brightness card");
        let texts = label_texts(&card);
        assert!(texts.iter().any(|text| text == "上次观测"));
        assert!(texts.iter().any(|text| text == "55%"));
        assert!(texts
            .iter()
            .any(|text| text.contains("输出离线，当前为上次观测")));
        assert!(find_focusable(&card, "focus:quick-brightness-adjust").is_none());
        offline.borrow().window.destroy();
        pump_events(1);

        // Real keys at both compact heights: navigate to the brightness card,
        // open its detail, Tab to the field and submit, then collapse and
        // verify the same viewport geometry and focus return.
        for (width, height, columns, expected_upper) in
            [(376, 512, 1usize, 616.0), (384, 512, 2usize, 488.0)]
        {
            let context = format!("brightness real-key geometry {width}x{height}");
            let state =
                build_state_with_options(application, Scenario::Ready, width, height, false);
            set_brightness_projection(&state, Some(writable_brightness_view("a2", 55, 3)));
            open_quick_from_output_entry_for_test(&state, "a2");
            pump_events(6);
            let xid = prepare_real_key_window(&state, &context);
            let steps = arrow_focus_to(&state, &xid, "focus:quick-brightness-adjust", &context);
            assert!(
                steps > 0,
                "{context}: real Right must navigate to the brightness adjust action"
            );
            pump_events(8);
            let root = state.borrow().root.clone();
            let quick_scroll = widget_named(root.upcast_ref(), "quick-scroll")
                .expect("quick-scroll")
                .downcast::<gtk4::ScrolledWindow>()
                .expect("quick-scroll window");
            let adjustment = quick_scroll.vadjustment();
            assert_eq!(
                (
                    adjustment.upper().round() as i32,
                    adjustment.page_size().round() as i32
                ),
                (expected_upper as i32, 488),
                "{context}: root scroll bounds"
            );
            let outer_view = (
                0.0,
                0.0,
                f64::from(quick_scroll.width()),
                f64::from(quick_scroll.height()),
            );
            let card_before = brightness_card(&state).expect("brightness card before detail");
            let card_bounds_before = bounds_in(&card_before, quick_scroll.upcast_ref());
            let before_offset = quick_scroll.vadjustment().value();
            assert_inside(
                card_bounds_before,
                outer_view,
                &format!("{context}: focused brightness card inside quick-scroll"),
            );

            send_real_key(&xid, "space", &context);
            pump_until(
                Duration::from_secs(2),
                || {
                    let root = state.borrow().root.clone();
                    state.borrow().brightness_editing.as_deref() == Some("a2")
                        && widget_named(root.upcast_ref(), "quick-brightness-detail").is_some()
                },
                &format!("{context}: real Space opens the brightness detail"),
            );
            let tabs = tab_focus_to(
                &state,
                &xid,
                "focus:action:brightness",
                &format!("{context}: Tab reaches the brightness field"),
            );
            assert!(
                tabs > 0,
                "{context}: real Tab must move focus into the expanded field"
            );
            pump_events(8);
            let root = state.borrow().root.clone();
            assert_eq!(
                focused_key(root.upcast_ref()).as_deref(),
                Some("focus:action:brightness"),
                "{context}: the expanded field owns keyboard focus"
            );
            let entry_widget = find_focusable(root.upcast_ref(), "focus:action:brightness")
                .expect("focused brightness field");
            let detail_scroll = widget_named(root.upcast_ref(), "quick-brightness-detail-scroll")
                .expect("brightness detail scroller")
                .downcast::<gtk4::ScrolledWindow>()
                .expect("detail scroller window");
            let quick_scroll = widget_named(root.upcast_ref(), "quick-scroll")
                .expect("quick-scroll after detail open")
                .downcast::<gtk4::ScrolledWindow>()
                .expect("quick-scroll window after detail open");
            let outer_view = (
                0.0,
                0.0,
                f64::from(quick_scroll.width()),
                f64::from(quick_scroll.height()),
            );
            let entry_in_outer = bounds_in(&entry_widget, quick_scroll.upcast_ref());
            assert_inside(
                entry_in_outer,
                outer_view,
                &format!("{context}: focused field rectangle inside quick-scroll viewport"),
            );
            let entry_in_detail = bounds_in(&entry_widget, detail_scroll.upcast_ref());
            assert_inside(
                entry_in_detail,
                (
                    0.0,
                    0.0,
                    f64::from(detail_scroll.width()),
                    f64::from(detail_scroll.height()),
                ),
                &format!("{context}: focused field rectangle inside detail viewport"),
            );

            let entry = entry_widget
                .downcast::<gtk4::Entry>()
                .expect("brightness field entry");
            assert_eq!(entry.text().as_str(), "55");
            entry.set_text("70");
            send_real_key(&xid, "Return", &context);
            pump_events(4);
            assert!(
                controls::poll(&state),
                "{context}: real Return submits the focused brightness field"
            );
            refresh_and_allocate(&state);
            assert_eq!(
                brightness_submits(&state),
                vec![(OutputId::from("a2"), 70, 3)],
                "{context}: the focused field submits only the presented output"
            );
            assert_eq!(
                readback_text(&state).as_deref(),
                Some("请求 70%，实际 55%"),
                "{context}: actual value remains 55% before matching readback"
            );

            let done_tabs = tab_focus_to(
                &state,
                &xid,
                "focus:quick-brightness-done",
                &format!("{context}: Tab reaches the collapse action"),
            );
            assert!(done_tabs > 0, "{context}: real Tab reaches Done");
            send_real_key(&xid, "space", &context);
            pump_until(
                Duration::from_secs(2),
                || {
                    let root = state.borrow().root.clone();
                    state.borrow().brightness_editing.is_none()
                        && widget_named(root.upcast_ref(), "quick-brightness-detail").is_none()
                },
                &format!("{context}: real Space collapses the brightness detail"),
            );
            pump_until(
                Duration::from_secs(2),
                || {
                    let root = state.borrow().root.clone();
                    widget_named(root.upcast_ref(), "quick-scroll").is_some_and(|widget| {
                        widget
                            .downcast::<gtk4::ScrolledWindow>()
                            .is_ok_and(|scroller| {
                                (scroller.vadjustment().value() - before_offset).abs() < 0.5
                            })
                    })
                },
                &format!("{context}: collapsing restores the quick-scroll offset"),
            );
            pump_events(8);
            let root = state.borrow().root.clone();
            assert_eq!(
                focused_key(root.upcast_ref()).as_deref(),
                Some("focus:quick-brightness-adjust"),
                "{context}: collapsing returns focus to the brightness adjust action"
            );
            let surface = widget_named(root.upcast_ref(), "quick-overlay-surface")
                .expect("full-frame quick overlay surface");
            let cards = widgets_with_class(&surface, "quick-card");
            burn_six_card_assertions(&surface, &cards);
            let mut columns_seen = std::collections::BTreeSet::new();
            let mut rows_seen = std::collections::BTreeSet::new();
            for card in &cards {
                let bounds = bounds_in(card, root.upcast_ref());
                columns_seen.insert(bounds.0.round() as i64);
                rows_seen.insert(bounds.1.round() as i64);
            }
            assert_eq!(columns_seen.len(), columns, "{context}: card column count");
            assert_eq!(rows_seen.len(), 6 / columns, "{context}: card row count");
            let quick_scroll = widget_named(root.upcast_ref(), "quick-scroll")
                .expect("quick-scroll after collapse")
                .downcast::<gtk4::ScrolledWindow>()
                .expect("quick-scroll window after collapse");
            let adjustment = quick_scroll.vadjustment();
            let max_scroll = (adjustment.upper() - adjustment.page_size()).max(0.0);
            assert!(
                (adjustment.upper() - expected_upper).abs() < 1.0,
                "{context}: scroll upper bound after collapse"
            );
            assert_eq!(
                max_scroll.round() as i32,
                if columns == 1 { 128 } else { 0 },
                "{context}: scroll limit after collapse"
            );
            let outer_view = (
                0.0,
                0.0,
                f64::from(quick_scroll.width()),
                f64::from(quick_scroll.height()),
            );
            let card_after = brightness_card(&state).expect("brightness card after collapse");
            let card_bounds_after = bounds_in(&card_after, quick_scroll.upcast_ref());
            assert_inside(
                card_bounds_after,
                outer_view,
                &format!("{context}: collapsed brightness card stays in the same viewport"),
            );
            assert!(
                (card_bounds_after.0 - card_bounds_before.0).abs() < 1.0
                    && (card_bounds_after.1 - card_bounds_before.1).abs() < 1.0
                    && (card_bounds_after.2 - card_bounds_before.2).abs() < 1.0
                    && (card_bounds_after.3 - card_bounds_before.3).abs() < 1.0,
                "{context}: card rectangle before {card_bounds_before:?} and after {card_bounds_after:?} collapse"
            );
            if columns == 1 {
                assert!(
                    (card_bounds_after.2 - 240.0).abs() < 1.0
                        && (card_bounds_after.3 - 96.0).abs() < 1.0,
                    "{context}: 376 card keeps its 240×96 rectangle: {card_bounds_after:?}"
                );
            } else {
                let row_height = (512.0 - 24.0 - 16.0) / 3.0;
                assert!(
                    (card_bounds_after.2 - 176.0).abs() < 1.0
                        && (card_bounds_after.3 - row_height).abs() < 1.0,
                    "{context}: 384 card keeps its 176×{row_height} rectangle: {card_bounds_after:?}"
                );
            }
            state.borrow().window.destroy();
            pump_events(1);
        }
    }

    fn playground_round_trip_checks(application: &Application) {
        let state = build_state_for_test(application, Scenario::Ready);
        {
            let mut app = state.borrow_mut();
            assert!(app.controller.open_session_menu(FocusSource::PanelLaunch));
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let open_editor = find_focusable(root.upcast_ref(), "focus:session-open-layout-editor")
            .expect("session menu exposes the formal editor entry");
        open_editor
            .downcast::<gtk4::Button>()
            .expect("editor entry button")
            .emit_clicked();
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        assert!(
            widget_named(root.upcast_ref(), "shell2-settings-editor").is_some(),
            "formal editor opens from the session menu"
        );
        assert!(widget_named(root.upcast_ref(), "shell2-playground").is_none());
        let (working_before, saved_before) = {
            let app = state.borrow();
            let shell2 = app.shell2.as_ref().expect("shell2 state");
            (
                shell2.editor.working().clone(),
                shell2.saved_profile.clone(),
            )
        };
        let taskbar_before = state
            .borrow()
            .assembly
            .as_ref()
            .expect("formal assembly")
            .taskbar()
            .clone();
        let open_playground = find_focusable(root.upcast_ref(), "focus:editor-open-playground")
            .expect("editor opens the Playground");
        open_playground
            .downcast::<gtk4::Button>()
            .expect("playground entry button")
            .emit_clicked();
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        assert!(
            widget_named(root.upcast_ref(), "shell2-playground").is_some(),
            "formal entry opens the Playground from the editor"
        );
        assert!(
            widget_named(root.upcast_ref(), "shell2-settings-editor").is_none(),
            "the Playground replaces the editor surface"
        );
        assert!(
            state
                .borrow()
                .shell2
                .as_ref()
                .expect("shell2")
                .playground_visible
        );
        let tools =
            widget_named(root.upcast_ref(), "playground-tools").expect("playground session facts");
        let facts = label_texts(&tools).join("\n");
        assert!(
            facts.contains(&format!("布局 {}", working_before.layout_id)),
            "playground renders the session layout: {facts}"
        );
        assert!(facts.contains("视口 1920×1080"), "{facts}");
        assert!(
            facts.contains("普通") && facts.contains("DP-1 100%"),
            "{facts}"
        );
        assert!(facts.contains("模拟回执 0 条 · 热重载 0 次"), "{facts}");
        let preview_before =
            widget_named(root.upcast_ref(), "playground-preview").expect("playground preview");
        let canvas_before = widget_named(&preview_before, "playground-preview-canvas")
            .expect("playground preview canvas");
        assert_eq!(
            canvas_before
                .clone()
                .downcast::<GtkBox>()
                .expect("preview canvas box")
                .orientation(),
            Orientation::Horizontal,
            "initial Playground preview uses horizontal layout"
        );
        assert_eq!(
            widgets_with_class(&preview_before, "playground-output").len(),
            1,
            "initial Playground preview renders one output"
        );
        assert!(
            widget_named(&preview_before, "playground-preview-output:DP-1").is_some(),
            "initial Playground preview renders DP-1"
        );
        let sim_window_before = widget_named(&preview_before, "playground-preview-window:DP-1")
            .expect("initial simulated window");
        let initial_frame = widget_named(&preview_before, "playground-preview-output:DP-1")
            .expect("initial preview frame");
        let initial_frame_bounds = bounds_in(&initial_frame, root.upcast_ref());
        assert!(
            sim_window_before.margin_start() > 0 && sim_window_before.margin_end() > 0,
            "normal simulated window keeps margin around its frame"
        );
        assert!(
            widget_named(&preview_before, "playground-preview-taskbar:DP-1").is_some(),
            "normal simulated window shows the simulated taskbar"
        );
        assert!(
            !canvas_before.has_css_class("playground-theme-light"),
            "initial Playground preview keeps the layout's own theme class"
        );
        let mut horizontal_dp_bounds = None;
        let mut normal_dp_window_bounds = None;
        let mut maximized_dp_window_bounds = None;
        for action in [
            "receipt",
            "reload",
            "outputs",
            "theme",
            "maximized",
            "vertical",
        ] {
            let root = state.borrow().root.clone();
            let control = find_focusable(root.upcast_ref(), &format!("focus:playground-{action}"))
                .unwrap_or_else(|| panic!("playground action {action}"));
            control
                .downcast::<gtk4::Button>()
                .expect("playground action button")
                .emit_clicked();
            refresh_and_allocate(&state);
            let root = state.borrow().root.clone();
            let preview =
                widget_named(root.upcast_ref(), "playground-preview").expect("live preview");
            match action {
                "outputs" => {
                    let hdmi = widget_named(&preview, "playground-preview-output:HDMI-A-1")
                        .expect("dual-output HDMI frame");
                    let dp = widget_named(&preview, "playground-preview-output:DP-1")
                        .expect("dual-output DP frame");
                    let hdmi_bounds = bounds_in(&hdmi, root.upcast_ref());
                    let dp_bounds = bounds_in(&dp, root.upcast_ref());
                    assert!(
                        (hdmi_bounds.1 - dp_bounds.1).abs() < 0.05
                            && dp_bounds.0 > hdmi_bounds.0 + 0.05,
                        "horizontal dual-output simulation must place DP-1 right of HDMI-A-1: {hdmi_bounds:?} {dp_bounds:?}"
                    );
                    horizontal_dp_bounds = Some(dp_bounds);
                    let dp_window = widget_named(&dp, "playground-preview-window:DP-1")
                        .expect("normal simulated window after outputs");
                    normal_dp_window_bounds = Some(bounds_in(&dp_window, root.upcast_ref()));
                }
                "maximized" => {
                    let dp = widget_named(&preview, "playground-preview-output:DP-1")
                        .expect("maximized DP frame");
                    let dp_window = widget_named(&dp, "playground-preview-window:DP-1")
                        .expect("maximized simulated window");
                    let frame_bounds = bounds_in(&dp, root.upcast_ref());
                    let window_bounds = bounds_in(&dp_window, root.upcast_ref());
                    assert!(
                        window_bounds.0 >= frame_bounds.0 - 0.05
                            && window_bounds.1 >= frame_bounds.1 - 0.05
                            && window_bounds.0 + window_bounds.2
                                <= frame_bounds.0 + frame_bounds.2 + 0.05
                            && window_bounds.1 + window_bounds.3
                                <= frame_bounds.1 + frame_bounds.3 + 0.05,
                        "maximized simulated window stays inside its output frame: {window_bounds:?} in {frame_bounds:?}"
                    );
                    maximized_dp_window_bounds = Some(window_bounds);
                }
                "vertical" => {
                    let hdmi = widget_named(&preview, "playground-preview-output:HDMI-A-1")
                        .expect("vertical HDMI frame");
                    let dp = widget_named(&preview, "playground-preview-output:DP-1")
                        .expect("vertical DP frame");
                    assert!(
                        bounds_in(&dp, root.upcast_ref()).1
                            > bounds_in(&hdmi, root.upcast_ref()).1 + 0.05,
                        "vertical simulation stacks DP-1 below HDMI-A-1"
                    );
                }
                _ => {}
            }
        }
        let root = state.borrow().root.clone();
        let preview_after =
            widget_named(root.upcast_ref(), "playground-preview").expect("updated preview");
        let canvas_after = widget_named(&preview_after, "playground-preview-canvas")
            .expect("updated preview canvas");
        assert_eq!(
            canvas_after
                .clone()
                .downcast::<GtkBox>()
                .expect("updated canvas box")
                .orientation(),
            Orientation::Vertical,
            "vertical simulation switches preview canvas orientation"
        );
        assert!(
            canvas_after.has_css_class("playground-theme-light"),
            "theme simulation updates preview canvas theme class"
        );
        assert_eq!(
            widgets_with_class(&preview_after, "playground-output").len(),
            2,
            "dual-output simulation renders two preview outputs"
        );
        let hdmi_frame = widget_named(&preview_after, "playground-preview-output:HDMI-A-1")
            .expect("HDMI-A-1 preview output");
        let dp_frame = widget_named(&preview_after, "playground-preview-output:DP-1")
            .expect("DP-1 preview output");
        let horizontal_bounds =
            horizontal_dp_bounds.expect("outputs simulation captured horizontal frame bounds");
        let vertical_bounds = bounds_in(&dp_frame, root.upcast_ref());
        assert_ne!(
            vertical_bounds, horizontal_bounds,
            "orientation simulation must change the preview frame rectangle"
        );
        assert_ne!(
            vertical_bounds, initial_frame_bounds,
            "simulated inputs must change the preview rectangle from the initial single frame"
        );
        assert!(
            bounds_in(&dp_frame, root.upcast_ref()).1 > bounds_in(&hdmi_frame, root.upcast_ref()).1,
            "vertical dual-output simulation stacks DP-1 below HDMI-A-1"
        );
        let max_window = widget_named(&preview_after, "playground-preview-window:DP-1")
            .expect("maximized simulated window");
        assert_ne!(
            maximized_dp_window_bounds.expect("maximized window bounds captured"),
            normal_dp_window_bounds.expect("normal dual-output window bounds captured"),
            "window-state simulation must change the simulated window rectangle"
        );
        assert_eq!(
            (max_window.margin_start(), max_window.margin_end()),
            (0, 0),
            "maximized simulation snaps the preview window flush to the output frame"
        );
        let max_bar = widget_named(&preview_after, "playground-preview-taskbar:DP-1")
            .expect("maximized simulation keeps the edge-snapped taskbar");
        assert_eq!(max_bar.halign(), Align::Fill);
        let fullscreen = find_focusable(root.upcast_ref(), "focus:playground-fullscreen")
            .expect("fullscreen simulation action");
        fullscreen
            .downcast::<gtk4::Button>()
            .expect("fullscreen button")
            .emit_clicked();
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let preview_full =
            widget_named(root.upcast_ref(), "playground-preview").expect("fullscreen preview");
        assert!(
            widget_named(&preview_full, "playground-preview-taskbar:DP-1").is_none(),
            "fullscreen simulation removes the taskbar from the preview"
        );
        let max_again = find_focusable(root.upcast_ref(), "focus:playground-maximized")
            .expect("maximized simulation action");
        max_again
            .downcast::<gtk4::Button>()
            .expect("maximized button")
            .emit_clicked();
        refresh_and_allocate(&state);
        {
            let mut app = state.borrow_mut();
            app.shell2
                .as_mut()
                .expect("shell2")
                .playground
                .as_mut()
                .expect("playground session")
                .diagnostics
                .push("模拟诊断：预览只读".to_string());
        }
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        let diagnostics = widget_named(root.upcast_ref(), "playground-diagnostics")
            .expect("playground diagnostics block");
        assert!(
            label_texts(&diagnostics)
                .iter()
                .any(|text| text.contains("模拟诊断：预览只读")),
            "playground renders its own diagnostics: {:?}",
            label_texts(&diagnostics)
        );
        let facts = label_texts(
            &widget_named(root.upcast_ref(), "playground-tools").expect("playground tools"),
        )
        .join("\n");
        assert!(
            facts.contains("纵向") && facts.contains("800×560"),
            "{facts}"
        );
        assert!(facts.contains("最大化"), "{facts}");
        assert!(facts.contains("HDMI-A-1 100% / DP-1 150%"), "{facts}");
        assert!(facts.contains("模拟回执 1 条 · 热重载 1 次"), "{facts}");
        {
            let app = state.borrow();
            let shell2 = app.shell2.as_ref().expect("shell2");
            let playground = shell2.playground.as_ref().expect("playground session");
            assert_eq!(playground.simulated_receipts.len(), 1);
            assert_eq!(playground.hot_reload_count, 1);
            assert_eq!(
                shell2.editor.working(),
                &working_before,
                "playground actions never write the editor layout"
            );
            assert_eq!(
                shell2.saved_profile, saved_before,
                "playground actions never write the saved profile"
            );
        }
        let close = find_focusable(root.upcast_ref(), "focus:playground-close")
            .expect("playground close control");
        close
            .downcast::<gtk4::Button>()
            .expect("close button")
            .emit_clicked();
        refresh_and_allocate(&state);
        let root = state.borrow().root.clone();
        assert!(
            widget_named(root.upcast_ref(), "shell2-playground").is_none(),
            "closing the Playground returns to the editor"
        );
        assert!(
            widget_named(root.upcast_ref(), "shell2-settings-editor").is_some(),
            "the editor is visible after closing the Playground"
        );
        {
            let app = state.borrow();
            let shell2 = app.shell2.as_ref().expect("shell2");
            assert!(!shell2.playground_visible);
            assert!(shell2.playground.is_none());
            assert!(
                shell2
                    .status
                    .as_deref()
                    .is_some_and(|status| status.contains("丢弃")),
                "closing drops the temporary playground state: {:?}",
                shell2.status
            );
            assert_eq!(shell2.editor.working(), &working_before);
            assert_eq!(shell2.saved_profile, saved_before);
        }
        assert_eq!(
            state
                .borrow()
                .assembly
                .as_ref()
                .expect("formal assembly")
                .taskbar(),
            &taskbar_before,
            "closing Playground must not write the assembled taskbar"
        );
        let reopen = find_focusable(root.upcast_ref(), "focus:editor-open-playground")
            .expect("editor still opens the Playground");
        reopen
            .downcast::<gtk4::Button>()
            .expect("reopen button")
            .emit_clicked();
        refresh_and_allocate(&state);
        {
            let app = state.borrow();
            let playground = app
                .shell2
                .as_ref()
                .expect("shell2")
                .playground
                .as_ref()
                .expect("reopened playground");
            assert_eq!(playground.simulated_receipts.len(), 0);
            assert_eq!(playground.hot_reload_count, 0);
            assert_eq!(playground.preview_layout(), &working_before);
        }
        state.borrow().window.destroy();
        pump_events(1);
    }

    fn open_editor_for_test(state: &Rc<RefCell<AppState>>) {
        state
            .borrow_mut()
            .shell2
            .as_mut()
            .expect("shell2")
            .editor_visible = true;
        refresh_and_allocate(state);
    }

    fn open_playground_for_test(state: &Rc<RefCell<AppState>>) {
        {
            let mut app = state.borrow_mut();
            let shell2 = app.shell2.as_mut().expect("shell2");
            let session = shell2.editor.open_playground();
            shell2.playground = Some(session);
            shell2.playground_visible = true;
        }
        refresh_and_allocate(state);
    }

    fn editor_playground_breakpoint_checks(application: &Application) {
        // Editor recommended frame: 240 px text rail, side-by-side panes.
        let state = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        open_editor_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "editor-nav-rail").expect("editor rail");
        assert_bounds(
            &rail,
            root.upcast_ref(),
            "1280 editor rail",
            (0.0, 0.0, 240.0, 800.0),
        );
        let panes = widget_named(root.upcast_ref(), "editor-panes").expect("editor panes");
        assert_eq!(
            panes
                .downcast_ref::<GtkBox>()
                .expect("panes box")
                .orientation(),
            Orientation::Horizontal
        );
        assert!(widget_named(root.upcast_ref(), "editor-content-scroll").is_none());
        assert!(
            label_texts(&rail).iter().any(|text| text == "布局"),
            "wide rail shows labels: {:?}",
            label_texts(&rail)
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 1112×720: the 1120 width breakpoint collapses the rail to 64 px
        // icons while the 720 height breakpoint keeps panes side by side.
        let state = build_state_with_options(application, Scenario::Ready, 1112, 720, false);
        open_editor_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "editor-nav-rail").expect("1112 rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!(
            (rail_bounds.2 - 64.0).abs() < 0.05,
            "1112 editor rail collapses to 64 px: {rail_bounds:?}"
        );
        let panes = widget_named(root.upcast_ref(), "editor-panes").expect("1112 panes");
        assert_eq!(
            panes
                .downcast_ref::<GtkBox>()
                .expect("panes box")
                .orientation(),
            Orientation::Horizontal
        );
        assert!(
            !label_texts(&rail).iter().any(|text| text == "布局"),
            "icon rail hides text: {:?}",
            label_texts(&rail)
        );
        assert!(widget_named(root.upcast_ref(), "editor-content-scroll").is_none());
        state.borrow().window.destroy();
        pump_events(1);

        // 1120×712: the rail expands back to 240 px with text, while the
        // 720 height breakpoint stacks the panes inside a scrollable body.
        let state = build_state_with_options(application, Scenario::Ready, 1120, 712, false);
        open_editor_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "editor-nav-rail").expect("1120 rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!(
            (rail_bounds.2 - 240.0).abs() < 0.05,
            "1120 editor rail expands to 240 px: {rail_bounds:?}"
        );
        assert!(label_texts(&rail).iter().any(|text| text == "布局"));
        let panes = widget_named(root.upcast_ref(), "editor-panes").expect("1120 panes");
        assert_eq!(
            panes
                .downcast_ref::<GtkBox>()
                .expect("panes box")
                .orientation(),
            Orientation::Vertical
        );
        let scroller = widget_named(root.upcast_ref(), "editor-content-scroll")
            .expect("stacked editor body scrolls");
        assert!(is_descendant_of(&panes, &scroller));
        let preview = widget_named(root.upcast_ref(), "editor-preview").expect("editor preview");
        let properties =
            widget_named(root.upcast_ref(), "editor-properties").expect("editor properties");
        assert!(
            bounds_in(&properties, root.upcast_ref()).1 > bounds_in(&preview, root.upcast_ref()).1,
            "stacked panes place properties below the preview"
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 960×640 (the minimum editor frame): 64 px rail, stacked panes and
        // the scrollable body all remain reachable.
        let state = build_state_with_options(application, Scenario::Ready, 960, 640, false);
        open_editor_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "editor-nav-rail").expect("960 rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!((rail_bounds.2 - 64.0).abs() < 0.05);
        let panes = widget_named(root.upcast_ref(), "editor-panes").expect("960 panes");
        assert_eq!(
            panes
                .downcast_ref::<GtkBox>()
                .expect("panes box")
                .orientation(),
            Orientation::Vertical
        );
        assert!(widget_named(root.upcast_ref(), "editor-content-scroll").is_some());
        state.borrow().window.destroy();
        pump_events(1);

        // Playground recommended frame: 240 px control rail, tools and
        // preview on the same screen, no tool scroll.
        let state = build_state_with_options(application, Scenario::Ready, 1120, 720, false);
        open_playground_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "playground-nav-rail").expect("playground rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!(
            (rail_bounds.2 - 240.0).abs() < 0.05,
            "1120 playground rail is 240 px: {rail_bounds:?}"
        );
        assert!(
            widget_named(root.upcast_ref(), "playground-tools-scroll").is_none(),
            "720 height keeps tools and preview on the same screen"
        );
        let tools = widget_named(root.upcast_ref(), "playground-tools").expect("playground tools");
        let preview =
            widget_named(root.upcast_ref(), "playground-preview").expect("playground preview");
        let tools_bounds = bounds_in(&tools, root.upcast_ref());
        let preview_bounds = bounds_in(&preview, root.upcast_ref());
        assert!(
            (tools_bounds.1 - preview_bounds.1).abs() < 0.05
                && preview_bounds.0 >= tools_bounds.0 + tools_bounds.2,
            "tools and preview share the row: {tools_bounds:?} / {preview_bounds:?}"
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 960×632: below the 640 height breakpoint the tool column scrolls
        // and the preview moves below it.
        let state = build_state_with_options(application, Scenario::Ready, 960, 632, false);
        open_playground_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "playground-nav-rail").expect("960 rail");
        assert!(
            (bounds_in(&rail, root.upcast_ref()).2 - 240.0).abs() < 0.05,
            "960 playground rail stays expanded"
        );
        let tools_scroll = widget_named(root.upcast_ref(), "playground-tools-scroll")
            .expect("short playground scrolls the tool column")
            .downcast::<gtk4::ScrolledWindow>()
            .expect("tools scroll window");
        let tools = widget_named(root.upcast_ref(), "playground-tools").expect("tools");
        let preview = widget_named(root.upcast_ref(), "playground-preview").expect("preview");
        assert!(
            bounds_in(&preview, root.upcast_ref()).1 > bounds_in(&tools, root.upcast_ref()).1,
            "the preview moves below the scrolling tool column"
        );
        let adjustment = tools_scroll.vadjustment();
        assert!(
            adjustment.upper() > adjustment.page_size(),
            "the tool column has content to scroll: upper={} page={}",
            adjustment.upper(),
            adjustment.page_size()
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 952×640: width below 960 collapses the rail, height at 640 keeps
        // tools and preview on the same screen.
        let state = build_state_with_options(application, Scenario::Ready, 952, 640, false);
        open_playground_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "playground-nav-rail").expect("952 rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!(
            (rail_bounds.2 - 64.0).abs() < 0.05,
            "952 playground rail collapses to 64 px: {rail_bounds:?}"
        );
        assert!(
            widget_named(root.upcast_ref(), "playground-tools-scroll").is_none(),
            "640 height keeps tools and preview on the same screen"
        );
        let tools = widget_named(root.upcast_ref(), "playground-tools").expect("tools");
        let preview = widget_named(root.upcast_ref(), "playground-preview").expect("preview");
        assert!(
            (bounds_in(&tools, root.upcast_ref()).1 - bounds_in(&preview, root.upcast_ref()).1)
                .abs()
                < 0.05,
            "tools and preview share the row at 952×640"
        );
        state.borrow().window.destroy();
        pump_events(1);

        // 800×560 (the minimum playground frame): 64 px rail plus scrolling
        // tool column.
        let state = build_state_with_options(application, Scenario::Ready, 800, 560, false);
        open_playground_for_test(&state);
        let root = state.borrow().root.clone();
        let rail = widget_named(root.upcast_ref(), "playground-nav-rail").expect("800 rail");
        let rail_bounds = bounds_in(&rail, root.upcast_ref());
        assert!((rail_bounds.2 - 64.0).abs() < 0.05);
        assert!(widget_named(root.upcast_ref(), "playground-tools-scroll").is_some());
        state.borrow().window.destroy();
        pump_events(1);

        // Live allocation resize: start at 1280×800 and shrink the window
        // without mutating startup config; both Editor and Playground must
        // cross their C-216 breakpoints from the allocated surface size.
        let resized = build_state_with_options(application, Scenario::Ready, 1280, 800, false);
        open_editor_for_test(&resized);
        let root = resized.borrow().root.clone();
        assert!(
            (bounds_in(
                &widget_named(root.upcast_ref(), "editor-nav-rail").expect("wide editor rail"),
                root.upcast_ref(),
            )
            .2 - 240.0)
                .abs()
                < 0.05
        );
        assert!(widget_named(root.upcast_ref(), "editor-content-scroll").is_none());
        {
            let window = resized.borrow().window.clone();
            window.set_size_request(1000, 680);
            window.set_default_size(1000, 680);
        }
        pump_events(15);
        refresh_and_allocate(&resized);
        assert_eq!(
            (
                resized.borrow().config.width,
                resized.borrow().config.height
            ),
            (1280, 800),
            "startup config remains unchanged across live window resize"
        );
        let allocated = resized.borrow().allocated_surface_size();
        assert!(
            allocated.width < 1120.0 && allocated.height < 720.0,
            "window actually shrank below Editor breakpoints: {allocated:?}"
        );
        let root = resized.borrow().root.clone();
        let shrunk_rail =
            widget_named(root.upcast_ref(), "editor-nav-rail").expect("resized editor rail");
        assert!(
            (bounds_in(&shrunk_rail, root.upcast_ref()).2 - 64.0).abs() < 0.05,
            "live resize collapses the editor rail to 64 px"
        );
        let shrunk_panes =
            widget_named(root.upcast_ref(), "editor-panes").expect("resized editor panes");
        assert_eq!(
            shrunk_panes
                .downcast_ref::<GtkBox>()
                .expect("panes box")
                .orientation(),
            Orientation::Vertical,
            "live resize stacks editor panes vertically"
        );
        assert!(
            widget_named(root.upcast_ref(), "editor-content-scroll").is_some(),
            "live resize adds scrolling to the stacked editor body"
        );
        open_playground_for_test(&resized);
        {
            let window = resized.borrow().window.clone();
            window.set_size_request(900, 600);
            window.set_default_size(900, 600);
        }
        pump_events(15);
        refresh_and_allocate(&resized);
        let allocated = resized.borrow().allocated_surface_size();
        assert!(
            allocated.width < 960.0 && allocated.height < 640.0,
            "window actually shrank below Playground breakpoints: {allocated:?}"
        );
        let root = resized.borrow().root.clone();
        let pg_rail =
            widget_named(root.upcast_ref(), "playground-nav-rail").expect("resized pg rail");
        assert!(
            (bounds_in(&pg_rail, root.upcast_ref()).2 - 64.0).abs() < 0.05,
            "live resize collapses the playground rail to 64 px"
        );
        assert!(
            widget_named(root.upcast_ref(), "playground-tools-scroll").is_some(),
            "live resize enables tool-column scrolling in the Playground"
        );
        resized.borrow().window.destroy();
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
