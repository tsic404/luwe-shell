//! Formal Shell 2.0 entry: assembles the frozen default layout by stable
//! object ID and applies the assembly to the controller and UI state.
//!
//! Read-model data (apps, windows, notifications) comes from the bundled
//! service projection; layout identity, taskbar reserve/members, provider
//! availability and local placeholders are owned by the assembly.

use luwe_shell_core::architecture::assembly::DefaultAssembly;
use luwe_shell_core::architecture::config::UserProfile;
use luwe_shell_core::architecture::login_input::{
    Edge as LoginEdge, LoginInputState, Output as LoginOutput, VerifiedOutputFacts,
};
use luwe_shell_core::architecture::registry::{official_registry, HostCatalog};
use luwe_shell_core::ids::{LoginRef, OutputId, SeatRef};
use luwe_shell_core::model::{
    OutputView, PanelEdge, PanelPlaceholder, PanelPlacement, PanelPreferences, PanelScope,
    PanelThickness, ShellSnapshot, Size, ThemeMode,
};
use luwe_shell_core::shell::ShellController;
use std::path::{Path, PathBuf};

use crate::capture::{CaptureAdapter, CaptureProvider};
use crate::config::{Scenario, UiConfig};
use crate::demo;
use crate::ui::shell2::Shell2State;

/// The formal desktop scenarios all render the assembled default desktop;
/// the remaining scenarios are scripted fixtures for one surface.
pub fn is_formal_scenario(scenario: Scenario) -> bool {
    matches!(
        scenario,
        Scenario::Ready
            | Scenario::Dark
            | Scenario::HighContrast
            | Scenario::ReducedTransparency
            | Scenario::ReducedMotion
    )
}

/// Applies the theme/reduced-transparency variant of a formal desktop
/// scenario to the already assembled snapshot.
pub fn apply_scenario_display(controller: &mut ShellController, scenario: Scenario) {
    let Some(snapshot) = controller.snapshot().cloned() else {
        return;
    };
    let mut snapshot = snapshot;
    let changed = match scenario {
        Scenario::Dark => {
            snapshot.display.theme = ThemeMode::Dark;
            true
        }
        Scenario::HighContrast => {
            snapshot.display.theme = ThemeMode::HighContrast;
            true
        }
        Scenario::ReducedTransparency => {
            snapshot.display.reduce_transparency = true;
            true
        }
        _ => false,
    };
    if changed {
        controller.apply_snapshot(snapshot);
    }
}

/// Verified Seatloom output and authorization facts for one login. The
/// session/compositor startup seam supplies these; Shell never derives an
/// output's frame from its GTK window configuration or queries seatloomd.
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedOutput {
    pub output_id: String,
    pub logical_size: Size,
    pub enabled: bool,
    pub authorized: bool,
}

pub struct FormalShell {
    pub controller: ShellController,
    pub assembly: DefaultAssembly,
    pub shell2: Shell2State,
    pub capture: CaptureAdapter,
    pub theme: ThemeMode,
    pub verified_outputs: Vec<VerifiedOutput>,
}

pub fn prepare(profile: &UserProfile, login_generation: u64) -> Result<FormalShell, Vec<String>> {
    let snapshot = demo::formal_read_model(login_generation);
    prepare_with_service_snapshot(profile, login_generation, snapshot)
}

/// Builds the formal shell from an explicit service snapshot. Startup and
/// layout saves consume this snapshot as read-only service facts; the assembly
/// only updates Shell-owned layout fields.
pub fn prepare_with_service_snapshot(
    profile: &UserProfile,
    login_generation: u64,
    mut service_snapshot: ShellSnapshot,
) -> Result<FormalShell, Vec<String>> {
    let fixture = demo::fixture_login_outputs(&service_snapshot);
    apply_verified_outputs(&mut service_snapshot, &fixture);
    let mut shell = prepare_assembled(
        profile,
        login_generation,
        service_snapshot,
        CaptureAdapter::unverified(),
    )?;
    shell.verified_outputs = fixture;
    Ok(shell)
}

/// Builds the formal shell from explicit verified output facts. Outputs
/// absent from `outputs` stay unauthorized so an unverified output never
/// receives a formal workspace layout or reserve receipt.
pub fn prepare_with_startup_outputs(
    profile: &UserProfile,
    login_generation: u64,
    service_snapshot: ShellSnapshot,
    outputs: &[VerifiedOutput],
) -> Result<FormalShell, Vec<String>> {
    prepare_with_startup_inputs(profile, login_generation, service_snapshot, outputs, None)
}

