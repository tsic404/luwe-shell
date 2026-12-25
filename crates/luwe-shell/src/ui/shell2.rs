//! Shell 2.0 presentation surfaces for the frozen default assembly
//! (SCN-207 / AC-207 / C-216): the layout editor window and the Playground
//! window. Both render the headless sessions from
//! `luwe-shell-core::architecture::host`; neither holds business state of
//! its own.

use std::cell::RefCell;
use std::rc::Rc;

use gtk4::accessible::{AccessibleExtManual, Property};
use gtk4::prelude::*;
use gtk4::{AccessibleRole, Align, Box as GtkBox, Grid, LevelBar, LevelBarMode, Orientation};
use luwe_sdk_controls::{
    ActionId, Availability as SdkAvailability, ControlId, ControlModel, Direction, Field,
};
use luwe_shell_core::architecture::assembly::QuickTriggerBinding;
use luwe_shell_core::architecture::capabilities::{
    self, PLAYGROUND, QUICK_ALL_MISSING_PANEL, SETTINGS_EDITOR,
};
use luwe_shell_core::architecture::config::{
    LayoutPatch, UserProfile, WINDOWS_COMPAT_LAYOUT_ID, WINDOWS_DEFAULT_LAYOUT_ID,
};
use luwe_shell_core::architecture::host::{
    EditorSession, PlaygroundOrientation, PlaygroundSession, SimulatedWindowState,
};
use luwe_shell_core::architecture::objects::{split_taskbar_patch, TriggerProjection};
use luwe_shell_core::architecture::registry::{official_registry, HostCatalog};
use luwe_shell_core::architecture::runtime::{
    CoreFacts, EnvironmentFact, MultiOutputRuntime, OutputTopology, SeatTopology,
};
use luwe_shell_core::contrast;
use luwe_shell_core::model::{
    BrightnessView, BrightnessWrite, CaptureAttempt, CaptureCapability, RecordingState, Size,
};
use luwe_shell_core::quick;
use luwe_shell_core::shell::{FocusSource, Overlay as ShellOverlay};

use crate::formal;
use crate::icons::{self, Icon};
use crate::ui::controls::{self, SdkBinding, SdkKind};
use crate::ui::widgets::*;
use crate::ui::{AppState, HostKey, SurfaceInstance};

/// One of the six quick-settings status cards declared by C-213.
pub struct QuickCardModel {
    pub id: &'static str,
    pub icon: Icon,
    pub title: String,
    pub primary: String,
    /// Wide-tier status label (>=160 px card width).
    pub status: Option<String>,
    /// Secondary state, only visible at the tall tier (>=128 px) and only
    /// when the wide tier allows it (§4.1 跨轴合成).
    pub secondary: Option<String>,
    /// The audio card carries the session volume value and read-only control.
    pub volume_percent: Option<u8>,
    /// Missing providers keep their declared slot with a reason placeholder.
    pub missing_reason: Option<String>,
}

fn assembly_placeholder_reason(app: &AppState, id: &str) -> Option<String> {
    app.assembly
        .as_ref()
        .and_then(|assembly| assembly.component(id))
        .and_then(|component| component.state.reason())
        .map(str::to_string)
}

fn snapshot_topology(snapshot: &luwe_shell_core::model::ShellSnapshot) -> SeatTopology {
    let workspaces: Vec<String> = snapshot
        .layout
        .workspaces
        .iter()
        .map(|workspace| workspace.id.as_str().to_string())
        .collect();
    let current_workspace = snapshot
        .layout
        .current_workspace
        .as_ref()
        .map(|workspace| workspace.as_str().to_string());
    SeatTopology {
        seat_id: snapshot.seat.id.clone(),
        current_output: snapshot
            .layout
            .primary_output
            .as_ref()
            .map(|output| output.as_str().to_string()),
        primary_output: snapshot
            .layout
            .primary_output
            .as_ref()
            .map(|output| output.as_str().to_string()),
        outputs: snapshot
            .layout
            .outputs
            .iter()
            .map(|output| OutputTopology {
                output_id: output.id.as_str().to_string(),
                enabled: output.enabled,
                authorized: output.authorized,
                current_workspace: current_workspace.clone(),
                workspaces: workspaces.clone(),
            })
            .collect(),
    }
}

/// Keeps one Core runtime for the session so a still-connected output keeps
/// its instance generation while a reconnected output gets a fresh one.
pub(crate) fn sync_output_runtime(app: &mut AppState) {
    let Some(snapshot) = app.controller.snapshot() else {
        app.output_runtime = None;
        app.output_runtime_topology = None;
        return;
    };
    let Some(assembly) = app.assembly.as_ref() else {
        app.output_runtime = None;
        app.output_runtime_topology = None;
        return;
    };
    let topology = snapshot_topology(snapshot);
    let seat_generation = snapshot.seat.generation.max(1);
    let reusable = app.output_runtime.as_ref().is_some_and(|runtime| {
        runtime.seat_id() == snapshot.seat.id && runtime.document() == assembly.document()
    });
    if !reusable {
        let mut runtime = assembly.multi_output_runtime(snapshot.seat.id.clone());
        runtime.apply_topology(topology.clone(), seat_generation);
        app.output_runtime = Some(runtime);
        app.output_runtime_topology = Some(topology);
        return;
    }
    let mut runtime = app.output_runtime.take().expect("reusable runtime");
    let topology_changed = app.output_runtime_topology.as_ref() != Some(&topology);
    let generation = if topology_changed {
        seat_generation.max(runtime.generation().saturating_add(1))
    } else {
        seat_generation.max(runtime.generation())
    };
    runtime.apply_topology(topology.clone(), generation);
    app.output_runtime = Some(runtime);
    app.output_runtime_topology = Some(topology);
}

pub(crate) fn output_runtime(app: &AppState) -> Option<&MultiOutputRuntime> {
    app.output_runtime.as_ref()
}

fn binding_for_output_from_runtime(
    runtime: &MultiOutputRuntime,
    seat_id: &str,
    host: &str,
    output_id: &str,
) -> Option<QuickTriggerBinding> {
    let instance = runtime.instance(output_id, host)?;
    if !instance.present || !instance.authorized || instance.output_id != output_id {
        return None;
    }
    Some(QuickTriggerBinding::new(
        seat_id,
        output_id,
        instance.generation,
    ))
}

fn binding_is_current(
    runtime: &MultiOutputRuntime,
    seat_id: &str,
    host: &str,
    binding: &QuickTriggerBinding,
) -> bool {
    binding.seat_id == seat_id
        && binding_for_output_from_runtime(runtime, seat_id, host, &binding.output_id)
            .is_some_and(|current| current.generation == binding.generation)
}

pub(crate) fn current_trigger_binding(app: &AppState) -> Option<QuickTriggerBinding> {
    if let Some(active) = &app.active_quick_output {
        if let Some(instance) = app.quick_instances.get(active) {
            return Some(instance.binding.clone());
        }
    }
    if let Some(host) = &app.active_host {
        if let Some(surface) = app.surfaces.get(host) {
            if let Some(binding) = &surface.binding {
                return Some(binding.clone());
            }
        }
        return app
            .surfaces
            .get(&HostKey::desktop(host.output_id.clone()))
            .and_then(|surface| surface.binding.clone());
    }
    None
}