/// Builds the formal shell from the startup assembly seam. The verified login
/// supplies the capture provider for the session; tests replace the provider
/// here instead of mutating the mounted shell afterwards.
pub fn prepare_with_startup_inputs(
    profile: &UserProfile,
    login_generation: u64,
    mut service_snapshot: ShellSnapshot,
    outputs: &[VerifiedOutput],
    capture_provider: Option<Box<dyn CaptureProvider>>,
) -> Result<FormalShell, Vec<String>> {
    apply_verified_outputs(&mut service_snapshot, outputs);
    let capture = match capture_provider {
        Some(provider) => CaptureAdapter::new(provider),
        None => CaptureAdapter::unverified(),
    };
    let mut shell = prepare_assembled(profile, login_generation, service_snapshot, capture)?;
    shell.verified_outputs = outputs.to_vec();
    Ok(shell)
}

/// Builds the formal shell from the login input state (C-218). Verified
/// outputs replace the bundled demo outputs/placements/confirmations; an
/// unverified or empty verified view produces no formal outputs at all.
pub fn prepare_with_login_state(
    profile: &UserProfile,
    login_generation: u64,
    mut service_snapshot: ShellSnapshot,
    login_state: &LoginInputState,
    capture: CaptureAdapter,
) -> Result<FormalShell, Vec<String>> {
    let assembly = DefaultAssembly::assemble(
        profile,
        &official_registry(),
        &HostCatalog::bundled_official(),
        login_generation,
    )?;
    apply_login_state_to_snapshot(&mut service_snapshot, login_state, &assembly);
    let mut controller = ShellController::new();
    let theme = apply_assembly_to_snapshot(&mut controller, &assembly, service_snapshot);
    let shell2 = Shell2State::from_profile(profile.clone()).map_err(|error| vec![error])?;
    Ok(FormalShell {
        controller,
        assembly,
        shell2,
        capture,
        theme,
        verified_outputs: Vec::new(),
    })
}

/// Applies the current verified login projection to an assembled controller.
/// Returns true when the visible layout or login binding changed.
pub fn apply_login_state(
    controller: &mut ShellController,
    login_state: &LoginInputState,
    assembly: &DefaultAssembly,
) -> bool {
    let Some(mut snapshot) = controller.snapshot().cloned() else {
        return false;
    };
    let before = (
        snapshot.login.clone(),
        snapshot.seat.clone(),
        snapshot.layout.outputs.clone(),
        snapshot.layout.primary_output.clone(),
        snapshot.layout.placeholders.clone(),
        snapshot.panel_placements.clone(),
    );
    apply_login_state_to_snapshot(&mut snapshot, login_state, assembly);
    let after = (
        snapshot.login.clone(),
        snapshot.seat.clone(),
        snapshot.layout.outputs.clone(),
        snapshot.layout.primary_output.clone(),
        snapshot.layout.placeholders.clone(),
        snapshot.panel_placements.clone(),
    );
    if before == after {
        return false;
    }
    controller.apply_snapshot(snapshot);
    true
}

fn apply_login_state_to_snapshot(
    snapshot: &mut ShellSnapshot,
    login_state: &LoginInputState,
    assembly: &DefaultAssembly,
) {
    let facts = login_state.verified_outputs();
    if let Some(startup) = login_state.startup() {
        snapshot.login = LoginRef::new(
            startup.login.id.as_str(),
            generation_u64(&startup.login.generation),
        );
        if let Some(seat) = startup.seats.first() {
            snapshot.seat = SeatRef::new(
                seat.context.seat.id.as_str(),
                generation_u64(&startup.shell_generation),
            );
        }
    }
    snapshot.layout.outputs = facts.iter().map(output_view_from_login).collect();
    snapshot.layout.primary_output = facts
        .iter()
        .find(|facts| facts.output.primary)
        .map(|facts| OutputId::from(facts.output.output.id.as_str()));
    snapshot.layout.placeholders = facts
        .iter()
        .filter_map(|facts| {
            let output_id = OutputId::from(facts.output.output.id.as_str());
            let workspace = login_state.confirmed_workspace(facts.output_id(), assembly)?;
            Some(PanelPlaceholder {
                output_id,
                edge: panel_edge(workspace.edge),
                thickness_px: f64::from(workspace.pixels),
                confirmed: true,
            })
        })
        .collect();
    let taskbar = assembly.taskbar();
    snapshot.panel_placements = facts
        .iter()
        .filter(|facts| facts.output.panel_allowed)
        .map(|facts| {
            let output_id = facts.output.output.id.as_str();
            let confirmed = login_state.placeholder_confirmed(output_id, assembly);
            PanelPlacement {
                output_id: OutputId::from(output_id),
                edge: PanelEdge::Bottom,
                thickness: thickness_for(taskbar.reserve.thickness),
                thickness_px: taskbar.reserve.thickness,
                confirmed: true,
                rejection_reason: None,
                placeholder_confirmed: confirmed,
                placeholder_reason: (!confirmed).then(|| "占位尚未确认".to_string()),
            }
        })
        .collect();
}