/// Reconciles mounted presentation surfaces with the Core runtime instances:
/// each output gets one ordinary desktop surface, and each panel Window
/// member gets its own native surface. Panel member windows are created by
/// the attach flow only after `HostBound`, so they can never map without a
/// binding; revoked outputs and generations are unmounted here.
fn sync_surfaces(app: &mut AppState) -> bool {
    let mut revoked_active = false;
    let Some(snapshot) = app.controller.snapshot().cloned() else {
        return false;
    };
    let host = app
        .assembly
        .as_ref()
        .and_then(|assembly| assembly.quick_settings_host_window())
        .map(|host| host.as_str().to_string());
    let Some(runtime) = app.output_runtime.clone() else {
        return false;
    };
    let login_mode = app.login.is_some();
    struct Desired {
        key: HostKey,
        binding: Option<QuickTriggerBinding>,
        member: Option<luwe_shell_core::architecture::login_input::PanelHostTarget>,
        size: Option<Size>,
        output_generation: Option<String>,
        panel_wayland: Option<luwe_shell_core::architecture::login_input::Endpoint>,
    }
    let mut desired: Vec<Desired> = Vec::new();
    if login_mode {
        let mut items: Vec<(String, Option<QuickTriggerBinding>, Option<Size>, bool)> = Vec::new();
        if let Some(host) = host.as_deref() {
            for (output_id, facts) in &app.login_outputs {
                let binding = binding_for_output_from_runtime(
                    &runtime,
                    snapshot.seat.id.as_str(),
                    host,
                    output_id,
                );
                items.push((
                    output_id.clone(),
                    binding,
                    Some(facts.logical_size().as_model()),
                    facts.output.primary,
                ));
            }
        }
        if let Some(position) = items.iter().position(|(_, _, _, primary)| *primary) {
            let primary = items.remove(position);
            items.insert(0, primary);
        }
        for (output_id, binding, size, _) in items {
            let facts = app.login_outputs.get(output_id.as_str());
            let output_generation =
                facts.map(|facts| facts.output.output.generation.as_str().to_string());
            desired.push(Desired {
                key: HostKey::desktop(output_id.clone()),
                binding: binding.clone(),
                member: None,
                size,
                output_generation: output_generation.clone(),
                panel_wayland: None,
            });
            if facts.is_some_and(|facts| facts.output.panel_allowed) {
                let panel_wayland = app
                    .login
                    .as_ref()
                    .and_then(|login| login.state.panel_wayland_for_output(&output_id));
                if let (Some(assembly), Some(login), Some(panel_wayland)) =
                    (app.assembly.as_ref(), app.login.as_ref(), panel_wayland)
                {
                    for target in login.state.host_targets_for_output(&output_id, assembly) {
                        desired.push(Desired {
                            key: HostKey::member(output_id.clone(), target.window.clone()),
                            binding: binding.clone(),
                            member: Some(target),
                            size,
                            output_generation: output_generation.clone(),
                            panel_wayland: Some(panel_wayland.clone()),
                        });
                    }
                }
            }
        }
    } else if let Some(host) = host.as_deref() {
        for instance in runtime.instances() {
            if instance.object_id.as_str() != host {
                continue;
            }
            if let Some(binding) = binding_for_output_from_runtime(
                &runtime,
                snapshot.seat.id.as_str(),
                host,
                instance.output_id.as_str(),
            ) {
                desired.push(Desired {
                    key: HostKey::desktop(instance.output_id.clone()),
                    binding: Some(binding),
                    member: None,
                    size: None,
                    output_generation: None,
                    panel_wayland: None,
                });
            }
        }
    }
    let wanted: std::collections::BTreeMap<HostKey, &Desired> = desired
        .iter()
        .map(|item| (item.key.clone(), item))
        .collect();
    let removed: Vec<HostKey> = app
        .surfaces
        .iter()
        .filter(|(key, surface)| {
            wanted.get(*key).is_none_or(|item| {
                surface.output_generation != item.output_generation
                    || surface.panel_wayland != item.panel_wayland
            })
        })
        .map(|(key, _)| key.clone())
        .collect();
    for key in removed {
        if let Some(surface) = app.surfaces.remove(&key) {
            let panel_wayland = app
                .login
                .as_ref()
                .and_then(|login| login.state.panel_wayland_for_output(&key.output_id));
            if surface.member.is_some() && panel_wayland != surface.panel_wayland {
                let reason = if panel_wayland.is_some() {
                    luwe_shell_core::architecture::login_input::Reason::StaleGeneration
                } else {
                    luwe_shell_core::architecture::login_input::Reason::Revoked
                };
                if let Some(window) = &key.window {
                    if let Some(login) = app.login.as_mut() {
                        if let Some(scope) = login.state.scope_for_output(&key.output_id) {
                            login.state.apply_attach_failure(
                                &scope,
                                &key.output_id,
                                window,
                                reason,
                            );
                        }
                    }
                }
            }
            if app.root == surface.page {
                if let Some(content) = app.content.take() {
                    if content.parent().is_some() {
                        super::detach_overlay_widget(content.upcast_ref());
                    }
                }
                let mut motion = app.overlay_motion.borrow_mut();
                motion.fade_in_started = None;
                motion.fade_out = None;
            }
            if let Some(window) = &surface.window {
                window.destroy();
            } else if surface.page.parent().is_some() {
                app.surface_host.remove(&surface.page);
            }
            if app.active_host.as_ref() == Some(&key) {
                revoked_active = true;
            }
        }
    }
    for item in desired {
        let output_id = item.key.output_id.clone();
        match app.surfaces.get_mut(&item.key) {
            Some(surface) => {
                surface.surface_output = output_id.clone();
                surface.binding = item.binding;
                surface.output_generation = item.output_generation;
                if let Some(target) = &item.member {
                    surface.member = Some(target.clone());
                    if let Some(window) = &surface.window {
                        window.set_title(Some(&format!(
                            "LUWE Panel {} — {output_id}",
                            target.window
                        )));
                        let width = target.rect.width.max(1) as i32;
                        let height = target.rect.height.max(1) as i32;
                        window.set_default_size(width, height);
                        window.set_size_request(width, height);
                    }
                } else if let Some(window) = &surface.window {
                    window.set_title(Some(&format!("LUWE Shell — {output_id}")));
                    if let Some(size) = item.size {
                        let width = size.width.round().max(1.0) as i32;
                        let height = size.height.round().max(1.0) as i32;
                        window.set_default_size(width, height);
                        window.set_size_request(width, height);
                    }
                }
            }
            None => {
                if item.member.is_some() {
                    // Member windows are created only by the attach flow
                    // after HostBound; sync never maps an unbound surface.
                    continue;
                }
                let page = GtkBox::new(Orientation::Vertical, 0);
                page.set_widget_name(&format!("surface:{output_id}:desktop"));
                page.add_css_class("shell-root");
                page.set_hexpand(true);
                page.set_vexpand(true);
                if app.config.reduced_motion {
                    page.add_css_class("reduced-motion");
                }
                if login_mode {
                    let size = item.size.unwrap_or_else(|| Size::new(1280.0, 800.0));
                    let width = size.width.round().max(1.0) as i32;
                    let height = size.height.round().max(1.0) as i32;
                    let window = gtk4::Window::builder()
                        .title(format!("LUWE Shell — {output_id}"))
                        .default_width(width)
                        .default_height(height)
                        .build();
                    window.set_size_request(width, height);
                    window.set_child(Some(&page));
                    if let Some(state) = app.self_ref.upgrade() {
                        super::install_host_window(&window, &state, output_id.clone());
                    }
                    window.present();
                    app.surfaces.insert(
                        item.key,
                        SurfaceInstance {
                            host: HostKey::desktop(output_id.clone()),
                            surface_output: output_id.clone(),
                            binding: item.binding,
                            page,
                            window: Some(window),
                            member: None,
                            output_generation: item.output_generation,
                            panel_wayland: None,
                        },
                    );
                } else {
                    app.surface_host.append(&page);
                    app.surfaces.insert(
                        item.key,
                        SurfaceInstance {
                            host: HostKey::desktop(output_id.clone()),
                            surface_output: output_id.clone(),
                            binding: item.binding,
                            page,
                            window: None,
                            member: None,
                            output_generation: item.output_generation,
                            panel_wayland: None,
                        },
                    );
                }
            }
        }
    }
    let default_active = if login_mode {
        app.login_outputs
            .iter()
            .find(|(_, facts)| facts.output.primary)
            .map(|(output_id, _)| HostKey::desktop(output_id.clone()))
            .filter(|key| app.surfaces.contains_key(key))
            .or_else(|| {
                app.surfaces
                    .keys()
                    .find(|key| key.window.is_none())
                    .cloned()
            })
    } else {
        app.controller
            .panel_placements()
            .iter()
            .find(|placement| {
                placement.confirmed
                    && app
                        .surfaces
                        .contains_key(&HostKey::desktop(placement.output_id.as_str()))
            })
            .map(|placement| HostKey::desktop(placement.output_id.as_str()))
            .or_else(|| app.surfaces.keys().next().cloned())
    };
    if app
        .active_host
        .as_ref()
        .is_some_and(|key| !app.surfaces.contains_key(key))
    {
        revoked_active = true;
    }
    if app.active_host.is_none() {
        app.active_host = default_active.clone();
    }
    app.active_host = app
        .active_host
        .take()
        .filter(|key| app.surfaces.contains_key(key))
        .or(default_active);
    revoked_active
}

pub(crate) fn quick_all_missing_reason_for_surface(
    app: &AppState,
    binding: Option<&QuickTriggerBinding>,
) -> Option<String> {
    if let Some(binding) = binding {
        if let Some(projection) = projection_for_binding(app, binding) {
            return projection
                .is_placeholder()
                .then(|| "网络、声音、电池三项触发投影全部缺失".to_string());
        }
        if app.assembly.is_some() {
            return Some("网络、声音、电池三项触发投影全部缺失".to_string());
        }
    } else if app.assembly.is_some() {
        return Some("网络、声音、电池三项触发投影全部缺失".to_string());
    }
    let quick = app.controller.quick_snapshot()?;
    let network_missing = quick.network_label.trim().is_empty();
    let audio_missing = quick.audio.routes.is_empty() && quick.session_volume_percent.is_none();
    let battery_missing = quick.battery_percent.is_none();
    if network_missing && audio_missing && battery_missing {
        Some("网络、声音、电池三项触发投影全部缺失".to_string())
    } else {
        None
    }
}

fn projection_for_binding(
    app: &AppState,
    binding: &QuickTriggerBinding,
) -> Option<TriggerProjection> {
    let assembly = app.assembly.as_ref()?;
    let runtime = output_runtime(app)?;
    assembly
        .quick_settings_projection_for_binding(binding, runtime)
        .ok()
}

pub(crate) fn quick_trigger_projection(app: &AppState) -> Option<TriggerProjection> {
    let assembly = app.assembly.as_ref()?;
    let binding = current_trigger_binding(app)?;
    let runtime = output_runtime(app)?;
    assembly
        .quick_settings_projection_for_binding(&binding, runtime)
        .ok()
}

/// Returns the brightness projection only when it can be attributed to the
/// output instance presenting the quick-settings entry. A formal entry never
/// borrows another output's value, and a missing binding cannot verify the
/// mapping, so callers keep the slot as unavailable without exposing a value.
pub(crate) fn brightness_for_trigger(app: &AppState) -> Option<BrightnessView> {
    let brightness = app.controller.quick_snapshot()?.brightness.as_ref()?;
    if app.assembly.is_none() {
        return Some(brightness.clone());
    }
    let binding = current_trigger_binding(app)?;
    (brightness.output_id.as_str() == binding.output_id).then(|| brightness.clone())
}

fn stack_for(overlay: &ShellOverlay) -> Vec<ShellOverlay> {
    match overlay {
        ShellOverlay::AudioDevices => {
            vec![ShellOverlay::QuickSettings, ShellOverlay::AudioDevices]
        }
        _ => vec![ShellOverlay::QuickSettings],
    }
}

fn restore_quick_overlay(
    controller: &mut luwe_shell_core::shell::ShellController,
    stack: &[ShellOverlay],
) {
    while controller.overlay().is_some() {
        controller.back();
    }
    if stack.is_empty() {
        return;
    }
    controller.open_quick_settings(FocusSource::PanelQuickSettings);
    if stack
        .last()
        .is_some_and(|overlay| matches!(overlay, ShellOverlay::AudioDevices))
    {
        controller.open_audio_devices();
    }
}

fn capture_active_instance(app: &mut AppState) {
    let Some(active) = app.active_quick_output.clone() else {
        return;
    };
    let Some(presented) = app.presented_overlay.clone() else {
        return;
    };
    if app.controller.overlay() != Some(&presented)
        || !matches!(
            presented,
            ShellOverlay::QuickSettings | ShellOverlay::AudioDevices
        )
    {
        return;
    }
    let focus = crate::ui::focused_key(app.root.upcast_ref());
    if let Some(instance) = app.quick_instances.get_mut(&active) {
        instance.stack = stack_for(&presented);
        if let Some(focus) = focus {
            instance.focus = Some(focus);
        }
    }
}

/// Opening the trigger entry registers the Seat/output instance it carries.
/// Switching surfaces preserves each output's own overlay stack and focus.
#[cfg(test)]
pub(crate) fn open_quick_trigger(app: &mut AppState, binding: Option<QuickTriggerBinding>) {
    open_quick_trigger_from_host(app, binding, None);
}