/// The UI/Core generation fields are `u64`, while C-218 login generations are
/// 128-bit IDs. Fold both halves so the value still comes from the verified
/// startup rather than the demo default.
pub(crate) fn generation_u64(id: &luwe_shell_core::architecture::login_input::Id) -> u64 {
    let text = id.as_str();
    let (left, right) = text.split_at(text.len().min(16));
    let high = u64::from_str_radix(left, 16).unwrap_or(0);
    let low = u64::from_str_radix(right, 16).unwrap_or(0);
    high.rotate_left(17) ^ low.rotate_left(43)
}

fn output_view_from_login(facts: &VerifiedOutputFacts) -> OutputView {
    let output = &facts.output;
    OutputView {
        id: OutputId::from(output.output.id.as_str()),
        name: output.output.id.as_str().to_string(),
        logical_size: Size::new(
            f64::from(output.logical_size.width),
            f64::from(output.logical_size.height),
        ),
        scale: f64::from(output.scale_num) / f64::from(output.scale_den),
        enabled: true,
        authorized: true,
    }
}

fn panel_edge(edge: LoginEdge) -> PanelEdge {
    match edge {
        LoginEdge::Top => PanelEdge::Top,
        LoginEdge::Bottom => PanelEdge::Bottom,
        LoginEdge::Left => PanelEdge::Left,
        LoginEdge::Right => PanelEdge::Right,
    }
}

/// Exposes the verified output's work area for the GTK host.
pub fn verify_login_output(facts: &VerifiedOutputFacts) -> &LoginOutput {
    &facts.output
}

fn apply_verified_outputs(snapshot: &mut ShellSnapshot, outputs: &[VerifiedOutput]) {
    for output in &mut snapshot.layout.outputs {
        match outputs
            .iter()
            .find(|fact| fact.output_id == output.id.as_str())
        {
            Some(fact) => {
                output.logical_size = fact.logical_size;
                output.enabled = fact.enabled;
                output.authorized = fact.authorized;
            }
            None => output.authorized = false,
        }
    }
}

fn prepare_assembled(
    profile: &UserProfile,
    login_generation: u64,
    service_snapshot: ShellSnapshot,
    capture: CaptureAdapter,
) -> Result<FormalShell, Vec<String>> {
    let assembly = DefaultAssembly::assemble(
        profile,
        &official_registry(),
        &HostCatalog::bundled_official(),
        login_generation,
    )?;
    let mut controller = ShellController::new();
    let theme = apply_assembly_to_snapshot(&mut controller, &assembly, service_snapshot);
    let shell2 = Shell2State::from_profile(profile.clone()).map_err(|error| vec![error])?;
    Ok(FormalShell {
        controller,
        assembly,
        shell2,
        capture,
        theme,
        verified_outputs: Vec::new(),
    })
}

/// Applies the assembled taskbar reserve and layout identity to the existing
/// controller snapshot without replacing service facts such as capture state.
pub fn apply_assembly(controller: &mut ShellController, assembly: &DefaultAssembly) -> ThemeMode {
    let Some(snapshot) = controller.snapshot().cloned() else {
        return ThemeMode::Light;
    };
    apply_assembly_to_snapshot(controller, assembly, snapshot)
}