pub(crate) fn open_quick_trigger_from_host(
    app: &mut AppState,
    binding: Option<QuickTriggerBinding>,
    host: Option<HostKey>,
) {
    let Some(binding) = binding else {
        if app.assembly.is_some() && !(app.login.is_some() && app.active_host.is_none()) {
            app.local_error = Some("当前输出没有获准的快捷设置触发入口".to_string());
            return;
        }
        app.controller
            .open_quick_settings(FocusSource::PanelQuickSettings);
        return;
    };
    if let Some(assembly) = app.assembly.as_ref() {
        let Some(runtime) = output_runtime(app) else {
            app.local_error = Some("无法读取当前输出拓扑".to_string());
            return;
        };
        if let Err(error) = assembly.quick_settings_projection_for_binding(&binding, runtime) {
            app.local_error = Some(error);
            return;
        }
    }
    capture_active_instance(app);
    let instance = app
        .quick_instances
        .entry(binding.output_id.clone())
        .or_insert_with(|| crate::ui::QuickPopupInstance {
            binding: binding.clone(),
            stack: vec![ShellOverlay::QuickSettings],
            focus: None,
        });
    instance.binding = binding.clone();
    if instance.stack.is_empty() {
        instance.stack.push(ShellOverlay::QuickSettings);
    }
    let stack = instance.stack.clone();
    let focus_override = instance.focus.clone();
    app.active_host = Some(host.unwrap_or_else(|| HostKey::desktop(binding.output_id.clone())));
    app.active_quick_output = Some(binding.output_id);
    app.focus_override = focus_override;
    restore_quick_overlay(&mut app.controller, &stack);
}

/// Drops quick-settings instances whose output was revoked or whose runtime
/// generation changed, without touching sibling outputs. Returns true when
/// the currently presented instance was revoked.
pub(crate) fn sync_quick_instances(app: &mut AppState) -> bool {
    sync_output_runtime(app);
    let mut revoked_surface = sync_surfaces(app);
    let Some(snapshot) = app.controller.snapshot().cloned() else {
        return false;
    };
    let Some(runtime) = app.output_runtime.clone() else {
        return false;
    };
    if let Some(host) = app
        .assembly
        .as_ref()
        .and_then(|assembly| assembly.quick_settings_host_window())
        .map(|host| host.as_str().to_string())
    {
        let mut kept = std::collections::BTreeMap::new();
        let active = app.active_quick_output.clone();
        for (output_id, instance) in std::mem::take(&mut app.quick_instances) {
            if binding_is_current(&runtime, &snapshot.seat.id, &host, &instance.binding) {
                kept.insert(output_id, instance);
            } else if active.as_deref() == Some(output_id.as_str()) {
                revoked_surface = true;
            }
        }
        app.quick_instances = kept;
    }
    if revoked_surface {
        while app.controller.overlay().is_some() {
            app.controller.back();
        }
        app.active_quick_output = None;
        app.focus_override = None;
        return true;
    }
    match app.controller.overlay().cloned() {
        None => {
            if let Some(active) = app.active_quick_output.take() {
                if let Some(instance) = app.quick_instances.get_mut(&active) {
                    instance.stack = vec![ShellOverlay::QuickSettings];
                    instance.focus = None;
                }
            }
        }
        Some(overlay)
            if matches!(
                overlay,
                ShellOverlay::QuickSettings | ShellOverlay::AudioDevices
            ) =>
        {
            if app.presented_overlay.as_ref() == Some(&overlay) {
                if let Some(active) = app.active_quick_output.clone() {
                    let focus = crate::ui::focused_key(app.root.upcast_ref());
                    if let Some(instance) = app.quick_instances.get_mut(&active) {
                        instance.stack = stack_for(&overlay);
                        if let Some(focus) = focus {
                            instance.focus = Some(focus);
                        }
                    } else {
                        app.active_quick_output = None;
                    }
                }
            }
        }
        Some(_) => {}
    }
    false
}

/// Applies one editor replacement through the same all-or-nothing assembly
/// transaction and keeps editor, saved layout, rendered assembly and reserve
/// unchanged when the transaction is rejected.
pub(crate) fn apply_layout_patch(
    app: &mut AppState,
    patch: &LayoutPatch,
) -> Result<String, Vec<String>> {
    let Some(shell2) = &mut app.shell2 else {
        return Err(vec!["布局编辑器尚未打开".into()]);
    };
    shell2.editor.apply_patch(patch)?;
    let Some(candidate) = app.assembly.clone() else {
        return Ok("已在编辑器中应用".into());
    };
    let mut committed = candidate;
    if let Err(errors) = committed.commit_patch(patch, 0) {
        if let Some(shell2) = &mut app.shell2 {
            shell2.editor.undo();
        }
        return Err(errors);
    }
    app.assembly = Some(committed);
    if let Some(assembly) = &app.assembly {
        formal::apply_assembly(&mut app.controller, assembly);
    }
    Ok("已应用布局替换".into())
}

pub(crate) fn apply_split_taskbar_transaction(app: &mut AppState) -> Result<String, Vec<String>> {
    let patch = split_taskbar_patch().map_err(|error| vec![error])?;
    apply_layout_patch(app, &patch)
}

fn install_profile(
    app: &mut AppState,
    profile_file: formal::ProfileLoad,
) -> Result<(), Vec<String>> {
    let candidate = formal::prepare(&profile_file.profile, 1)?;
    let editor = EditorSession::open(profile_file.profile.clone()).map_err(|error| vec![error])?;
    app.assembly = Some(candidate.assembly);
    if let Some(assembly) = &app.assembly {
        formal::apply_assembly(&mut app.controller, assembly);
    }
    if let Some(shell2) = &mut app.shell2 {
        shell2.editor = editor;
        shell2.saved_profile = profile_file.profile.clone();
    }
    app.profile_file = profile_file;
    Ok(())
}

fn trigger_degraded_reason(projection: Option<&TriggerProjection>, id: &str) -> Option<String> {
    let projection = projection?;
    if let Some((_, reason)) = projection
        .degraded
        .iter()
        .find(|(target, _)| target.as_str() == id)
    {
        return Some(reason.clone());
    }
    let resolved = projection
        .resolved
        .iter()
        .any(|target| target.as_str() == id);
    if !resolved {
        Some(
            projection
                .placeholder_reason
                .clone()
                .unwrap_or_else(|| "触发源投影已移除".to_string()),
        )
    } else {
        None
    }
}

pub(crate) fn volume_accessible_label(percent: u8) -> String {
    format!("会话音量 {percent}%（只读）")
}

pub fn quick_cards(app: &AppState) -> Vec<QuickCardModel> {
    let Some(quick) = app.controller.quick_snapshot() else {
        return Vec::new();
    };
    let projection = quick_trigger_projection(app);
    let has_assembly = app.assembly.is_some();
    let dnd_manual = app.controller.dnd_status().manual;
    let network_missing = quick.network_label.trim().is_empty();
    let network_reason = assembly_placeholder_reason(app, "widget.network")
        .or_else(|| trigger_degraded_reason(projection.as_ref(), "widget.network"))
        .or_else(|| (!has_assembly && network_missing).then(|| "网络投影不可用".to_string()));
    let audio_missing = quick.audio.routes.is_empty() && quick.session_volume_percent.is_none();
    let audio_reason = assembly_placeholder_reason(app, "widget.audio")
        .or_else(|| trigger_degraded_reason(projection.as_ref(), "widget.audio"))
        .or_else(|| (!has_assembly && audio_missing).then(|| "音频投影不可用".to_string()));
    let bluetooth_reason = assembly_placeholder_reason(app, "widget.bluetooth")
        .unwrap_or_else(|| "蓝牙状态投影不可用".to_string());
    let dnd_reason = assembly_placeholder_reason(app, "widget.do-not-disturb");
    let brightness = brightness_for_trigger(app);
    let brightness_missing = quick.brightness.is_none();
    let brightness_reason = assembly_placeholder_reason(app, "widget.brightness")
        .or_else(|| brightness_missing.then(|| "亮度投影不可用".to_string()))
        .or_else(|| (brightness.is_none() && has_assembly).then(|| "亮度映射未核实".to_string()));
    let capture_reason = assembly_placeholder_reason(app, "widget.capture");
    let audio_offline = quick.audio.routes.iter().any(|route| route.offline);
    let audio_primary = if audio_offline {
        "后端离线".to_string()
    } else {
        quick
            .session_volume_percent
            .map(|value| format!("{value}%"))
            .unwrap_or_else(|| "未知".to_string())
    };
    let audio_status = if audio_offline {
        "服务离线".to_string()
    } else if quick.session_volume_percent.is_some() {
        "会话音量".to_string()
    } else {
        "只读 · 未知".to_string()
    };
    let audio_secondary = quick
        .audio
        .routes
        .first()
        .map(luwe_shell_core::quick::audio_current_label);
    let brightness_primary = match &brightness {
        Some(brightness) if brightness.read_authorized => {
            format!("{}%", brightness.value_percent)
        }
        _ => "未知".to_string(),
    };
    let brightness_status = match &brightness {
        Some(brightness) if !brightness.read_authorized => "无读取权限".to_string(),
        Some(brightness) if brightness.offline => "上次观测".to_string(),
        Some(brightness) => match brightness.write {
            BrightnessWrite::Writable { .. } => "显示器亮度".to_string(),
            _ => "只读".to_string(),
        },
        None => "不可用".to_string(),
    };
    let capture_state = app.controller.capture_state();
    let recording_in_progress = matches!(
        quick.capture.recording.state,
        RecordingState::Starting
            | RecordingState::Recording
            | RecordingState::StopPending
            | RecordingState::Stopping
    );
    let capture_primary = if capture_reason.is_some() {
        "不可用".to_string()
    } else if recording_in_progress {
        quick::recording_status(&quick.capture)
    } else if let Some(notice) = &capture_state.notice {
        notice.clone()
    } else if let Some(error) = &capture_state.error {
        error.clone()
    } else {
        quick::screenshot_status(&quick.capture)
    };
    let capture_status = if recording_in_progress {
        "屏幕录制".to_string()
    } else {
        "屏幕截图".to_string()
    };
    let capture_secondary = capture_state
        .error
        .clone()
        .or_else(|| capture_state.notice.clone())
        .or_else(|| {
            quick
                .capture
                .screenshot_result
                .as_ref()
                .map(|result| result.file_name.clone())
        });
    vec![
        QuickCardModel {
            id: "widget.network",
            icon: Icon::Wifi,
            title: "网络".to_string(),
            primary: if network_reason.is_some() {
                "不可用".to_string()
            } else if quick.network_offline {
                "服务离线".to_string()
            } else if network_missing {
                "未连接".to_string()
            } else {
                quick.network_label.clone()
            },
            status: Some(if quick.network_offline {
                "离线".to_string()
            } else {
                "已开启".to_string()
            }),
            secondary: (!quick.network_offline && !network_missing)
                .then(|| "已连接 · 安全".to_string()),
            volume_percent: None,
            missing_reason: network_reason,
        },
        QuickCardModel {
            id: "widget.audio",
            icon: Icon::Sound,
            title: "音频".to_string(),
            primary: if audio_reason.is_some() {
                "不可用".to_string()
            } else {
                audio_primary
            },
            status: Some(audio_status),
            secondary: if audio_reason.is_some() {
                None
            } else {
                audio_secondary
            },
            volume_percent: if audio_reason.is_some() {
                None
            } else {
                quick.session_volume_percent
            },
            missing_reason: audio_reason,
        },
        // The read model carries no bluetooth service projection yet, so the
        // card keeps its declared slot with a reason (AC-204) instead of
        // showing a fabricated "on" state.
        QuickCardModel {
            id: "widget.bluetooth",
            icon: Icon::Remote,
            title: "蓝牙".to_string(),
            primary: "不可用".to_string(),
            status: None,
            secondary: None,
            volume_percent: None,
            missing_reason: Some(bluetooth_reason),
        },
        QuickCardModel {
            id: "widget.do-not-disturb",
            icon: Icon::Moon,
            title: "勿扰".to_string(),
            primary: if dnd_manual {
                "已开启".to_string()
            } else {
                "已关闭".to_string()
            },
            status: Some(if dnd_manual { "勿扰中" } else { "正常" }.to_string()),
            secondary: Some(
                if dnd_manual {
                    "静默通知"
                } else {
                    "允许横幅"
                }
                .to_string(),
            ),
            volume_percent: None,
            missing_reason: dnd_reason,
        },
        QuickCardModel {
            id: "widget.brightness",
            icon: Icon::Screen,
            title: "亮度".to_string(),
            primary: if brightness_reason.is_some() {
                "不可用".to_string()
            } else {
                brightness_primary
            },
            status: Some(brightness_status),
            secondary: if brightness_reason.is_some() {
                None
            } else {
                brightness.as_ref().map(|brightness| {
                    match quick::brightness_write_reason(brightness) {
                        Some(reason) => format!("{} · {reason}", brightness.output_name),
                        None => brightness.output_name.clone(),
                    }
                })
            },
            volume_percent: None,
            missing_reason: brightness_reason,
        },
        QuickCardModel {
            id: "widget.capture",
            icon: Icon::Camera,
            title: "捕获".to_string(),
            primary: capture_primary,
            status: Some(capture_status),
            secondary: capture_secondary,
            volume_percent: None,
            missing_reason: capture_reason,
        },
    ]
}

fn audio_card_actions(app: &AppState, state: &Rc<RefCell<AppState>>) -> Option<GtkBox> {
    let quick = app.controller.quick_snapshot()?;
    let row = horizontal(4);
    row.set_widget_name("quick-audio-actions");
    row.set_halign(Align::Start);
    let enabled = !quick.audio.routes.is_empty();
    let disabled_reason = (!enabled).then_some("没有可用的音频路由");
    let devices = button(
        state,
        "设备",
        "音频设备",
        "打开音频设备选择子层",
        "quick-audio-devices",
        &["quick-card-action"],
        enabled,
        disabled_reason,
        |app| {
            app.local_error = None;
            app.controller.open_audio_devices();
        },
    );
    row.append(&devices);
    Some(row)
}

fn capture_card_actions(app: &AppState, state: &Rc<RefCell<AppState>>) -> Option<GtkBox> {
    let quick = app.controller.quick_snapshot()?;
    let capture = &quick.capture;
    let capture_state = app.controller.capture_state();
    let row = horizontal(4);
    row.set_widget_name("quick-capture-actions");
    row.set_halign(Align::Start);

    let screenshot_disabled = match &capture.screenshot_capability {
        CaptureCapability::Disabled(reason) => Some(reason.as_str()),
        CaptureCapability::Available => {
            (capture.screenshot_attempt == CaptureAttempt::Selecting).then_some("正在选择截图目标")
        }
    };
    let screenshot = button(
        state,
        "截图",
        "屏幕截图",
        "向 Portal 发起屏幕截图",
        "quick-screenshot",
        &["quick-card-action"],
        screenshot_disabled.is_none(),
        screenshot_disabled,
        |app| {
            app.local_error = None;
            if let Err(reason) = app.controller.request_screenshot() {
                app.local_error = Some(reason);
            }
        },
    );
    row.append(&screenshot);

    let recording_active = matches!(
        capture.recording.state,
        RecordingState::Recording | RecordingState::StopPending | RecordingState::Stopping
    );
    if recording_active {
        let stop_disabled = if capture_state.stop_pending.is_some()
            || matches!(
                capture.recording.state,
                RecordingState::StopPending | RecordingState::Stopping
            ) {
            Some("正在等待停止确认")
        } else if !matches!(capture.recording.state, RecordingState::Recording) {
            Some("当前不能停止录屏")
        } else {
            None
        };
        let stop = button(
            state,
            "停止",
            "停止录屏",
            "停止当前屏幕录制并等待回执",
            "quick-stop-recording",
            &["quick-card-action"],
            stop_disabled.is_none(),
            stop_disabled,
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.stop_recording() {
                    app.local_error = Some(reason);
                }
            },
        );
        row.append(&stop);
    } else {
        let record_disabled = match &capture.recording_capability {
            CaptureCapability::Disabled(reason) => Some(reason.as_str()),
            CaptureCapability::Available => match capture.recording.state {
                RecordingState::Idle | RecordingState::Stopped | RecordingState::Failed(_) => None,
                RecordingState::Starting => Some("录制状态正在变化"),
                RecordingState::Recording
                | RecordingState::Stopping
                | RecordingState::StopPending => Some("已在录制中"),
            },
        };
        let record = button(
            state,
            "录屏",
            "开始录屏",
            "向 Portal 发起屏幕录制",
            "quick-record",
            &["quick-card-action"],
            record_disabled.is_none(),
            record_disabled,
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.request_recording() {
                    app.local_error = Some(reason);
                }
            },
        );
        row.append(&record);
    }

    if capture.screenshot_attempt == CaptureAttempt::Completed
        && capture.screenshot_result.is_some()
    {
        let open = button(
            state,
            "打开",
            "打开截图",
            "打开已保存的截图结果",
            "quick-open-screenshot",
            &["quick-card-action"],
            true,
            None,
            |app| {
                app.local_error = None;
                if let Err(reason) = app.controller.open_screenshot() {
                    app.local_error = Some(reason);
                }
            },
        );
        row.append(&open);
    }

    Some(row)
}

fn quick_card_widget(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
    card: &QuickCardModel,
    placement: &capabilities::QuickCardPlacement,
    palette: &contrast::ThemePalette,
) -> GtkBox {
    let content = &placement.content;
    let cell = GtkBox::new(Orientation::Vertical, 1);
    cell.add_css_class("quick-card");
    cell.set_widget_name(&format!("quick-card:{}", card.id));
    cell.set_accessible_role(AccessibleRole::Group);
    cell.set_size_request(
        placement.allocation.logical.width.round() as i32,
        placement.allocation.logical.height.round() as i32,
    );
    cell.set_halign(Align::Center);
    cell.set_valign(Align::Start);
    cell.set_overflow(gtk4::Overflow::Hidden);
    if let Some(reason) = &card.missing_reason {
        cell.add_css_class("quick-card-placeholder");
        cell.append(&icons::icon_widget(card.icon, 20, palette.warning_text));
        let reason_label = label(reason, &["quick-card-reason"], true);
        reason_label.set_lines(2);
        reason_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        reason_label.set_max_width_chars(24);
        cell.append(&reason_label);
        let accessible = format!("{} · {}", card.title, reason);
        cell.update_property(&[Property::Label(&accessible), Property::Description(reason)]);
        return cell;
    }
    let brightness = if card.id == "widget.brightness" {
        brightness_for_trigger(app)
    } else {
        None
    };
    let editing = brightness
        .as_ref()
        .filter(|brightness| {
            app.brightness_editing.as_deref() == Some(brightness.output_id.as_str())
        })
        .map(|brightness| brightness.output_id.clone());
    if let Some(output) = &editing {
        // C-67 detail lives inside the card: the field, the readback and the
        // pending/notice text replace the status lines while it is open. The
        // scroller bounds the detail so a focused field stays reachable
        // without stretching the homogeneous grid row.
        let body = vertical(2);
        body.set_widget_name("quick-brightness-detail-body");
        if let Some(detail) =
            brightness_card_detail(app, sdk, placement.allocation.logical.width - 22.0)
        {
            body.append(&detail);
        }
        if let Some(actions) = brightness_card_actions(app, state, output.as_str()) {
            body.append(&actions);
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .min_content_width(0)
            .min_content_height(0)
            .propagate_natural_width(false)
            .propagate_natural_height(false)
            .build();
        scroller.set_widget_name("quick-brightness-detail-scroll");
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&body));
        cell.append(&scroller);
        let accessible = format!("{} · {}", card.title, card.primary);
        cell.update_property(&[Property::Label(&accessible)]);
        return cell;
    }
    let header = horizontal(6);
    header.set_halign(Align::Start);
    header.append(&icons::icon_widget(card.icon, 20, palette.accent));
    if content.show_title {
        let title_label = label(&card.title, &["quick-card-title"], false);
        title_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        header.append(&title_label);
    }
    cell.append(&header);
    if content.show_primary {
        let primary = label(
            &card.primary,
            &["quick-card-primary"],
            !content.primary_single_line,
        );
        primary.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        cell.append(&primary);
    }
    if content.volume_control {
        if let Some(volume) = card.volume_percent {
            let meter = LevelBar::builder()
                .min_value(0.0)
                .max_value(100.0)
                .value(f64::from(volume))
                .mode(LevelBarMode::Continuous)
                .build();
            meter.set_widget_name("quick-volume");
            meter.add_css_class("quick-volume");
            meter.set_hexpand(true);
            meter.set_size_request(-1, 8);
            meter.update_property(&[
                Property::Label(&volume_accessible_label(volume)),
                Property::Description("只读：来自当前会话音量投影"),
            ]);
            cell.append(&meter);
        }
    }
    if card.id == "widget.audio" {
        if let Some(actions) = audio_card_actions(app, state) {
            cell.append(&actions);
        }
    }
    if card.id == "widget.capture" {
        if let Some(actions) = capture_card_actions(app, state) {
            cell.append(&actions);
        }
    }
    if card.id == "widget.brightness" && content.show_status_label {
        if let Some(status) = &card.status {
            let row = horizontal(4);
            row.set_widget_name("quick-brightness-status-row");
            row.set_halign(Align::Start);
            let status_label = label(status, &["quick-card-status"], false);
            status_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row.append(&status_label);
            if let Some(brightness) = &brightness {
                if quick::brightness_write_reason(brightness).is_none() {
                    if let Some(actions) =
                        brightness_card_actions(app, state, brightness.output_id.as_str())
                    {
                        row.append(&actions);
                    }
                }
            }
            cell.append(&row);
        }
    } else if content.show_status_label
        && ((card.id != "widget.capture" && card.id != "widget.audio") || content.show_secondary)
    {
        if let Some(status) = &card.status {
            let status_label = label(status, &["quick-card-status"], false);
            status_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            cell.append(&status_label);
        }
    }
    if content.show_secondary {
        if let Some(extra) = &card.secondary {
            let extra_label = label(extra, &["quick-card-secondary"], false);
            extra_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            cell.append(&extra_label);
        }
    }
    let mut accessible_parts = vec![card.title.clone(), card.primary.clone()];
    if let Some(status) = &card.status {
        accessible_parts.push(status.clone());
    }
    if let Some(extra) = &card.secondary {
        accessible_parts.push(extra.clone());
    }
    let accessible = accessible_parts.join(" · ");
    cell.update_property(&[Property::Label(&accessible)]);
    cell
}