fn apply_assembly_to_snapshot(
    controller: &mut ShellController,
    assembly: &DefaultAssembly,
    mut snapshot: ShellSnapshot,
) -> ThemeMode {
    let taskbar = assembly.taskbar();
    let thickness = thickness_for(taskbar.reserve.thickness);
    snapshot.panel_preferences = PanelPreferences {
        edge: PanelEdge::Bottom,
        thickness,
        auto_hide: false,
        scope: PanelScope::PerScreen,
    };
    for placement in &mut snapshot.panel_placements {
        placement.edge = PanelEdge::Bottom;
        placement.thickness = thickness;
        placement.thickness_px = taskbar.reserve.thickness;
    }
    for placeholder in &mut snapshot.layout.placeholders {
        placeholder.edge = PanelEdge::Bottom;
        // Placeholders are confirmed against the panel thickness, not the
        // reserve (which also carries the floating margin).
        placeholder.thickness_px = taskbar.reserve.thickness;
    }
    let theme = snapshot.display.theme;
    controller.apply_snapshot(snapshot);
    theme
}

/// Default profile location for the formal entry. Explicit `--profile` or
/// `LUWE_SHELL_PROFILE` wins; screenshot capture runs without a profile stay
/// deterministic unless one is explicitly supplied.
pub fn resolve_profile_path(config: &UiConfig) -> Option<PathBuf> {
    if let Some(path) = &config.profile_path {
        return Some(path.clone());
    }
    if config.screenshot_dir.is_some() {
        return None;
    }
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from);
    match config_home {
        Some(root) => Some(root.join("luwe-shell").join("profile.toml")),
        None => std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| {
                PathBuf::from(home)
                    .join(".config")
                    .join("luwe-shell")
                    .join("profile.toml")
            }),
    }
}

/// Whether the formal entry may write ordinary saves back to the resolved
/// profile path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileStatus {
    /// The file was read and passed validation; ordinary saves may replace it.
    Loaded,
    /// The path is resolvable and the file is definitely absent; a first save
    /// may create it, after checking the file still does not exist.
    Missing,
    /// Reading, parsing or assembly validation failed. The default layout is
    /// shown, but ordinary saves to the original path stay disabled.
    Unreadable,
    /// No persistent path (for example screenshot capture). Only in-memory
    /// presentation can change.
    Ephemeral,
}

impl ProfileStatus {
    pub fn ordinary_save_allowed(self) -> bool {
        matches!(
            self,
            ProfileStatus::Loaded | ProfileStatus::Missing | ProfileStatus::Ephemeral
        )
    }
}

/// Result of resolving and loading the profile backing a formal launch.
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileLoad {
    pub path: Option<PathBuf>,
    pub status: ProfileStatus,
    pub profile: UserProfile,
    pub error: Option<String>,
}

impl ProfileLoad {
    pub fn loaded(path: PathBuf, profile: UserProfile) -> Self {
        Self {
            path: Some(path),
            status: ProfileStatus::Loaded,
            profile,
            error: None,
        }
    }

    pub fn missing(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            status: ProfileStatus::Missing,
            profile: UserProfile::default(),
            error: None,
        }
    }

    pub fn unreadable(path: Option<PathBuf>, error: String) -> Self {
        Self {
            path,
            status: ProfileStatus::Unreadable,
            profile: UserProfile::default(),
            error: Some(error),
        }
    }

    pub fn ephemeral() -> Self {
        Self {
            path: None,
            status: ProfileStatus::Ephemeral,
            profile: UserProfile::default(),
            error: None,
        }
    }

    pub fn ordinary_save_allowed(&self) -> bool {
        self.status.ordinary_save_allowed()
    }
}

/// Reads and validates a profile file. Missing, unreadable and malformed
/// files all return an error so the caller decides the recovery path.
pub fn read_profile_file(path: &Path) -> Result<UserProfile, String> {
    let source = std::fs::read_to_string(path)
        .map_err(|error| format!("无法读取配置 {}：{error}", path.display()))?;
    UserProfile::from_toml_str(&source)
        .map_err(|error| format!("无法解析配置 {}：{error}", path.display()))
}