fn brightness_card_actions(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    output_id: &str,
) -> Option<GtkBox> {
    let row = horizontal(4);
    row.set_widget_name("quick-brightness-actions");
    row.set_halign(Align::Start);
    if app.brightness_editing.as_deref() == Some(output_id) {
        let done = button(
            state,
            "完成",
            "完成亮度调整",
            "收起亮度调整详情",
            "quick-brightness-done",
            &["quick-card-action"],
            true,
            None,
            |app| {
                app.brightness_editing = None;
                app.focus_override = Some("focus:quick-brightness-adjust".into());
            },
        );
        row.append(&done);
    } else {
        let output = output_id.to_string();
        let adjust = button(
            state,
            "调整",
            "调整亮度",
            "在此亮度卡内调整当前输出",
            "quick-brightness-adjust",
            &["quick-card-action"],
            true,
            None,
            move |app| {
                app.brightness_return_offset =
                    super::widget_by_name(app.root.upcast_ref(), "quick-scroll")
                        .and_then(|widget| widget.downcast::<gtk4::ScrolledWindow>().ok())
                        .map(|scroller| scroller.vadjustment().value());
                app.brightness_editing = Some(output.clone());
            },
        );
        row.append(&adjust);
    }
    Some(row)
}

fn brightness_card_detail(
    app: &AppState,
    sdk: &mut Vec<SdkBinding>,
    card_width: f64,
) -> Option<GtkBox> {
    let brightness = brightness_for_trigger(app)?;
    let brightness_state = app.controller.brightness_state();
    let body = vertical(2);
    body.set_widget_name("quick-brightness-detail");
    body.set_size_request(card_width.max(0.0).round() as i32, -1);
    let read_authorized = brightness.read_authorized;
    let write_reason = quick::brightness_write_reason(&brightness);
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
        value: read_authorized.then(|| brightness.value_percent.to_string()),
        availability: match &write_reason {
            Some(reason) => SdkAvailability::Disabled {
                reason: format!("只读不可写：{reason}"),
            },
            None => SdkAvailability::Enabled,
        },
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
        controls::sdk_theme(app.theme),
        app.config.reduced_motion,
    ) {
        if let Some(entry) = entry_in(&widget) {
            entry.set_width_chars(6);
            entry.set_max_width_chars(6);
            entry.set_focusable(true);
        }
        body.append(&widget);
    }
    if let Some(display) = quick::BrightnessState::display_value(&brightness, brightness_state) {
        let readback = label(&display, &["quick-card-secondary"], false);
        readback.set_widget_name("quick-brightness-readback");
        body.append(&readback);
    }
    if let Some(error) = &brightness_state.error {
        let error_label = message(error, "error");
        error_label.set_widget_name("quick-brightness-error");
        body.append(&error_label);
    }
    if let Some(notice) = &brightness_state.notice {
        let notice_label = message(notice, "info");
        notice_label.set_widget_name("quick-brightness-notice");
        body.append(&notice_label);
    }
    Some(body)
}

fn entry_in(widget: &gtk4::Widget) -> Option<gtk4::Entry> {
    if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
        return Some(entry.clone());
    }
    let mut child = widget.first_child();
    while let Some(candidate) = child {
        if let Some(found) = entry_in(&candidate) {
            return Some(found);
        }
        child = candidate.next_sibling();
    }
    None
}

/// The C-213 root popup content: six status cards in one or two columns,
/// judged from the actual popup frame. All-missing triggers degrade to a
/// read-only reason panel instead of dropping the entry (AC-204).
pub fn build_quick_root(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    sdk: &mut Vec<SdkBinding>,
    popup: Size,
) -> GtkBox {
    let palette = contrast::palette(app.theme);
    let root = vertical(0);
    root.set_widget_name("shell2-quick-root");
    root.set_size_request(popup.width.round() as i32, popup.height.round() as i32);
    root.set_hexpand(true);
    root.set_vexpand(true);
    let cards = quick_cards(app);
    if cards.is_empty() {
        root.append(&message("正在读取快捷设置。", "info"));
        return root;
    }
    let layout = capabilities::quick_root_layout(popup);
    let rows = (cards.len() as u32).div_ceil(layout.columns.max(1));
    let content_width = (popup.width - 2.0 * capabilities::QUICK_ROOT_PADDING).max(0.0);
    let content_height = f64::from(rows) * layout.card_height
        + f64::from(rows.saturating_sub(1)) * capabilities::QUICK_ROOT_GAP;
    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .min_content_width(0)
        .min_content_height(0)
        .propagate_natural_width(false)
        .propagate_natural_height(false)
        .build();
    scroller.set_widget_name("quick-scroll");
    scroller.set_hexpand(true);
    scroller.set_vexpand(true);
    scroller.set_margin_top(capabilities::QUICK_ROOT_PADDING as i32);
    scroller.set_margin_bottom(capabilities::QUICK_ROOT_PADDING as i32);
    scroller.set_margin_start(capabilities::QUICK_ROOT_PADDING as i32);
    scroller.set_margin_end(capabilities::QUICK_ROOT_PADDING as i32);
    let grid = Grid::new();
    grid.set_widget_name("quick-grid");
    grid.set_column_spacing(capabilities::QUICK_ROOT_GAP as u32);
    grid.set_row_spacing(capabilities::QUICK_ROOT_GAP as u32);
    grid.set_column_homogeneous(true);
    grid.set_row_homogeneous(true);
    grid.set_hexpand(true);
    grid.set_size_request(content_width.round() as i32, content_height.round() as i32);
    for (index, card) in cards.iter().enumerate() {
        let placement = layout.allocate_card(
            index,
            Some(Size::new(240.0, 160.0)),
            card.missing_reason.clone(),
        );
        let slot = GtkBox::new(Orientation::Vertical, 0);
        slot.set_widget_name(&format!("quick-slot:{}", placement.id));
        slot.set_hexpand(true);
        slot.set_vexpand(true);
        slot.set_halign(Align::Fill);
        slot.set_valign(Align::Fill);
        slot.set_size_request(
            layout.card_width.round() as i32,
            layout.card_height.round() as i32,
        );
        let widget = quick_card_widget(app, state, sdk, card, &placement, &palette);
        slot.append(&widget);
        grid.attach(&slot, placement.column as i32, placement.row as i32, 1, 1);
    }
    scroller.set_child(Some(&grid));
    root.append(&scroller);
    root
}

/// AC-204: all three trigger projections (network, sound, battery) missing
/// degrades the entry to the read-only reason panel instead of dropping it.
/// When a formal assembly is active, this is decided solely by the Core
/// per-output `TriggerProjection`, never by whether `QuickSnapshot` is empty.
pub fn quick_all_missing_reason(app: &AppState) -> Option<String> {
    let binding = current_trigger_binding(app);
    quick_all_missing_reason_for_surface(app, binding.as_ref())
}

/// AC-204: when all three trigger projections are missing the entry keeps a
/// 40×40 placeholder and opens a read-only reason panel.
pub fn build_quick_all_missing_panel(
    app: &AppState,
    state: &Rc<RefCell<AppState>>,
    reason: &str,
) -> GtkBox {
    let surface = app.allocated_surface_size();
    let allocation = QUICK_ALL_MISSING_PANEL.recommended(surface);
    let content = capabilities::quick_all_missing_content(&allocation);
    let panel = GtkBox::new(Orientation::Vertical, 0);
    panel.set_widget_name("shell2-quick-all-missing");
    panel.add_css_class("quick-all-missing");
    panel.set_size_request(
        (allocation.logical.width - 24.0).max(0.0).round() as i32,
        (allocation.logical.height - 24.0).max(0.0).round() as i32,
    );
    panel.set_halign(Align::Center);
    panel.set_valign(Align::Center);
    let body = vertical(6);
    if content.shows_reason {
        body.append(&section_title("快捷设置暂不可用"));
        body.append(&message(reason, "warning"));
    }
    body.append(&secondary("只读原因面板 · 恢复服务后自动回到六卡布局"));
    body.append(&button(
        state,
        "返回桌面",
        "返回桌面",
        "关闭占位并返回桌面",
        "shell2-quick-missing-back",
        &["plain-button"],
        true,
        None,
        |app| {
            app.local_error = None;
            app.controller.back();
        },
    ));
    if content.scrolls {
        let scroller = scroll(&body, allocation.logical.height as i32);
        scroller.set_widget_name("quick-all-missing-scroll");
        scroller.set_vexpand(true);
        panel.append(&scroller);
    } else {
        panel.append(&body);
    }
    panel
}

/// AC-208 visible surface: a two-output topology where one output is
/// disconnected and reconnected. Surfaces bound to the revoked output are
/// dropped immediately and rebuilt on reconnect under their stable IDs
/// (C-208); the other output never migrates seats.
pub fn build_output_recovery(state: &Rc<RefCell<AppState>>) -> GtkBox {
    let root = vertical(8);
    root.set_widget_name("shell2-output-recovery");
    root.append(&section_title("多输出断屏与重接 · SCN-208"));

    let document = luwe_shell_core::architecture::config::windows_default_layout();
    let mut runtime = MultiOutputRuntime::new("seat0", document);
    let topology = luwe_shell_core::architecture::runtime::SeatTopology {
        seat_id: "seat0".to_string(),
        current_output: Some("HDMI-A-1".to_string()),
        primary_output: Some("HDMI-A-1".to_string()),
        outputs: vec![
            luwe_shell_core::architecture::runtime::OutputTopology {
                output_id: "HDMI-A-1".to_string(),
                enabled: true,
                authorized: true,
                current_workspace: Some("ws-1".to_string()),
                workspaces: vec!["ws-1".to_string()],
            },
            luwe_shell_core::architecture::runtime::OutputTopology {
                output_id: "DP-1".to_string(),
                enabled: true,
                authorized: true,
                current_workspace: Some("ws-1".to_string()),
                workspaces: vec!["ws-1".to_string()],
            },
        ],
    };
    let delta = runtime.apply_topology(topology.clone(), 1);
    root.append(&body(&format!(
        "双输出接入 · 创建实例 {}",
        delta.created.len()
    )));

    let disconnected = SeatTopology {
        outputs: vec![topology.outputs[0].clone()],
        ..topology.clone()
    };
    let delta = runtime.apply_topology(disconnected, 2);
    root.append(&message(
        &format!("断屏 DP-1 · 撤销表面/占位/命中 {} 处", delta.revoked.len()),
        "warning",
    ));

    let mut facts = CoreFacts::new("seat0", 2);
    let delta = runtime.apply_topology(topology, 3);
    let fact = EnvironmentFact {
        seat_id: "seat0".to_string(),
        output_id: "DP-1".to_string(),
        workspace_id: "ws-1".to_string(),
        window_id: Some("window.tasks".to_string()),
        generation: 3,
        revision: 1,
    };
    let outcome = facts.accept_fact(&fact);
    root.append(&body(&format!(
        "重接 DP-1 · 按原稳定 ID 恢复 {} 个实例 · generation {} · 回执 {outcome:?}",
        delta.created.len(),
        facts.generation()
    )));
    root.append(&secondary(
        "旧 generation、跨 Seat 与失效目标的输入不改活动状态。",
    ));
    root.append(&button(
        state,
        "返回桌面",
        "返回桌面",
        "关闭恢复视图并返回桌面",
        "shell2-output-recovery-back",
        &["plain-button"],
        true,
        None,
        |_| {},
    ));
    root
}

/// The 2.0 surfaces share the editor session so Playground previews mirror
/// the editor's working snapshot without ever writing it back.
pub struct Shell2State {
    pub editor: EditorSession,
    pub playground: Option<PlaygroundSession>,
    pub editor_visible: bool,
    pub playground_visible: bool,
    pub saved_profile: UserProfile,
    pub status: Option<String>,
}

impl Shell2State {
    pub fn from_profile(profile: UserProfile) -> Result<Self, String> {
        let editor = EditorSession::open(profile.clone())?;
        Ok(Self {
            editor,
            playground: None,
            editor_visible: false,
            playground_visible: false,
            saved_profile: profile,
            status: None,
        })
    }

    pub fn new() -> Self {
        Self::from_profile(UserProfile::default())
            .expect("bundled windows-default layout must open in the editor")
    }
}

impl Default for Shell2State {
    fn default() -> Self {
        Self::new()
    }
}

fn task_item_tier_label(width: f64, scale: f64) -> String {
    let allocation =
        capabilities::TASK_ITEM.allocate(Size::new(width, 40.0), Size::new(4096.0, 40.0));
    let physical = capabilities::UnitCapability::physical(allocation.logical, scale);
    let tier = if allocation.wide {
        "宽 ≥ 88 · 图标加标签"
    } else {
        "宽 < 88 · 仅图标"
    };
    format!(
        "任务项 {}×{}\n{}\n输出缩放 {}% · 物理 {}×{}",
        allocation.logical.width as i32,
        allocation.logical.height as i32,
        tier,
        (scale * 100.0) as i32,
        physical.width as i32,
        physical.height as i32
    )
}

fn task_item_preview() -> GtkBox {
    let row = horizontal(12);
    row.set_hexpand(true);
    row.set_halign(Align::Center);
    for (label_text, width, scale) in [("输出 A", 80.0, 1.0), ("输出 B", 88.0, 1.5)] {
        let cell = vertical(4);
        cell.add_css_class("card");
        cell.set_size_request(200, 132);
        cell.append(&label(label_text, &["secondary"], false));
        let preview = label(&task_item_tier_label(width, scale), &[], true);
        preview.set_justify(gtk4::Justification::Center);
        cell.append(&preview);
        row.append(&cell);
    }
    row
}

fn editor_toolbar(state: &Rc<RefCell<AppState>>) -> GtkBox {
    let bar = horizontal(8);
    bar.set_halign(Align::Start);
    for (name, action) in [
        ("复制", "copy"),
        ("删除", "delete"),
        ("撤销", "undo"),
        ("重做", "redo"),
        ("导出", "export"),
        ("拆分任务栏", "split-taskbar"),
        ("另存预设", "save-preset"),
        ("默认 64/80", "preset-default"),
        ("兼容 48/48", "preset-compat"),
    ] {
        let button = button(
            state,
            name,
            &format!("编辑器{name}"),
            "按 C-204/AC-207 在事务中编辑布局",
            &format!("editor-{action}"),
            &["plain-button"],
            true,
            None,
            move |app| {
                if app.shell2.is_none() {
                    return;
                }
                if action == "split-taskbar" {
                    let outcome =
                        apply_split_taskbar_transaction(app).map_err(|errors| errors.join("；"));
                    if let Some(shell2) = &mut app.shell2 {
                        shell2.status = Some(match outcome {
                            Ok(text) => text,
                            Err(errors) => errors,
                        });
                    }
                    return;
                }
                let Some(shell2) = &mut app.shell2 else {
                    return;
                };
                let outcome: Result<String, String> = match action {
                    "copy" => shell2
                        .editor
                        .copy_object("window.tasks")
                        .map(|id| format!("已复制为 {id}"))
                        .map_err(|errors| errors.join("；")),
                    "delete" => shell2
                        .editor
                        .delete_object("widget.launcher-trigger")
                        .map(|_| "已删除".to_string())
                        .map_err(|errors| errors.join("；")),
                    "undo" => {
                        if shell2.editor.undo() {
                            Ok("已撤销".to_string())
                        } else {
                            Err("没有可撤销的步骤".to_string())
                        }
                    }
                    "redo" => {
                        if shell2.editor.redo() {
                            Ok("已重做".to_string())
                        } else {
                            Err("没有可重做的步骤".to_string())
                        }
                    }
                    "export" => shell2
                        .editor
                        .export_toml()
                        .map(|text| format!("已导出 {} 字节", text.len())),
                    "save-preset" => shell2
                        .editor
                        .save_as_preset("preset.working-copy")
                        .map(|_| "已另存预设 preset.working-copy".to_string())
                        .map_err(|errors| errors.join("；")),
                    "preset-default" => shell2
                        .editor
                        .switch_layout(WINDOWS_DEFAULT_LAYOUT_ID)
                        .map(|_| format!("已切换预设 {WINDOWS_DEFAULT_LAYOUT_ID}"))
                        .map_err(|errors| errors.join("；")),
                    "preset-compat" => shell2
                        .editor
                        .switch_layout(WINDOWS_COMPAT_LAYOUT_ID)
                        .map(|_| format!("已切换预设 {WINDOWS_COMPAT_LAYOUT_ID}"))
                        .map_err(|errors| errors.join("；")),
                    _ => Ok(format!("{name}在当前范围不可用")),
                };
                shell2.status = Some(match outcome {
                    Ok(text) => text,
                    Err(errors) => errors,
                });
            },
        );
        bar.append(&button);
    }
    bar
}

fn diagnostics_block(
    widget_name: &str,
    diagnostics: &[String],
    status: Option<&str>,
    empty_text: &str,
) -> GtkBox {
    let block = vertical(4);
    block.set_widget_name(widget_name);
    if diagnostics.is_empty() {
        block.append(&secondary(empty_text));
    } else {
        for diagnostic in diagnostics {
            block.append(&message(&format!("诊断 · {diagnostic}"), "warning"));
        }
    }
    if let Some(status) = status {
        block.append(&message(status, "info"));
    }
    block
}

fn editor_diagnostics(app: &AppState) -> GtkBox {
    let shell2 = app.shell2.as_ref();
    let block = diagnostics_block(
        "editor-diagnostics",
        shell2
            .map(|state| state.editor.diagnostics())
            .unwrap_or(&[]),
        shell2.and_then(|state| state.status.as_deref()),
        "约束与诊断：当前布局通过 C-209 校验。",
    );
    if let Some(error) = &app.profile_file.error {
        block.prepend(&message(&format!("配置未加载：{error}"), "error"));
    }
    block
}

fn playground_diagnostics(app: &AppState) -> GtkBox {
    let shell2 = app.shell2.as_ref();
    diagnostics_block(
        "playground-diagnostics",
        shell2
            .and_then(|state| state.playground.as_ref())
            .map(|session| session.diagnostics.as_slice())
            .unwrap_or(&[]),
        shell2.and_then(|state| state.status.as_deref()),
        "Playground 诊断：当前模拟预览通过校验。",
    )
}

fn side_rail(
    title: &str,
    widget_name: &str,
    width: f64,
    show_text: bool,
    entries: &[(Icon, &str)],
    palette: &contrast::ThemePalette,
) -> GtkBox {
    let rail = GtkBox::new(Orientation::Vertical, 6);
    rail.set_widget_name(widget_name);
    rail.add_css_class("editor-rail");
    rail.set_size_request(width.round() as i32, -1);
    rail.set_valign(Align::Fill);
    rail.set_hexpand(false);
    if show_text {
        rail.append(&section_title(title));
    }
    for (index, (icon, text)) in entries.iter().enumerate() {
        let row = horizontal(8);
        row.set_size_request(-1, 36);
        if index == 0 {
            row.add_css_class("list-row");
        }
        let color = if index == 0 {
            palette.accent
        } else {
            palette.secondary_text
        };
        row.append(&icons::icon_widget(*icon, 20, color));
        if show_text {
            let text_label = label(text, &["row-title"], false);
            text_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            row.append(&text_label);
        } else {
            row.set_tooltip_text(Some(text));
        }
        rail.append(&row);
    }
    rail
}

fn playground_session_facts(app: &AppState) -> GtkBox {
    let block = vertical(4);
    block.set_widget_name("playground-tools");
    block.add_css_class("card");
    block.set_hexpand(true);
    let Some(session) = app
        .shell2
        .as_ref()
        .and_then(|state| state.playground.as_ref())
    else {
        block.append(&message("尚未从编辑器打开 Playground 会话。", "info"));
        return block;
    };
    block.append(&section_title("会话布局与模拟状态"));
    let orientation = match session.orientation {
        PlaygroundOrientation::Horizontal => "横向",
        PlaygroundOrientation::Vertical => "纵向",
    };
    block.append(&body(&format!(
        "布局 {} · 方向 {orientation} · 视口 {}×{}",
        session.preview_layout().layout_id,
        session.viewport.0,
        session.viewport.1
    )));
    let window_state = match session.window_state {
        SimulatedWindowState::Normal => "普通",
        SimulatedWindowState::Maximized => "最大化",
        SimulatedWindowState::Fullscreen => "全屏",
    };
    block.append(&secondary(&format!(
        "窗口状态 {window_state} · 主题 {}",
        session.simulated_theme
    )));
    let outputs = session
        .simulated_outputs
        .iter()
        .map(|(id, scale)| format!("{id} {:.0}%", scale * 100.0))
        .collect::<Vec<_>>()
        .join(" / ");
    block.append(&secondary(&format!("模拟输出 {outputs}")));
    block.append(&secondary(&format!(
        "模拟回执 {} 条 · 热重载 {} 次",
        session.simulated_receipts.len(),
        session.hot_reload_count
    )));
    block
}