/// Loads one resolved profile path while keeping absence, read/parse failure
/// and a validated file distinct.
pub fn load_profile_from_path(path: Option<PathBuf>) -> ProfileLoad {
    let Some(path) = path else {
        return ProfileLoad::ephemeral();
    };
    match std::fs::read_to_string(&path) {
        Ok(source) => match UserProfile::from_toml_str(&source) {
            Ok(profile) => ProfileLoad::loaded(path, profile),
            Err(error) => ProfileLoad::unreadable(
                Some(path.clone()),
                format!("无法解析配置 {}：{error}", path.display()),
            ),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => ProfileLoad::missing(path),
        Err(error) => ProfileLoad::unreadable(
            Some(path.clone()),
            format!("无法读取配置 {}：{error}", path.display()),
        ),
    }
}

/// Persists the profile atomically so an interrupted write never leaves a
/// half-written profile behind.
pub fn write_profile(path: &Path, profile: &UserProfile) -> Result<(), String> {
    let source = profile
        .to_toml_string()
        .map_err(|error| format!("无法序列化配置：{error}"))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("无法创建配置目录 {}：{error}", parent.display()))?;
        }
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("配置路径缺少文件名：{}", path.display()))?;
    let mut temporary_name = file_name.to_os_string();
    temporary_name.push(".tmp");
    let temporary = path.with_file_name(temporary_name);
    if let Err(error) = std::fs::write(&temporary, &source) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("无法写入配置 {}：{error}", temporary.display()));
    }
    if let Err(error) = std::fs::rename(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("无法保存配置 {}：{error}", path.display()));
    }
    Ok(())
}

/// Persists a brand new profile without ever replacing an existing file, so
/// save-as recovery cannot overwrite a rejected or externally created config.
pub fn write_new_profile(path: &Path, profile: &UserProfile) -> Result<(), String> {
    let source = profile
        .to_toml_string()
        .map_err(|error| format!("无法序列化配置：{error}"))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("无法创建配置目录 {}：{error}", parent.display()))?;
        }
    }
    if path.exists() {
        return Err(format!("配置已存在，不能覆盖：{}", path.display()));
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("配置路径缺少文件名：{}", path.display()))?;
    let mut temporary_name = file_name.to_os_string();
    temporary_name.push(".new.tmp");
    let temporary = path.with_file_name(temporary_name);
    if let Err(error) = std::fs::write(&temporary, &source) {
        let _ = std::fs::remove_file(&temporary);
        return Err(format!("无法写入配置 {}：{error}", temporary.display()));
    }
    if let Err(error) = std::fs::hard_link(&temporary, path) {
        let _ = std::fs::remove_file(&temporary);
        if path.exists() {
            return Err(format!("配置已存在，不能覆盖：{}", path.display()));
        }
        return Err(format!("无法保存配置 {}：{error}", path.display()));
    }
    let _ = std::fs::remove_file(&temporary);
    Ok(())
}

/// Loads the profile backing a formal launch from the resolved path.
pub fn load_profile_for_config(config: &UiConfig) -> ProfileLoad {
    load_profile_from_path(resolve_profile_path(config))
}