/// `window.settings-editor` at the frozen C-216 breakpoints: the navigation
/// collapses to a 64 px icon rail below 1120 px of actual width, and the
/// preview/property panes stack vertically below 720 px of actual height.
pub fn build_settings_editor(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let allocation = SETTINGS_EDITOR.recommended(app.allocated_surface_size());
    let content = capabilities::settings_editor_content(&allocation);
    let palette = contrast::palette(app.theme);
    let root = horizontal(10);
    root.set_widget_name("shell2-settings-editor");
    root.set_accessible_role(AccessibleRole::Group);
    root.update_property(&[Property::Label("桌面布局编辑器")]);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.set_halign(Align::Fill);
    root.set_valign(Align::Fill);

    root.append(&side_rail(
        "布局",
        "editor-nav-rail",
        content.nav_rail_width,
        content.nav_text,
        &[
            (Icon::Grid, "布局"),
            (Icon::Doc, "窗口"),
            (Icon::Folder, "分组"),
            (Icon::Settings, "组件"),
            (Icon::List, "弹层"),
            (Icon::Copy, "预设"),
        ],
        &palette,
    ));

    let main = vertical(10);
    main.set_hexpand(true);
    main.set_vexpand(true);

    let header = horizontal(10);
    header.append(&title("桌面布局编辑器"));
    header.append(&secondary(&format!(
        "{}  ·  {} · {}",
        allocation.hit(),
        if content.nav_text {
            "240 宽带文字导航"
        } else {
            "64 图标导航"
        },
        if content.panes_stacked {
            "预览与属性上下分区"
        } else {
            "预览与属性左右并列"
        }
    )));
    main.append(&header);
    main.append(&editor_toolbar(state));

    let panes = if content.panes_stacked {
        vertical(12)
    } else {
        horizontal(12)
    };
    panes.set_widget_name("editor-panes");
    panes.set_vexpand(true);
    let preview = vertical(8);
    preview.set_widget_name("editor-preview");
    preview.add_css_class("card");
    preview.set_hexpand(true);
    preview.append(&section_title(&format!(
        "预览 · {}",
        app.shell2
            .as_ref()
            .map(|shell2| shell2.editor.working().layout_id.as_str())
            .unwrap_or("当前布局")
    )));
    preview.append(&task_item_preview());
    preview.append(&secondary(
        "输出缩放只影响物理像素。80×40 在 150% 下为物理 120×60，仍仅显示图标。",
    ));
    panes.append(&preview);

    let properties = vertical(6);
    properties.set_widget_name("editor-properties");
    properties.add_css_class("card");
    if !content.panes_stacked {
        properties.set_size_request(240, -1);
    }
    properties.append(&section_title("属性 · 任务项"));
    properties.append(&body("逻辑外框 88 × 40"));
    properties.append(&body("宽断点 88"));
    properties.append(&secondary("widget.task-manager"));
    properties.append(&spacer());
    panes.append(&properties);
    if content.content_scrolls {
        let content_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .min_content_height(0)
            .propagate_natural_height(false)
            .build();
        content_scroll.set_widget_name("editor-content-scroll");
        content_scroll.set_vexpand(true);
        content_scroll.set_child(Some(&panes));
        main.append(&content_scroll);
    } else {
        main.append(&panes);
    }

    main.append(&editor_diagnostics(app));

    let save_as_entry = gtk4::Entry::new();
    save_as_entry.set_placeholder_text(Some("另存新配置路径（不会覆盖已有文件）"));
    save_as_entry.set_text(&app.save_as_path);
    save_as_entry.set_width_chars(28);
    save_as_entry.set_widget_name("focus:editor-save-as-path");
    save_as_entry.set_accessible_role(AccessibleRole::TextBox);
    save_as_entry.update_property(&[Property::Label("另存新配置路径")]);
    let state_for_path = Rc::clone(state);
    save_as_entry.connect_changed(move |entry| {
        state_for_path.borrow_mut().save_as_path = entry.text().to_string();
    });
    main.append(&save_as_entry);

    let footer = horizontal(8);
    footer.set_halign(Align::End);
    footer.append(&button(
        state,
        "工具 › Playground",
        "工具 › Playground",
        "打开临时预览，不写当前布局",
        "editor-open-playground",
        &["plain-button"],
        true,
        None,
        |app| {
            if let Some(shell2) = &mut app.shell2 {
                let session = shell2.editor.open_playground();
                shell2.playground = Some(session);
                shell2.playground_visible = true;
                shell2.status = Some("已打开 Playground 临时预览".to_string());
            }
        },
    ));
    footer.append(&button(
        state,
        "放弃",
        "放弃草稿",
        "丢弃未保存的编辑",
        "editor-discard",
        &["plain-button"],
        true,
        None,
        |app| {
            if let Some(shell2) = &mut app.shell2 {
                shell2.editor.discard();
                shell2.status = Some("已放弃草稿".to_string());
            }
        },
    ));
    footer.append(&button(
        state,
        "关闭",
        "关闭布局编辑器",
        "返回已装配的桌面视图",
        "editor-close",
        &["plain-button"],
        true,
        None,
        |app| {
            if let Some(shell2) = &mut app.shell2 {
                shell2.editor_visible = false;
                shell2.playground_visible = false;
                shell2.playground = None;
            }
        },
    ));
    let save_allowed = app.profile_file.ordinary_save_allowed();
    footer.append(&button(
        state,
        "重新加载",
        "重新加载原配置",
        "修复原文件后重新读取并通过校验",
        "editor-reload",
        &["plain-button"],
        app.profile_file.path.is_some(),
        None,
        |app| {
            let Some(path) = app.profile_file.path.clone() else {
                return;
            };
            let reloaded = formal::load_profile_from_path(Some(path));
            if let Some(error) = reloaded.error.clone() {
                app.profile_file = reloaded;
                if let Some(shell2) = &mut app.shell2 {
                    shell2.status = Some(error);
                }
                return;
            }
            match install_profile(app, reloaded) {
                Ok(()) => {
                    if let Some(shell2) = &mut app.shell2 {
                        shell2.status = Some("已重新加载配置".to_string());
                    }
                }
                Err(errors) => {
                    let error = errors.join("；");
                    app.profile_file = formal::ProfileLoad::unreadable(
                        app.profile_file.path.clone(),
                        error.clone(),
                    );
                    if let Some(shell2) = &mut app.shell2 {
                        shell2.status = Some(error);
                    }
                }
            }
        },
    ));
    footer.append(&button(
        state,
        "另存新配置",
        "另存新配置",
        "把当前差异写到不存在的新路径，不覆盖原文件",
        "editor-save-as",
        &["plain-button"],
        true,
        None,
        |app| {
            let new_path = app.save_as_path.trim().to_string();
            if new_path.is_empty() {
                if let Some(shell2) = &mut app.shell2 {
                    shell2.status = Some("请输入新的配置路径".to_string());
                }
                return;
            }
            let Some(shell2) = &mut app.shell2 else {
                return;
            };
            let prior_editor = shell2.editor.clone();
            let profile = match shell2.editor.save_differences() {
                Ok(profile) => profile,
                Err(errors) => {
                    shell2.status = Some(errors.join("；"));
                    return;
                }
            };
            let candidate = match formal::prepare(&profile, 1) {
                Ok(candidate) => candidate,
                Err(errors) => {
                    shell2.editor = prior_editor;
                    shell2.status = Some(errors.join("；"));
                    return;
                }
            };
            let path = std::path::PathBuf::from(&new_path);
            if let Err(error) = formal::write_new_profile(&path, &profile) {
                shell2.editor = prior_editor;
                shell2.status = Some(error);
                return;
            }
            app.assembly = Some(candidate.assembly);
            if let Some(assembly) = &app.assembly {
                formal::apply_assembly(&mut app.controller, assembly);
            }
            app.profile_file = formal::ProfileLoad::loaded(path, profile.clone());
            if let Some(shell2) = &mut app.shell2 {
                shell2.saved_profile = profile;
                shell2.status = Some("已另存新配置".to_string());
            }
        },
    ));
    footer.append(&button(
        state,
        "保存",
        "保存差异",
        "只写与所选预设的差异",
        "editor-save",
        &["action-button"],
        save_allowed,
        (!save_allowed).then_some("配置未加载，不能覆盖原文件；请重新加载或另存新路径"),
        |app| {
            let Some(shell2) = &mut app.shell2 else {
                return;
            };
            if !app.profile_file.ordinary_save_allowed() {
                shell2.status =
                    Some("配置未加载，不能覆盖原文件；请重新加载或另存新路径".to_string());
                return;
            }
            let prior_editor = shell2.editor.clone();
            let profile = match shell2.editor.save_differences() {
                Ok(profile) => profile,
                Err(errors) => {
                    shell2.status = Some(errors.join("；"));
                    return;
                }
            };
            let candidate = match formal::prepare(&profile, 1) {
                Ok(candidate) => candidate,
                Err(errors) => {
                    shell2.editor = prior_editor;
                    shell2.status = Some(errors.join("；"));
                    return;
                }
            };
            let status = app.profile_file.status;
            if let Some(path) = app.profile_file.path.clone() {
                match status {
                    formal::ProfileStatus::Loaded => {
                        if let Err(error) = formal::write_profile(&path, &profile) {
                            shell2.editor = prior_editor;
                            shell2.status = Some(error);
                            return;
                        }
                    }
                    formal::ProfileStatus::Missing => {
                        if path.exists() {
                            let reread = formal::load_profile_from_path(Some(path));
                            let message = match &reread.error {
                                Some(error) => format!("配置已在磁盘出现且无法读取：{error}"),
                                None => {
                                    "配置已在磁盘出现，已读回；请重新加载确认后再保存".to_string()
                                }
                            };
                            app.profile_file = reread;
                            if let Some(shell2) = &mut app.shell2 {
                                shell2.editor = prior_editor;
                                shell2.status = Some(message);
                            }
                            return;
                        }
                        if let Err(error) = formal::write_new_profile(&path, &profile) {
                            shell2.editor = prior_editor;
                            shell2.status = Some(error);
                            return;
                        }
                    }
                    formal::ProfileStatus::Ephemeral => {}
                    formal::ProfileStatus::Unreadable => {
                        shell2.editor = prior_editor;
                        shell2.status =
                            Some("配置未加载，不能覆盖原文件；请重新加载或另存新路径".to_string());
                        return;
                    }
                }
            }
            app.assembly = Some(candidate.assembly);
            if let Some(assembly) = &app.assembly {
                formal::apply_assembly(&mut app.controller, assembly);
            }
            app.profile_file.status = if app.profile_file.path.is_some() {
                formal::ProfileStatus::Loaded
            } else {
                formal::ProfileStatus::Ephemeral
            };
            app.profile_file.profile = profile.clone();
            app.profile_file.error = None;
            let fields =
                profile.overrides.len() + profile.objects.len() + profile.removed_objects.len();
            if let Some(shell2) = &mut app.shell2 {
                shell2.saved_profile = profile;
                shell2.status = Some(format!("已保存布局差异（{fields} 项差异）"));
            }
        },
    ));
    main.append(&footer);
    root.append(&main);
    root
}

/// Builds the live Playground preview surface from the temporary session
/// state. Orientation, viewport dimensions, simulated outputs and window
/// state change the preview widgets and their allocated rectangles directly.
fn build_playground_preview(app: &AppState) -> GtkBox {
    let preview = vertical(8);
    preview.set_widget_name("playground-preview");
    preview.add_css_class("card");
    preview.set_hexpand(true);
    preview.set_vexpand(true);
    preview.append(&section_title("临时预览  /  模拟服务 · 只读"));
    let Some(session) = app
        .shell2
        .as_ref()
        .and_then(|state| state.playground.as_ref())
    else {
        preview.append(&message("尚未从编辑器打开 Playground 会话。", "info"));
        return preview;
    };
    let canvas_orientation = match session.orientation {
        PlaygroundOrientation::Horizontal => Orientation::Horizontal,
        PlaygroundOrientation::Vertical => Orientation::Vertical,
    };
    let canvas = GtkBox::new(canvas_orientation, 8);
    canvas.set_widget_name("playground-preview-canvas");
    canvas.add_css_class("playground-canvas");
    canvas.add_css_class(&format!("playground-theme-{}", session.simulated_theme));
    canvas.set_hexpand(true);
    canvas.set_vexpand(true);

    let output_count = session.simulated_outputs.len().max(1);
    let (frame_w, frame_h) = match session.orientation {
        PlaygroundOrientation::Horizontal => (
            (session.viewport.0 / (4 * output_count as u32)).clamp(156, 360) as i32,
            (session.viewport.1 / 4).clamp(112, 220) as i32,
        ),
        PlaygroundOrientation::Vertical => (
            (session.viewport.0 / 4).clamp(156, 260) as i32,
            (session.viewport.1 / (3 * output_count as u32)).clamp(92, 180) as i32,
        ),
    };
    let taskbar_members: Vec<String> = session
        .preview_layout()
        .object("group.bottom-taskbar")
        .map(|group| {
            group
                .config_str_list("members")
                .into_iter()
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    for (output_id, scale) in &session.simulated_outputs {
        let output_box = vertical(4);
        output_box.set_widget_name(&format!("playground-preview-output:{output_id}"));
        output_box.add_css_class("playground-output");
        output_box.set_size_request(frame_w, frame_h);
        output_box.set_hexpand(true);
        output_box.set_vexpand(true);
        output_box.append(&secondary(&format!(
            "{output_id} · {}×{} · {:.0}%",
            session.viewport.0,
            session.viewport.1,
            scale * 100.0
        )));

        let sim_window = vertical(2);
        sim_window.set_widget_name(&format!("playground-preview-window:{output_id}"));
        sim_window.add_css_class("playground-sim-window");
        sim_window.set_vexpand(true);
        match session.window_state {
            SimulatedWindowState::Normal => {
                sim_window.set_margin_start(14);
                sim_window.set_margin_end(14);
                sim_window.set_margin_top(6);
                sim_window.set_margin_bottom(6);
                sim_window.append(&body("普通窗口"));
            }
            SimulatedWindowState::Maximized => {
                sim_window.set_margin_start(0);
                sim_window.set_margin_end(0);
                sim_window.set_margin_top(0);
                sim_window.set_margin_bottom(0);
                sim_window.append(&body("最大化窗口 · 贴边预留"));
            }
            SimulatedWindowState::Fullscreen => {
                sim_window.set_margin_start(0);
                sim_window.set_margin_end(0);
                sim_window.set_margin_top(0);
                sim_window.set_margin_bottom(0);
                sim_window.append(&body("全屏窗口 · 释放预留"));
            }
        }
        output_box.append(&sim_window);

        if session.window_state != SimulatedWindowState::Fullscreen {
            let bar = horizontal(6);
            bar.set_widget_name(&format!("playground-preview-taskbar:{output_id}"));
            bar.add_css_class("playground-sim-taskbar");
            if session.window_state == SimulatedWindowState::Normal {
                bar.set_halign(Align::Center);
                bar.set_margin_bottom(4);
            } else {
                bar.set_halign(Align::Fill);
                bar.set_hexpand(true);
                bar.set_margin_bottom(0);
            }
            if taskbar_members.is_empty() {
                bar.append(&secondary("taskbar"));
            } else {
                for member in &taskbar_members {
                    bar.append(&secondary(member));
                }
            }
            output_box.append(&bar);
        }
        canvas.append(&output_box);
    }
    preview.append(&canvas);
    preview.append(&secondary(&format!(
        "主题 {} · 回执 {} 条 · 热重载 {} 次（仅临时预览，不写当前布局）",
        session.simulated_theme,
        session.simulated_receipts.len(),
        session.hot_reload_count
    )));
    preview
}

/// `window.playground` at the C-216 breakpoints: controls collapse to a
/// 64 px icon rail below 960 px, and the tool column scrolls below 640 px.
pub fn build_playground(app: &AppState, state: &Rc<RefCell<AppState>>) -> GtkBox {
    let allocation = PLAYGROUND.recommended(app.allocated_surface_size());
    let content = capabilities::playground_content(&allocation);
    let root = horizontal(10);
    root.set_widget_name("shell2-playground");
    root.set_accessible_role(AccessibleRole::Group);
    root.update_property(&[Property::Label("Playground")]);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.set_halign(Align::Fill);
    root.set_valign(Align::Fill);

    let rail = GtkBox::new(Orientation::Vertical, 6);
    rail.set_widget_name("playground-nav-rail");
    rail.add_css_class("editor-rail");
    rail.set_size_request(content.control_rail_width.round() as i32, -1);
    rail.set_valign(Align::Fill);
    if content.control_text {
        rail.append(&section_title("模拟控制"));
    }
    for (name, glyph, action) in [
        ("横向", "横", "horizontal"),
        ("纵向", "纵", "vertical"),
        ("双输出", "双", "outputs"),
        ("最大化", "最", "maximized"),
        ("全屏", "全", "fullscreen"),
        ("浅色", "浅", "theme"),
        ("模拟回执", "执", "receipt"),
        ("热重载", "载", "reload"),
    ] {
        let text = if content.control_text { name } else { glyph };
        let control = button(
            state,
            text,
            &format!("Playground {name}"),
            "临时模拟，不写当前布局",
            &format!("playground-{action}"),
            &["plain-button"],
            true,
            None,
            move |app| {
                let Some(shell2) = &mut app.shell2 else {
                    return;
                };
                let Some(session) = &mut shell2.playground else {
                    shell2.status = Some("请先从编辑器打开 Playground".to_string());
                    return;
                };
                let note = match action {
                    "horizontal" => {
                        session.set_breakpoint(PlaygroundOrientation::Horizontal, 1120, 720);
                        "横向 1120×720"
                    }
                    "vertical" => {
                        session.set_breakpoint(PlaygroundOrientation::Vertical, 800, 560);
                        "纵向 800×560"
                    }
                    "outputs" => {
                        session.set_outputs(vec![
                            ("HDMI-A-1".to_string(), 1.0),
                            ("DP-1".to_string(), 1.5),
                        ]);
                        "双输出 100% / 150%"
                    }
                    "maximized" => {
                        session.set_window_state(SimulatedWindowState::Maximized);
                        "模拟最大化"
                    }
                    "fullscreen" => {
                        session.set_window_state(SimulatedWindowState::Fullscreen);
                        "模拟全屏"
                    }
                    "theme" => {
                        session.set_theme("light");
                        "浅色主题"
                    }
                    "receipt" => {
                        session.push_simulated_receipt("service.network", "ok", "网络服务回执");
                        "已注入模拟回执"
                    }
                    "reload" => {
                        let source = session.preview_layout().clone();
                        if session.hot_reload(
                            source,
                            &official_registry(),
                            &HostCatalog::bundled_official(),
                        ) {
                            "热重载完成"
                        } else {
                            "热重载被诊断拒绝，保留最近可用预览"
                        }
                    }
                    _ => "未知操作",
                };
                shell2.status = Some(format!("模拟 · {note}"));
            },
        );
        control.set_halign(Align::Fill);
        rail.append(&control);
    }
    root.append(&rail);

    let main = vertical(10);
    main.set_hexpand(true);
    main.set_vexpand(true);

    let header = horizontal(10);
    header.append(&title("Playground"));
    header.append(&secondary(&format!(
        "{}  ·  {}",
        allocation.hit(),
        if content.control_text {
            "240 宽控制区"
        } else {
            "64 图标栏"
        }
    )));
    main.append(&header);

    let preview = build_playground_preview(app);

    let tools = playground_session_facts(app);
    if content.tools_and_preview_same_screen {
        let body = horizontal(12);
        body.set_vexpand(true);
        body.append(&tools);
        body.append(&preview);
        main.append(&body);
    } else {
        let tools_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .min_content_height(96)
            .propagate_natural_height(false)
            .build();
        tools_scroll.set_widget_name("playground-tools-scroll");
        tools_scroll.set_vexpand(false);
        tools_scroll.set_child(Some(&tools));
        main.append(&tools_scroll);
        main.append(&preview);
    }
    main.append(&playground_diagnostics(app));

    let footer = horizontal(8);
    footer.set_halign(Align::End);
    footer.append(&button(
        state,
        "关闭预览",
        "关闭预览",
        "丢弃模拟状态，不写当前布局",
        "playground-close",
        &["plain-button"],
        true,
        None,
        |app| {
            if let Some(shell2) = &mut app.shell2 {
                shell2.playground = None;
                shell2.playground_visible = false;
                shell2.status = Some("已关闭 Playground，模拟状态已丢弃".to_string());
            }
        },
    ));
    main.append(&footer);
    root.append(&main);
    root
}