pub fn layout_label(assembly: &DefaultAssembly) -> String {
    let taskbar = assembly.taskbar();
    let members = taskbar
        .members
        .iter()
        .map(|member| member.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let placeholders = assembly.placeholders().len();
    let placeholder_suffix = if placeholders > 0 {
        format!(" · 占位 {placeholders}")
    } else {
        String::new()
    };
    format!(
        "布局 {} · 任务栏厚度 {} · 预留 {} · 成员 {}{}",
        taskbar.layout_id,
        taskbar.reserve.thickness as i32,
        taskbar.reserve_total as i32,
        members,
        placeholder_suffix
    )
}

pub fn thickness_for(px: f64) -> PanelThickness {
    if (px - 64.0).abs() < 0.5 {
        PanelThickness::Wide
    } else if (px - 44.0).abs() < 0.5 {
        PanelThickness::Thin
    } else {
        PanelThickness::Standard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luwe_shell_core::architecture::config::{
        WINDOWS_COMPAT_LAYOUT_ID, WINDOWS_DEFAULT_LAYOUT_ID,
    };
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temporary_profile_path(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "luwe-shell-formal-{tag}-{}-{stamp}.toml",
            std::process::id()
        ))
    }

    fn config_for_profile(path: Option<PathBuf>) -> UiConfig {
        UiConfig {
            scenario: Scenario::Ready,
            width: 1280,
            height: 800,
            theme_override: None,
            reduced_motion: false,
            language: None,
            screenshot_dir: None,
            profile_path: path,
            head_sha: "test-sha".into(),
            caption: false,
            script: None,
        }
    }

    fn profile_for(layout_id: &str) -> UserProfile {
        UserProfile {
            selected_layout: Some(layout_id.to_string()),
            ..UserProfile::default()
        }
    }

    #[test]
    fn formal_entry_applies_default_and_compat_taskbar_reserves() {
        let formal = prepare(&UserProfile::default(), 1).expect("default assembly");
        assert_eq!(
            formal.assembly.taskbar().layout_id,
            WINDOWS_DEFAULT_LAYOUT_ID
        );
        assert_eq!(formal.assembly.taskbar().reserve.thickness, 64.0);
        assert_eq!(formal.assembly.taskbar().reserve_total, 80.0);
        assert_eq!(
            formal.controller.active_panel_preferences().thickness,
            PanelThickness::Wide
        );
        let snapshot = formal.controller.snapshot().expect("default snapshot");
        assert_eq!(snapshot.panel_placements[0].thickness_px, 64.0);
        assert_eq!(snapshot.layout.placeholders[0].thickness_px, 64.0);
        assert_eq!(
            formal.shell2.editor.working().layout_id,
            WINDOWS_DEFAULT_LAYOUT_ID
        );
        let label = layout_label(&formal.assembly);
        assert!(label.contains(WINDOWS_DEFAULT_LAYOUT_ID), "{label}");
        assert!(label.contains("厚度 64"), "{label}");
        assert!(label.contains("预留 80"), "{label}");

        let compat = prepare(&profile_for(WINDOWS_COMPAT_LAYOUT_ID), 1).expect("compat assembly");
        assert_eq!(
            compat.assembly.taskbar().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        assert_eq!(compat.assembly.taskbar().reserve.thickness, 48.0);
        assert_eq!(compat.assembly.taskbar().reserve_total, 48.0);
        assert_eq!(
            compat.controller.active_panel_preferences().thickness,
            PanelThickness::Standard
        );
        let compat_snapshot = compat.controller.snapshot().expect("compat snapshot");
        assert_eq!(compat_snapshot.panel_placements[0].thickness_px, 48.0);
        assert_eq!(compat_snapshot.layout.placeholders[0].thickness_px, 48.0);
        assert_eq!(
            compat.shell2.editor.working().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        let compat_label = layout_label(&compat.assembly);
        assert!(
            compat_label.contains(WINDOWS_COMPAT_LAYOUT_ID),
            "{compat_label}"
        );
        assert!(compat_label.contains("厚度 48"), "{compat_label}");
        assert!(compat_label.contains("预留 48"), "{compat_label}");
    }

    #[test]
    fn formal_entry_commits_split_taskbar_atomically_and_keeps_ui_state() {
        let mut formal = prepare(&UserProfile::default(), 1).expect("default assembly");
        let original_reserve = formal.assembly.taskbar().reserve_total;
        formal
            .assembly
            .commit_split_taskbar(0)
            .expect("split taskbar commits as one transaction");
        let after_split = formal.assembly.document().clone();
        let taskbar = formal.assembly.taskbar();
        let members: Vec<&str> = taskbar.members.iter().map(|id| id.as_str()).collect();
        assert_eq!(members, ["window.tasks-left", "window.tray-right"]);
        assert!(taskbar.group_reserve_counted_once);
        assert_eq!(taskbar.reserve_total, original_reserve);
        assert!(formal.assembly.component("window.tasks-left").is_some());
        assert!(formal.assembly.component("window.tasks").is_none());
        let label = layout_label(&formal.assembly);
        assert!(label.contains("window.tasks-left"), "{label}");
        assert!(label.contains("window.tray-right"), "{label}");
        assert!(!label.contains("window.tasks,"), "{label}");

        apply_assembly(&mut formal.controller, &formal.assembly);
        let snapshot = formal.controller.snapshot().expect("post-split snapshot");
        assert_eq!(snapshot.panel_preferences.thickness, PanelThickness::Wide);
        assert_eq!(snapshot.panel_placements[0].thickness_px, 64.0);

        // Re-applying the replacement against the already-split document must
        // reject the whole transaction and leave the assembled taskbar alone.
        let rejected = formal.assembly.commit_split_taskbar(0);
        assert!(rejected.is_err());
        assert!(formal.assembly.last_rejected().is_some());
        assert_eq!(formal.assembly.document(), &after_split);
        assert_eq!(
            formal
                .assembly
                .taskbar()
                .members
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>(),
            ["window.tasks-left", "window.tray-right"]
        );
        assert_eq!(formal.assembly.taskbar().reserve_total, original_reserve);
    }

    #[test]
    fn unknown_provider_becomes_a_local_placeholder_without_blocking_other_components() {
        let profile = UserProfile::from_toml_str(
            r#"
selected_layout = "layout.windows-default"

[[overrides]]
layout_id = "layout.windows-default"
object_id = "widget.bluetooth"
path = ["config", "provider"]
value = "org.example.missing-bluetooth"
"#,
        )
        .expect("profile with unknown provider parses");
        let formal = prepare(&profile, 1).expect("assembly with unknown provider");
        let bluetooth = formal
            .assembly
            .component("widget.bluetooth")
            .expect("bluetooth component");
        assert!(!bluetooth.is_available());
        let reason = bluetooth.state.reason().expect("placeholder reason");
        assert!(
            reason.contains("org.example.missing-bluetooth") || reason.contains("provider"),
            "placeholder reason must explain the unknown provider: {reason}"
        );
        assert_eq!(formal.assembly.placeholders().len(), 1);
        assert!(formal
            .assembly
            .component("widget.network")
            .is_some_and(|component| component.is_available()));
        assert!(formal
            .assembly
            .component("widget.audio")
            .is_some_and(|component| component.is_available()));
        assert_eq!(formal.assembly.taskbar().reserve.thickness, 64.0);
        assert_eq!(formal.assembly.taskbar().reserve_total, 80.0);
        assert!(layout_label(&formal.assembly).contains("占位 1"));
    }

    #[test]
    fn profile_round_trip_keeps_the_selected_preset_for_the_formal_entry() {
        let profile = profile_for(WINDOWS_COMPAT_LAYOUT_ID);
        let text = profile.to_toml_string().expect("serialize profile");
        let parsed = UserProfile::from_toml_str(&text).expect("parse profile");
        let formal = prepare(&parsed, 1).expect("compat assembly");
        assert_eq!(
            formal.assembly.taskbar().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        assert_eq!(
            formal.shell2.editor.working().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        assert_eq!(
            formal.shell2.saved_profile.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
    }

    #[test]
    fn saved_profile_round_trips_through_disk_for_the_formal_entry() {
        let path = temporary_profile_path("round-trip");
        let _ = std::fs::remove_file(&path);
        let missing = load_profile_from_path(Some(path.clone()));
        assert_eq!(missing.status, ProfileStatus::Missing);
        assert_eq!(missing.profile, UserProfile::default());
        assert!(read_profile_file(&path).is_err());
        let profile = UserProfile::from_toml_str(
            r#"
selected_layout = "layout.windows-compat"

[[overrides]]
layout_id = "layout.windows-compat"
object_id = "widget.battery"
path = ["config", "provider"]
value = "org.luwe.battery"
"#,
        )
        .expect("parse profile with override");
        write_profile(&path, &profile).expect("write profile");
        let loaded = read_profile_file(&path).expect("read profile");
        assert_eq!(loaded, profile);
        let formal = prepare(&loaded, 1).expect("compat assembly from disk profile");
        assert_eq!(
            formal.assembly.taskbar().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        assert_eq!(formal.assembly.taskbar().reserve.thickness, 48.0);
        assert_eq!(formal.assembly.taskbar().reserve_total, 48.0);
        assert_eq!(
            formal.shell2.saved_profile.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
        assert_eq!(
            formal.shell2.saved_profile.overrides.len(),
            profile.overrides.len()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn saved_profile_loads_only_when_a_profile_path_is_resolved() {
        let path = temporary_profile_path("config-resolution");
        let _ = std::fs::remove_file(&path);
        write_profile(&path, &profile_for(WINDOWS_COMPAT_LAYOUT_ID)).expect("write profile");
        let explicit = load_profile_for_config(&config_for_profile(Some(path.clone()))).profile;
        assert_eq!(
            explicit.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
        assert_eq!(
            load_profile_for_config(&config_for_profile(Some(path.clone()))).status,
            ProfileStatus::Loaded
        );
        let mut capture_config = config_for_profile(None);
        capture_config.screenshot_dir = Some(PathBuf::from("shots"));
        let capture = load_profile_for_config(&capture_config);
        assert_eq!(capture.status, ProfileStatus::Ephemeral);
        assert_eq!(capture.profile, UserProfile::default());

        let malformed_path = temporary_profile_path("malformed");
        let malformed = load_profile_from_path(Some(malformed_path.clone()));
        assert_eq!(malformed.status, ProfileStatus::Missing);
        let corrupt = "selected_layout = [not valid";
        std::fs::write(&malformed_path, corrupt).expect("write malformed");
        let malformed = load_profile_from_path(Some(malformed_path.clone()));
        assert_eq!(malformed.status, ProfileStatus::Unreadable);
        assert_eq!(malformed.profile, UserProfile::default());
        assert!(malformed
            .error
            .is_some_and(|error| error.contains("无法解析")));
        assert_eq!(
            std::fs::read_to_string(&malformed_path).expect("corrupt bytes"),
            corrupt
        );
        assert!(read_profile_file(&malformed_path).is_err());
        let _ = std::fs::remove_file(&malformed_path);

        // A path that exists but cannot be read (for example a directory) is
        // distinct from a missing file too.
        let unreadable_dir = std::env::temp_dir().join(format!(
            "luwe-shell-formal-dir-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&unreadable_dir).expect("create directory path");
        let unreadable = load_profile_from_path(Some(unreadable_dir.clone()));
        assert_eq!(unreadable.status, ProfileStatus::Unreadable);
        assert!(unreadable
            .error
            .is_some_and(|error| error.contains("无法读取")));
        let _ = std::fs::remove_dir(&unreadable_dir);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn startup_classification_keeps_healthy_saves_and_blocks_corrupt_overwrite() {
        let healthy_path = temporary_profile_path("healthy-startup");
        let _ = std::fs::remove_file(&healthy_path);
        let profile = UserProfile::from_toml_str(
            r#"
selected_layout = "layout.windows-compat"

[[overrides]]
layout_id = "layout.windows-compat"
object_id = "widget.battery"
path = ["config", "provider"]
value = "org.luwe.battery"
"#,
        )
        .expect("parse override profile");
        write_profile(&healthy_path, &profile).expect("write healthy profile");
        let healthy = load_profile_for_config(&config_for_profile(Some(healthy_path.clone())));
        assert_eq!(healthy.status, ProfileStatus::Loaded);
        let formal = prepare(&healthy.profile, 1).expect("compat override assembly");
        assert_eq!(formal.assembly.taskbar().reserve.thickness, 48.0);
        assert_eq!(formal.assembly.taskbar().reserve_total, 48.0);
        assert_eq!(
            formal.assembly.document().layout_id,
            WINDOWS_COMPAT_LAYOUT_ID
        );
        assert_eq!(
            formal.shell2.saved_profile.overrides.len(),
            profile.overrides.len()
        );
        let _ = std::fs::remove_file(&healthy_path);

        let corrupt_path = temporary_profile_path("corrupt-startup");
        let corrupt_bytes = "selected_layout = \"layout.windows-compat\"\nbroken = [";
        std::fs::write(&corrupt_path, corrupt_bytes).expect("write corrupt profile");
        let corrupt = load_profile_for_config(&config_for_profile(Some(corrupt_path.clone())));
        assert_eq!(corrupt.status, ProfileStatus::Unreadable);
        assert!(!corrupt.ordinary_save_allowed());
        assert!(corrupt.error.is_some());
        let fallback = prepare(&corrupt.profile, 1).expect("default presentation on bad profile");
        assert_eq!(fallback.assembly.taskbar().reserve.thickness, 64.0);
        assert_eq!(fallback.assembly.taskbar().reserve_total, 80.0);

        // Save-as writes a fresh path atomically and never replaces an
        // existing file.
        let saved_path = temporary_profile_path("corrupt-save-as");
        let _ = std::fs::remove_file(&saved_path);
        let replacement = profile_for(WINDOWS_COMPAT_LAYOUT_ID);
        assert!(write_new_profile(&corrupt_path, &replacement).is_err());
        assert_eq!(
            std::fs::read_to_string(&corrupt_path).expect("corrupt bytes stay intact"),
            corrupt_bytes
        );
        write_new_profile(&saved_path, &replacement).expect("save-as creates a new file");
        let reopened = load_profile_for_config(&config_for_profile(Some(saved_path.clone())));
        assert_eq!(reopened.status, ProfileStatus::Loaded);
        assert_eq!(reopened.profile, replacement);
        let _ = std::fs::remove_file(&saved_path);
        let _ = std::fs::remove_file(&corrupt_path);
    }
}
