//! Default desktop assembly consumed by the formal Shell entry
//! (M-200..M-204, §2, C-200..C-209, ADR-003 option A).
//!
//! Assembly resolves the selected preset and user differences, binds each
//! stable object ID to its same-build native component or a local placeholder,
//! derives the taskbar reserve, and commits group replacements as one
//! transaction. Instance failures stay local unless the Shell itself exits.

use std::collections::{BTreeMap, BTreeSet};

use super::capabilities::{UnitCapability, TASKBAR_SINGLE, TASKBAR_TASKS, TASKBAR_TRAY};
use super::config::{
    resolve_selected_layout, LayoutDocument, LayoutPatch, ObjectId, ObjectKind, UserProfile,
};
use super::geometry::{
    layout_horizontal_group, preset_reserve, ReserveSpec, TaskbarGroupLayout, TaskbarWindowSpec,
    TASKBAR_HORIZONTAL_GAP,
};
use super::host::{diagnose_layout, HostApiGate};
use super::objects::{
    apply_patch, resolve_trigger_container, split_taskbar_patch, verify_split_taskbar,
    TriggerProjection,
};
use super::registry::{
    resolve_object_provider, ExtensionRegistry, HostCatalog, NativeComponent, ProviderState,
};
use super::runtime::MultiOutputRuntime;
use super::supervision::{FailureKind, InstanceAction, InstancePhase, InstanceSupervisor};
use crate::model::Size;

const HOST_PROVIDER: &str = "luwe.host";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComponentState {
    /// Running same-build native component bound to the stable object ID.
    Native(NativeComponent),
    /// Local placeholder with a readable reason; other components continue.
    Placeholder { reason: String },
}

impl ComponentState {
    pub fn native(&self) -> Option<&NativeComponent> {
        match self {
            ComponentState::Native(component) => Some(component),
            ComponentState::Placeholder { .. } => None,
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            ComponentState::Native(_) => None,
            ComponentState::Placeholder { reason } => Some(reason),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblyComponent {
    pub object_id: ObjectId,
    pub kind: ObjectKind,
    pub provider: Option<String>,
    pub state: ComponentState,
}

impl AssemblyComponent {
    pub fn is_available(&self) -> bool {
        matches!(self.state, ComponentState::Native(_))
    }

    pub fn entry(&self) -> Option<&str> {
        self.state
            .native()
            .map(|component| component.entry.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarAssemblySpec {
    pub layout_id: String,
    pub group_id: ObjectId,
    pub members: Vec<ObjectId>,
    pub member_specs: Vec<TaskbarMemberSpec>,
    pub reserve: ReserveSpec,
    pub reserve_total: f64,
    pub member_heights: Vec<(ObjectId, f64)>,
    pub group_reserve_counted_once: bool,
    pub split: bool,
    pub quick_settings_popup_parent: Option<ObjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskbarMemberKind {
    Tasks,
    Tray,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TaskbarMemberSpec {
    pub id: ObjectId,
    pub root: Option<ObjectId>,
    pub kind: TaskbarMemberKind,
    pub window: TaskbarWindowSpec,
    pub owns_quick_settings_popup: bool,
}

impl TaskbarAssemblySpec {
    /// Floating group geometry for one authorized output. The returned
    /// rectangles are relative to the output's reserved taskbar band, so the
    /// caller positions the whole group once and mounts each member at the
    /// Core-computed rectangle. Single-panel assemblies keep the full-width
    /// panel path and return `None`.
    pub fn layout_for_output(&self, output: Size) -> Option<TaskbarGroupLayout> {
        if !self.split {
            return None;
        }
        let band = Size::new(
            output.width,
            self.reserve.total().max(self.reserve.thickness).max(1.0),
        );
        Some(layout_horizontal_group(
            band,
            &self
                .member_specs
                .iter()
                .map(|member| member.window.clone())
                .collect::<Vec<_>>(),
            TASKBAR_HORIZONTAL_GAP,
            self.reserve.margin,
        ))
    }

    /// Floating layout for every authorized output. A revoked or unauthorized
    /// output gets no layout and therefore no reserve.
    pub fn layouts_for_authorized_outputs(
        &self,
        outputs: &[(Size, bool)],
    ) -> Vec<TaskbarGroupLayout> {
        outputs
            .iter()
            .filter(|(_, authorized)| *authorized)
            .filter_map(|(size, _)| self.layout_for_output(*size))
            .collect()
    }

    /// The group owns the only taskbar reserve; each authorized output gets
    /// that reserve once, never once per member.
    pub fn reserve_for_authorized_output(&self, authorized: bool) -> Option<f64> {
        (authorized && self.group_reserve_counted_once).then(|| self.reserve.total())
    }
}

/// The Seat/output and runtime instance generation carried by one quick
/// settings trigger entry (AC-204 / C-208 / C-213).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickTriggerBinding {
    pub seat_id: String,
    pub output_id: String,
    pub generation: u64,
}

impl QuickTriggerBinding {
    pub fn new(seat_id: impl Into<String>, output_id: impl Into<String>, generation: u64) -> Self {
        Self {
            seat_id: seat_id.into(),
            output_id: output_id.into(),
            generation,
        }
    }
}

#[derive(Clone, Debug)]
struct NativeRecord {
    component: NativeComponent,
    supervised: bool,
}

/// The assembled default desktop: document, per-ID components, taskbar
/// geometry inputs, diagnostics and instance supervision.
#[derive(Clone, Debug)]
pub struct DefaultAssembly {
    document: LayoutDocument,
    registry: ExtensionRegistry,
    catalog: HostCatalog,
    components: BTreeMap<ObjectId, AssemblyComponent>,
    native_records: BTreeMap<ObjectId, NativeRecord>,
    diagnostics: Vec<String>,
    taskbar: TaskbarAssemblySpec,
    supervisor: InstanceSupervisor,
    last_rejected: Option<Vec<String>>,
    output_unavailable_providers: BTreeMap<String, BTreeMap<String, String>>,
}

impl DefaultAssembly {
    /// Resolves the selected preset and user overrides and instantiates every
    /// object by stable ID. Missing providers become local placeholders while
    /// the rest of the desktop remains usable.
    pub fn assemble(
        profile: &UserProfile,
        registry: &ExtensionRegistry,
        catalog: &HostCatalog,
        login_generation: u64,
    ) -> Result<Self, Vec<String>> {
        let merged = resolve_selected_layout(profile).map_err(|error| vec![error])?;
        let structural = super::objects::validate_layout(&merged.layout);
        if !structural.is_empty() {
            return Err(structural);
        }
        let diagnostics = diagnose_layout(&merged.layout, registry, catalog);
        let (components, native_records) = bind_components(&merged.layout, registry);
        let taskbar = taskbar_spec(&merged.layout).ok_or_else(|| {
            vec![format!(
                "{} 缺少 group.bottom-taskbar，无法装配任务栏",
                merged.layout.layout_id
            )]
        })?;
        if taskbar.split {
            verify_split_taskbar(&merged.layout)?;
        }
        Ok(Self {
            document: merged.layout,
            registry: registry.clone(),
            catalog: catalog.clone(),
            components,
            native_records,
            diagnostics,
            taskbar,
            supervisor: InstanceSupervisor::new(login_generation),
            last_rejected: None,
            output_unavailable_providers: BTreeMap::new(),
        })
    }

    pub fn document(&self) -> &LayoutDocument {
        &self.document
    }

    pub fn components(&self) -> Vec<&AssemblyComponent> {
        self.document
            .objects
            .iter()
            .filter_map(|object| self.components.get(&object.id))
            .collect()
    }

    pub fn component(&self, object_id: &str) -> Option<&AssemblyComponent> {
        self.components.get(&ObjectId::new(object_id))
    }

    pub fn placeholders(&self) -> Vec<&AssemblyComponent> {
        self.components
            .values()
            .filter(|component| !component.is_available())
            .collect()
    }

    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Creates the per-seat multi-output runtime bound to the assembled
    /// document, so the default desktop's stable IDs instantiate per output.
    pub fn multi_output_runtime(&self, seat_id: impl Into<String>) -> MultiOutputRuntime {
        MultiOutputRuntime::new(seat_id, self.document.clone())
    }

    /// Creates the Host API gate for the current view/capability generation.
    pub fn host_api_gate(&self, generation: u64) -> HostApiGate {
        HostApiGate::new(generation)
    }

    pub fn taskbar(&self) -> &TaskbarAssemblySpec {
        &self.taskbar
    }

    /// The window that hosts `popup.quick-settings` in the current assembled
    /// document. Callers use it to validate an output instance before
    /// resolving that output's trigger projection.
    pub fn quick_settings_host_window(&self) -> Option<&ObjectId> {
        self.taskbar.quick_settings_popup_parent.as_ref()
    }

    pub fn supervisor(&self) -> &InstanceSupervisor {
        &self.supervisor
    }

    pub fn last_rejected(&self) -> Option<&[String]> {
        self.last_rejected.as_deref()
    }

    /// Marks a provider unavailable on a specific output without affecting
    /// other outputs sharing this assembly (C-208 / AC-204).
    pub fn set_output_provider_unavailable(
        &mut self,
        output_id: impl Into<String>,
        provider: impl Into<String>,
        reason: impl Into<String>,
    ) {
        self.output_unavailable_providers
            .entry(output_id.into())
            .or_default()
            .insert(provider.into(), reason.into());
    }

    /// Restores a provider on a specific output.
    pub fn clear_output_provider_unavailable(&mut self, output_id: &str, provider: &str) {
        if let Some(entries) = self.output_unavailable_providers.get_mut(output_id) {
            entries.remove(provider);
            if entries.is_empty() {
                self.output_unavailable_providers.remove(output_id);
            }
        }
    }

    /// Resolves `widget.quick-settings-trigger` for one output instance using
    /// the assembled document, registry, catalog, instance supervision state
    /// and output-local availability (AC-204 / C-208 / C-213).
    pub fn quick_settings_projection_for_output(
        &self,
        output_id: &str,
    ) -> Result<TriggerProjection, String> {
        let output_missing = self.output_unavailable_providers.get(output_id);
        let mut projection = resolve_trigger_container(
            &self.document,
            &self.registry,
            &self.catalog,
            "widget.quick-settings-trigger",
            |provider| {
                output_missing
                    .and_then(|entries| entries.get(provider))
                    .cloned()
            },
        )?;
        // Instance-level supervision failures (e.g. crashed/disabled widget)
        // also degrade that trigger source without touching sibling sources.
        let mut still_resolved = Vec::with_capacity(projection.resolved.len());
        for target_id in projection.resolved.drain(..) {
            if let Some(reason) = self
                .components
                .get(&target_id)
                .and_then(|component| component.state.reason())
            {
                projection.degraded.push((target_id, reason.to_string()));
            } else {
                still_resolved.push(target_id);
            }
        }
        projection.resolved = still_resolved;
        projection.placeholder_reason = if projection.resolved.is_empty() {
            Some("全部触发源均不可用".to_string())
        } else {
            None
        };
        Ok(projection)
    }

    /// Resolves the quick-settings trigger for the output instance the entry
    /// actually carries. The binding must match the current runtime seat,
    /// host window instance, authorization and instance generation; stale
    /// generations and revoked outputs are rejected instead of falling back
    /// to another output.
    pub fn quick_settings_projection_for_binding(
        &self,
        binding: &QuickTriggerBinding,
        runtime: &MultiOutputRuntime,
    ) -> Result<TriggerProjection, String> {
        if runtime.seat_id() != binding.seat_id {
            return Err(format!("触发入口属于其他 Seat：{}", binding.seat_id));
        }
        let host = self
            .quick_settings_host_window()
            .ok_or_else(|| "已装配布局缺少快捷设置宿主窗口".to_string())?;
        let instance = runtime
            .instance(&binding.output_id, host.as_str())
            .ok_or_else(|| format!("输出 {} 的快捷设置实例已撤销", binding.output_id))?;
        if !instance.present || !instance.authorized {
            return Err(format!("输出 {} 的快捷设置实例未获授权", binding.output_id));
        }
        if instance.generation != binding.generation {
            return Err(format!(
                "输出 {} 的实例代已过期：{} != {}",
                binding.output_id, binding.generation, instance.generation
            ));
        }
        self.quick_settings_projection_for_output(&binding.output_id)
    }

    /// Starts supervision for every provider-backed native component.
    pub fn start_instances(&mut self, now_secs: u64) {
        let ids: Vec<ObjectId> = self
            .native_records
            .iter()
            .filter(|(_, record)| record.supervised)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.supervisor.start_instance(id, now_secs);
        }
    }

    /// Records one component failure. Non-crash errors and exhausted restart
    /// budgets replace only this stable ID with a placeholder.
    pub fn record_failure(
        &mut self,
        object_id: &ObjectId,
        failure: FailureKind,
        now_secs: u64,
    ) -> Option<InstanceAction> {
        let action = self
            .supervisor
            .instance_mut(object_id)?
            .record_failure(failure, now_secs);
        self.refresh_component(object_id);
        Some(action)
    }

    pub fn manual_recover(&mut self, object_id: &ObjectId, now_secs: u64) -> bool {
        let recovered = self
            .supervisor
            .instance_mut(object_id)
            .is_some_and(|instance| instance.manual_recover(now_secs));
        if recovered {
            self.refresh_component(object_id);
        }
        recovered
    }

    pub fn tick_healthy(&mut self, now_secs: u64) {
        for instance in self.supervisor.instances_mut() {
            instance.tick_healthy(now_secs);
        }
    }

    /// A new login generation clears every instance restart counter and
    /// rebuilds components from the current authoritative document.
    pub fn start_new_login_generation(&mut self, next_login_generation: u64) {
        self.supervisor
            .start_new_login_generation(next_login_generation);
        let ids: Vec<ObjectId> = self.native_records.keys().cloned().collect();
        for id in ids {
            self.refresh_component(&id);
        }
        self.start_instances(0);
    }

    /// Applies a configuration patch as one transaction. On rejection the
    /// previous document, components, taskbar reserve and supervision remain
    /// untouched and the diagnostics are kept in `last_rejected`.
    pub fn commit_patch(&mut self, patch: &LayoutPatch, now_secs: u64) -> Result<(), Vec<String>> {
        self.commit_with(patch, |_| Ok(()), now_secs)
    }

    /// Commits the AC-202 split-taskbar replacement atomically, including the
    /// bidirectional group/member/popup ownership and single-reserve checks.
    pub fn commit_split_taskbar(&mut self, now_secs: u64) -> Result<(), Vec<String>> {
        let patch = split_taskbar_patch().map_err(|error| {
            let errors = vec![error];
            self.last_rejected = Some(errors.clone());
            errors
        })?;
        self.commit_with(&patch, verify_split_taskbar, now_secs)
    }

    fn commit_with<F>(
        &mut self,
        patch: &LayoutPatch,
        verify: F,
        now_secs: u64,
    ) -> Result<(), Vec<String>>
    where
        F: Fn(&LayoutDocument) -> Result<(), Vec<String>>,
    {
        let updated = match apply_patch(&self.document, patch).and_then(|next| {
            let structural = super::objects::validate_layout(&next);
            if structural.is_empty() {
                Ok(next)
            } else {
                Err(structural)
            }
        }) {
            Ok(updated) => updated,
            Err(errors) => {
                self.last_rejected = Some(errors.clone());
                return Err(errors);
            }
        };
        if let Err(errors) = verify(&updated) {
            self.last_rejected = Some(errors.clone());
            return Err(errors);
        }
        let Some(taskbar) = taskbar_spec(&updated) else {
            let errors = vec!["替换后缺少 group.bottom-taskbar".to_string()];
            self.last_rejected = Some(errors.clone());
            return Err(errors);
        };
        if taskbar.split {
            if let Err(errors) = verify_split_taskbar(&updated) {
                self.last_rejected = Some(errors.clone());
                return Err(errors);
            }
        }

        let diagnostics = diagnose_layout(&updated, &self.registry, &self.catalog);
        let (components, native_records) = bind_components(&updated, &self.registry);
        let next_ids: BTreeSet<ObjectId> = native_records
            .iter()
            .filter(|(_, record)| record.supervised)
            .map(|(id, _)| id.clone())
            .collect();
        self.supervisor.retain_ids(&next_ids);
        for id in &next_ids {
            if self.supervisor.instance(id).is_none() {
                self.supervisor.start_instance(id.clone(), now_secs);
            }
        }

        self.document = updated;
        self.components = components;
        self.native_records = native_records;
        self.taskbar = taskbar;
        self.diagnostics = diagnostics;
        self.last_rejected = None;
        for id in self.supervisor_ids() {
            self.refresh_component(&id);
        }
        Ok(())
    }

    fn supervisor_ids(&self) -> Vec<ObjectId> {
        self.supervisor
            .instances()
            .map(|instance| instance.object_id.clone())
            .collect()
    }

    fn refresh_component(&mut self, object_id: &ObjectId) {
        let Some(record) = self.native_records.get(object_id) else {
            return;
        };
        if !record.supervised {
            if let Some(component) = self.components.get_mut(object_id) {
                component.state = ComponentState::Native(record.component.clone());
            }
            return;
        }
        let phase = self
            .supervisor
            .instance(object_id)
            .map(|instance| instance.phase.clone());
        let state = match phase {
            Some(InstancePhase::Running { .. }) => ComponentState::Native(record.component.clone()),
            Some(InstancePhase::Placeholder { reason, .. }) => {
                ComponentState::Placeholder { reason }
            }
            Some(InstancePhase::Disabled { reason }) => ComponentState::Placeholder { reason },
            None => ComponentState::Native(record.component.clone()),
        };
        if let Some(component) = self.components.get_mut(object_id) {
            component.state = state;
        }
    }
}

fn bind_components(
    document: &LayoutDocument,
    registry: &ExtensionRegistry,
) -> (
    BTreeMap<ObjectId, AssemblyComponent>,
    BTreeMap<ObjectId, NativeRecord>,
) {
    let mut components = BTreeMap::new();
    let mut native_records = BTreeMap::new();
    for object in &document.objects {
        let (provider, state, native) = match object.config_str("provider") {
            Some(provider) => match resolve_object_provider(registry, object) {
                Some(ProviderState::Available {
                    provider, factory, ..
                }) => match factory.instantiate(&object.id) {
                    Ok(component) => (
                        Some(provider),
                        ComponentState::Native(component.clone()),
                        Some(NativeRecord {
                            component,
                            supervised: true,
                        }),
                    ),
                    Err(reason) => (
                        Some(provider),
                        ComponentState::Placeholder {
                            reason: reason.message(),
                        },
                        None,
                    ),
                },
                Some(ProviderState::Placeholder { provider, reason }) => {
                    (Some(provider), ComponentState::Placeholder { reason }, None)
                }
                None => (
                    Some(provider.to_string()),
                    ComponentState::Placeholder {
                        reason: "provider 无法解析".to_string(),
                    },
                    None,
                ),
            },
            None => {
                let component = NativeComponent {
                    object_id: object.id.clone(),
                    provider: HOST_PROVIDER.to_string(),
                    entry: host_entry(object.kind).to_string(),
                    kind: object.kind,
                };
                (
                    None,
                    ComponentState::Native(component.clone()),
                    Some(NativeRecord {
                        component,
                        supervised: false,
                    }),
                )
            }
        };
        if let Some(record) = native {
            native_records.insert(object.id.clone(), record);
        }
        components.insert(
            object.id.clone(),
            AssemblyComponent {
                object_id: object.id.clone(),
                kind: object.kind,
                provider,
                state,
            },
        );
    }
    (components, native_records)
}

fn host_entry(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Window => "luwe.host.Window",
        ObjectKind::Widget => "luwe.host.Widget",
        ObjectKind::Container => "luwe.host.Container",
        ObjectKind::Behavior => "luwe.host.Behavior",
        ObjectKind::Layout => "luwe.host.Layout",
        ObjectKind::WindowGroup => "luwe.host.WindowGroup",
        ObjectKind::Popup => "luwe.host.Popup",
        ObjectKind::Menu => "luwe.host.Menu",
        ObjectKind::Tooltip => "luwe.host.Tooltip",
    }
}

fn taskbar_spec(document: &LayoutDocument) -> Option<TaskbarAssemblySpec> {
    let group = document.object("group.bottom-taskbar")?;
    let members: Vec<ObjectId> = group
        .config_str_list("members")
        .into_iter()
        .map(ObjectId::new)
        .collect();
    let quick_settings_popup_parent = document
        .object("popup.quick-settings")
        .and_then(|popup| popup.parent.clone());
    let split = group.config_str("layout") == Some("layout.taskbar-group-split");
    let fallback = preset_reserve(&document.layout_id);
    let reserve = group.config_table("reserve").map_or(fallback, |table| {
        let thickness = table
            .get("thickness")
            .and_then(toml::Value::as_float)
            .or_else(|| {
                table
                    .get("thickness")
                    .and_then(toml::Value::as_integer)
                    .map(|value| value as f64)
            })
            .unwrap_or(fallback.thickness);
        let margin = table
            .get("margin")
            .and_then(toml::Value::as_float)
            .or_else(|| {
                table
                    .get("margin")
                    .and_then(toml::Value::as_integer)
                    .map(|value| value as f64)
            })
            .unwrap_or(fallback.margin);
        ReserveSpec::new(thickness, margin)
    });
    let member_heights: Vec<(ObjectId, f64)> = members
        .iter()
        .map(|member| {
            let height = document
                .object(member.as_str())
                .and_then(|window| window.config_f64("height"))
                .unwrap_or(reserve.thickness);
            (member.clone(), height)
        })
        .collect();
    let member_specs: Vec<TaskbarMemberSpec> = members
        .iter()
        .map(|member| {
            let window = document.object(member.as_str());
            let root = window
                .and_then(|window| window.config_str("root"))
                .and_then(|root| document.object(root));
            let owns_popup = quick_settings_popup_parent.as_ref() == Some(member);
            let kind = taskbar_member_kind(window, root, owns_popup);
            let capability = match kind {
                TaskbarMemberKind::Tasks => &TASKBAR_TASKS,
                TaskbarMemberKind::Tray => &TASKBAR_TRAY,
                TaskbarMemberKind::Other => &TASKBAR_SINGLE,
            };
            let height = member_heights
                .iter()
                .find(|(id, _)| id == member)
                .map(|(_, height)| *height)
                .unwrap_or(reserve.thickness);
            let width = taskbar_member_width(window, root, capability);
            let spec = match kind {
                TaskbarMemberKind::Tasks => TaskbarWindowSpec::flexible(
                    member.as_str(),
                    width,
                    capability.width.min,
                    1.0,
                    height,
                ),
                TaskbarMemberKind::Tray | TaskbarMemberKind::Other => {
                    TaskbarWindowSpec::fixed(member.as_str(), width, height)
                }
            };
            TaskbarMemberSpec {
                id: member.clone(),
                root: root.map(|root| root.id.clone()),
                kind,
                window: spec,
                owns_quick_settings_popup: owns_popup,
            }
        })
        .collect();
    let members_group_managed = members.iter().all(|member| {
        document
            .object(member.as_str())
            .and_then(|window| window.config_str("reserve"))
            == Some("group-managed")
    });
    let group_reserve_counted_once =
        group.config_table("reserve").is_some() && members_group_managed && !members.is_empty();
    Some(TaskbarAssemblySpec {
        layout_id: document.layout_id.clone(),
        group_id: group.id.clone(),
        members,
        member_specs,
        reserve,
        reserve_total: reserve.total(),
        member_heights,
        group_reserve_counted_once,
        split,
        quick_settings_popup_parent,
    })
}

fn taskbar_member_kind(
    window: Option<&super::config::LayoutObject>,
    root: Option<&super::config::LayoutObject>,
    owns_popup: bool,
) -> TaskbarMemberKind {
    let root_layout = root
        .and_then(|root| root.config_str("layout"))
        .unwrap_or_default();
    let role = window
        .and_then(|window| window.config_str("role"))
        .unwrap_or_default();
    if root_layout.contains("tasks") || role == "task-manager" {
        TaskbarMemberKind::Tasks
    } else if root_layout.contains("tray") || role == "tray" || owns_popup {
        TaskbarMemberKind::Tray
    } else {
        TaskbarMemberKind::Other
    }
}

fn taskbar_member_width(
    window: Option<&super::config::LayoutObject>,
    root: Option<&super::config::LayoutObject>,
    capability: &UnitCapability,
) -> f64 {
    let requested = window
        .and_then(|window| window.config_f64("width"))
        .or_else(|| root.and_then(|root| root.config_f64("width")))
        .unwrap_or(capability.width.recommended);
    let ceiling = capability.width.max.unwrap_or(f64::INFINITY);
    requested.clamp(capability.width.min, ceiling)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::config::{
        validate_scenario_references, windows_compat_layout, WINDOWS_COMPAT_LAYOUT_ID,
        WINDOWS_DEFAULT_LAYOUT_ID,
    };
    use crate::architecture::registry::official_registry;
    use crate::architecture::runtime::{OutputTopology, SeatTopology};
    use crate::architecture::supervision::{FailureKind, MAX_AUTO_RESTARTS};

    fn default_assembly() -> DefaultAssembly {
        DefaultAssembly::assemble(
            &UserProfile::default(),
            &official_registry(),
            &HostCatalog::bundled_official(),
            7,
        )
        .expect("default assembly")
    }

    fn compat_assembly() -> DefaultAssembly {
        let profile = UserProfile {
            selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
            ..UserProfile::default()
        };
        DefaultAssembly::assemble(
            &profile,
            &official_registry(),
            &HostCatalog::bundled_official(),
            7,
        )
        .expect("compat assembly")
    }

    #[test]
    fn default_assembly_instantiates_native_components_by_stable_id() {
        let assembly = default_assembly();
        assert_eq!(assembly.document().layout_id, WINDOWS_DEFAULT_LAYOUT_ID);
        assert_eq!(assembly.taskbar().reserve, ReserveSpec::new(64.0, 16.0));
        assert_eq!(assembly.taskbar().reserve_total, 80.0);
        assert!(assembly.taskbar().group_reserve_counted_once);
        assert_eq!(
            assembly.taskbar().members,
            vec![ObjectId::new("window.tasks"), ObjectId::new("window.tray")]
        );
        assert!(assembly
            .taskbar()
            .member_heights
            .iter()
            .all(|(_, height)| *height == 64.0));

        let components = assembly.components();
        assert_eq!(components.len(), assembly.document().objects.len());
        for object in &assembly.document().objects {
            let component = assembly
                .component(object.id.as_str())
                .expect("component bound by stable ID");
            assert_eq!(component.object_id, object.id);
            assert_eq!(component.kind, object.kind);
            assert!(component.is_available(), "{}", object.id);
            let native = component.state.native().expect("native component");
            assert_eq!(native.object_id, object.id);
            if let Some(provider) = &component.provider {
                assert_eq!(native.provider, *provider);
                assert_eq!(native.entry, format!("{provider}.Extension"));
            } else {
                assert_eq!(native.provider, HOST_PROVIDER);
                assert!(native.entry.starts_with("luwe.host."));
            }
        }
        assert_eq!(
            assembly.component("widget.battery").unwrap().entry(),
            Some("org.luwe.battery.Extension")
        );
        assert_eq!(
            assembly.component("window.desktop").unwrap().entry(),
            Some("luwe.host.Window")
        );
        validate_scenario_references(assembly.document()).expect("stable scenario references");

        let registry = official_registry();
        let compat = compat_assembly();
        assert_eq!(
            compat.document().layout_id,
            windows_compat_layout().layout_id
        );
        assert_eq!(compat.taskbar().reserve, ReserveSpec::new(48.0, 0.0));
        assert_eq!(compat.taskbar().reserve_total, 48.0);
        assert!(compat.taskbar().group_reserve_counted_once);
        assert!(compat
            .taskbar()
            .member_heights
            .iter()
            .all(|(_, height)| *height == 48.0));
        assert_eq!(
            compat
                .document()
                .object("window.tasks")
                .unwrap()
                .config_f64("height"),
            Some(48.0)
        );
        assert_eq!(
            compat.component("widget.battery").unwrap().entry(),
            Some("org.luwe.battery.Extension")
        );
        // Both presets expose the same stable IDs and bind their own native
        // components rather than one shared legacy panel model.
        for id in ["window.desktop", "group.bottom-taskbar", "widget.clock"] {
            assert_eq!(
                compat
                    .component(id)
                    .unwrap()
                    .state
                    .native()
                    .unwrap()
                    .object_id,
                assembly
                    .component(id)
                    .unwrap()
                    .state
                    .native()
                    .unwrap()
                    .object_id
            );
        }
        assert!(registry.resolve_bound("org.luwe.battery").is_ok());
    }

    #[test]
    fn unknown_or_unbound_provider_is_a_local_placeholder_only() {
        let registry = official_registry();
        let catalog = HostCatalog::bundled_official();
        let mut profile = UserProfile::default();
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "widget.battery",
            &["config", "provider"],
            toml::Value::String("org.example.missing-battery".into()),
        );
        let assembly =
            DefaultAssembly::assemble(&profile, &registry, &catalog, 7).expect("assembly");
        let placeholders = assembly.placeholders();
        assert_eq!(placeholders.len(), 1);
        assert_eq!(placeholders[0].object_id.as_str(), "widget.battery");
        let ComponentState::Placeholder { reason } = &placeholders[0].state else {
            panic!("missing provider must be a placeholder");
        };
        assert!(reason.contains("org.example.missing-battery"), "{reason}");

        // The containing window and every other widget keep their native
        // component; no similar provider ID is substituted.
        for id in [
            "window.tray",
            "widget.clock",
            "widget.network",
            "window.desktop",
        ] {
            let component = assembly.component(id).expect("component");
            assert!(component.is_available(), "{id}");
            assert_ne!(
                component.provider.as_deref(),
                Some("org.example.missing-battery")
            );
        }
        assert_eq!(
            assembly.component("widget.battery").unwrap().state.native(),
            None
        );

        // A registered manifest without a same-version native binding is also
        // a local placeholder.
        let mut unbound = registry.clone();
        unbound
            .register(super::super::registry::ExtensionManifest {
                schema: super::super::registry::MANIFEST_SCHEMA.to_string(),
                manifest_version: super::super::registry::MANIFEST_VERSION,
                id: "org.example.unbound".into(),
                kind: ObjectKind::Widget,
                version: "2.0.0".into(),
                execution: super::super::registry::NATIVE_RUST_GTK4.into(),
                sdk: super::super::registry::SdkRange::parse("2.0", "2.x").unwrap(),
                entry: "org.example.unbound.Extension".into(),
                dependencies: Vec::new(),
                permissions: BTreeSet::new(),
                composable_with: Vec::new(),
                config_schema: "org.example.unbound.config.v1".into(),
                state_schema: "org.example.unbound.state.v1".into(),
            })
            .expect("register");
        let mut unbound_profile = UserProfile::default();
        unbound_profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "widget.clock",
            &["config", "provider"],
            toml::Value::String("org.example.unbound".into()),
        );
        let unbound_assembly =
            DefaultAssembly::assemble(&unbound_profile, &unbound, &catalog, 7).expect("assembly");
        let placeholder = unbound_assembly
            .component("widget.clock")
            .expect("clock component");
        assert!(!placeholder.is_available());
        assert!(placeholder
            .state
            .reason()
            .is_some_and(|reason| reason.contains("原生实现")));
        assert!(unbound_assembly
            .component("widget.battery")
            .unwrap()
            .is_available());
    }

    #[test]
    fn split_taskbar_commit_recomputes_bindings_and_reject_keeps_previous_assembly() {
        let mut assembly = default_assembly();
        assembly.start_instances(0);
        assert_eq!(assembly.supervisor().instances().count(), 27);

        assembly
            .commit_split_taskbar(5)
            .expect("split taskbar transaction");
        assert!(assembly.last_rejected().is_none());
        assert!(assembly.document().contains("window.tasks-left"));
        assert!(assembly.document().contains("window.tray-right"));
        assert!(!assembly.document().contains("window.tasks"));
        assert!(!assembly.document().contains("window.tray"));
        assert!(assembly.component("window.tasks").is_none());
        assert!(assembly.component("window.tray").is_none());
        assert_eq!(
            assembly.component("window.tasks-left").unwrap().entry(),
            Some("luwe.host.Window")
        );
        assert_eq!(
            assembly.component("window.tray-right").unwrap().entry(),
            Some("luwe.host.Window")
        );
        assert_eq!(
            assembly
                .document()
                .object("popup.quick-settings")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tray-right")
        );
        assert_eq!(
            assembly.taskbar().members,
            vec![
                ObjectId::new("window.tasks-left"),
                ObjectId::new("window.tray-right")
            ]
        );
        // The group still owns exactly one reserve for the split member pair.
        assert_eq!(assembly.taskbar().reserve, ReserveSpec::new(64.0, 16.0));
        assert_eq!(assembly.taskbar().reserve_total, 80.0);
        assert!(assembly.taskbar().group_reserve_counted_once);

        let before_document = assembly.document().clone();
        let before_components = assembly
            .components()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let before_taskbar = assembly.taskbar().clone();

        // A member that does not exist rejects the whole group replacement.
        let invalid_patch = LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "group.bottom-taskbar"
kind = "window-group"
parent = ""
config = { members = ["window.tasks-left", "window.missing"], anchor = "bottom-center" }
"#,
        )
        .expect("patch parses");
        let errors = assembly
            .commit_patch(&invalid_patch, 6)
            .expect_err("missing member rejects");
        assert!(!errors.is_empty());
        assert_eq!(assembly.document(), &before_document);
        assert_eq!(
            assembly
                .components()
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            before_components
        );
        assert_eq!(assembly.taskbar(), &before_taskbar);
        assert!(assembly.last_rejected().is_some());

        // Promoting the host-attached popup to a Window is also rejected
        // without leaving any partial transaction behind.
        let promote = LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "popup.quick-settings"
kind = "window"
parent = ""
config = { root = "container.quick-settings-content" }
"#,
        )
        .expect("patch parses");
        let errors = assembly
            .commit_patch(&promote, 7)
            .expect_err("popup promotion rejects");
        assert!(errors.iter().any(|line| line.contains("升格")));
        assert_eq!(assembly.document(), &before_document);
        assert_eq!(assembly.taskbar(), &before_taskbar);

        // The compat preset keeps its 48/48 reserve across the same split
        // replacement transaction.
        let mut compat = compat_assembly();
        compat.commit_split_taskbar(1).expect("compat split");
        assert_eq!(compat.taskbar().reserve, ReserveSpec::new(48.0, 0.0));
        assert_eq!(compat.taskbar().reserve_total, 48.0);
        assert!(compat.taskbar().group_reserve_counted_once);
        assert_eq!(
            compat.document().layout_id,
            windows_compat_layout().layout_id
        );
    }

    #[test]
    fn split_taskbar_geometry_comes_from_member_widths_and_reserves_once_per_output() {
        let mut assembly = default_assembly();
        assembly
            .commit_split_taskbar(0)
            .expect("split taskbar transaction");
        let taskbar = assembly.taskbar();
        assert_eq!(
            taskbar
                .quick_settings_popup_parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tray-right")
        );
        let kinds: Vec<TaskbarMemberKind> = taskbar
            .member_specs
            .iter()
            .map(|member| member.kind)
            .collect();
        assert_eq!(kinds, [TaskbarMemberKind::Tasks, TaskbarMemberKind::Tray]);
        assert!(taskbar.member_specs[1].owns_quick_settings_popup);

        let output = Size::new(1920.0, 1080.0);
        let first = taskbar
            .layout_for_output(output)
            .expect("split geometry on 1920");
        assert_eq!(first.windows[0].id, "window.tasks-left");
        assert_eq!(first.windows[0].rect.x, 654.0);
        assert_eq!(first.windows[0].rect.width, 400.0);
        assert_eq!(first.windows[1].rect.x, 1066.0);
        assert_eq!(first.windows[1].rect.width, 200.0);
        assert_eq!(first.center_x(), 960.0);
        assert_eq!(first.reserve.total(), 80.0);

        let width_patch = LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "window.tasks-left"
kind = "window"
parent = "group.bottom-taskbar"
config = { width = 452 }
"#,
        )
        .expect("width patch parses");
        assembly
            .commit_patch(&width_patch, 1)
            .expect("task width commits through the same transaction");
        let wider = assembly
            .taskbar()
            .layout_for_output(output)
            .expect("split geometry after width change");
        assert_eq!(wider.windows[0].rect.x, 628.0);
        assert_eq!(wider.windows[0].rect.width, 452.0);
        assert_eq!(wider.windows[1].rect.x, 1092.0);
        assert_eq!(wider.windows[1].rect.width, 200.0);
        assert_eq!(wider.center_x(), 960.0);

        let layouts = assembly.taskbar().layouts_for_authorized_outputs(&[
            (output, true),
            (Size::new(1280.0, 720.0), true),
            (Size::new(800.0, 600.0), false),
        ]);
        assert_eq!(layouts.len(), 2);
        assert!(layouts.iter().all(|layout| layout.reserve.total() == 80.0));
        assert_eq!(
            assembly.taskbar().reserve_for_authorized_output(true),
            Some(80.0)
        );
        assert_eq!(
            assembly.taskbar().reserve_for_authorized_output(false),
            None
        );

        // Rejecting an illegal replacement keeps document, geometry and
        // reserve byte-for-byte unchanged.
        let before = assembly.document().clone();
        let before_taskbar = assembly.taskbar().clone();
        let illegal = LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "window.tray-right"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tray-root" }

[[objects]]
id = "popup.quick-settings"
kind = "popup"
parent = "window.desktop"
config = { layout = "layout.quick-settings-grid" }
"#,
        )
        .expect("illegal replacement parses");
        let errors = assembly
            .commit_patch(&illegal, 2)
            .expect_err("popup must stay on the tray member");
        assert!(errors.iter().any(|line| line.contains("window.tray-right")));
        assert_eq!(assembly.document(), &before);
        assert_eq!(assembly.taskbar(), &before_taskbar);
        assert!(assembly.last_rejected().is_some());
    }

    #[test]
    fn quick_settings_binding_requires_the_authorized_current_instance() {
        let mut assembly = default_assembly();
        assembly
            .commit_split_taskbar(0)
            .expect("split taskbar transaction");
        let mut runtime = assembly.multi_output_runtime("seat-1");
        let topology = SeatTopology {
            seat_id: "seat-1".into(),
            current_output: Some("a1".into()),
            primary_output: Some("a1".into()),
            outputs: vec![
                OutputTopology {
                    output_id: "a1".into(),
                    enabled: true,
                    authorized: true,
                    current_workspace: Some("work".into()),
                    workspaces: vec!["work".into()],
                },
                OutputTopology {
                    output_id: "a2".into(),
                    enabled: true,
                    authorized: true,
                    current_workspace: Some("work".into()),
                    workspaces: vec!["work".into()],
                },
            ],
        };
        runtime.apply_topology(topology.clone(), 4);

        let a2 = assembly
            .quick_settings_projection_for_binding(
                &QuickTriggerBinding::new("seat-1", "a2", 4),
                &runtime,
            )
            .expect("authorized a2 instance resolves its own projection");
        assert_eq!(a2.resolved.len(), 3);
        assert!(assembly
            .quick_settings_projection_for_binding(
                &QuickTriggerBinding::new("seat-1", "a1", 3),
                &runtime
            )
            .unwrap_err()
            .contains("过期"));
        assert!(assembly
            .quick_settings_projection_for_binding(
                &QuickTriggerBinding::new("seat-2", "a2", 4),
                &runtime
            )
            .unwrap_err()
            .contains("Seat"));
        assert!(assembly
            .quick_settings_projection_for_binding(
                &QuickTriggerBinding::new("seat-1", "old", 4),
                &runtime
            )
            .is_err());

        let without_a2 = SeatTopology {
            outputs: vec![topology.outputs[0].clone()],
            ..topology
        };
        runtime.apply_topology(without_a2, 5);
        assert!(assembly
            .quick_settings_projection_for_binding(
                &QuickTriggerBinding::new("seat-1", "a2", 5),
                &runtime
            )
            .unwrap_err()
            .contains("撤销"));
    }

    #[test]
    fn assembly_supervision_degrades_only_the_crashed_instance_and_resets_healthy_budget() {
        let mut assembly = default_assembly();
        assembly.start_instances(0);
        let clock = ObjectId::new("widget.clock");
        let battery = ObjectId::new("widget.battery");

        let first = assembly
            .record_failure(&clock, FailureKind::InstanceCrash("panic".into()), 1)
            .expect("clock supervised");
        assert_eq!(first, InstanceAction::AutoRestart { attempt: 1 });
        assert!(assembly.component("widget.clock").unwrap().is_available());
        let second = assembly
            .record_failure(&clock, FailureKind::InstanceCrash("panic".into()), 2)
            .expect("clock supervised");
        assert_eq!(second, InstanceAction::AutoRestart { attempt: 2 });
        let third = assembly
            .record_failure(&clock, FailureKind::InstanceCrash("panic".into()), 3)
            .expect("clock supervised");
        assert!(matches!(third, InstanceAction::DegradedPlaceholder { .. }));
        let placeholder = assembly.component("widget.clock").expect("clock slot");
        assert!(!placeholder.is_available());
        assert!(placeholder
            .state
            .reason()
            .is_some_and(|reason| reason.contains("自动重启上限")));
        // A different component on the same desktop is unaffected.
        assert!(assembly.component("widget.battery").unwrap().is_available());
        assert!(matches!(
            assembly
                .supervisor()
                .instance(&battery)
                .expect("battery instance")
                .phase,
            InstancePhase::Running { .. }
        ));

        // Manual recovery restores the component in place; 59 seconds of
        // healthy runtime does not clear the used restart budget.
        assert!(assembly.manual_recover(&clock, 10));
        assert!(assembly.component("widget.clock").unwrap().is_available());
        assembly.tick_healthy(69);
        let still_used = assembly
            .record_failure(&clock, FailureKind::InstanceCrash("panic".into()), 69)
            .expect("clock supervised");
        assert!(matches!(
            still_used,
            InstanceAction::DegradedPlaceholder { .. }
        ));
        assert_eq!(
            assembly
                .supervisor()
                .instance(&clock)
                .unwrap()
                .auto_restarts_used,
            MAX_AUTO_RESTARTS
        );

        // After a full 60s healthy window the budget clears and a crash can
        // auto-restart again.
        assert!(assembly.manual_recover(&clock, 70));
        let reset = assembly
            .record_failure(&clock, FailureKind::InstanceCrash("panic".into()), 130)
            .expect("clock supervised");
        assert_eq!(reset, InstanceAction::AutoRestart { attempt: 1 });
        assert_eq!(
            assembly
                .supervisor()
                .instance(&clock)
                .unwrap()
                .auto_restarts_used,
            1
        );

        // A new login generation clears prior counters and starts fresh.
        assembly.start_new_login_generation(8);
        assert_eq!(assembly.supervisor().login_generation(), 8);
        assert_eq!(
            assembly
                .supervisor()
                .instance(&clock)
                .unwrap()
                .auto_restarts_used,
            0
        );
        assert!(assembly.component("widget.clock").unwrap().is_available());
    }

    #[test]
    fn assembled_default_runtime_and_host_gate_use_the_same_stable_ids() {
        let assembly = default_assembly();
        let mut runtime = assembly.multi_output_runtime("seat-1");
        let topology = super::super::runtime::SeatTopology {
            seat_id: "seat-1".into(),
            current_output: Some("DP-1".into()),
            primary_output: Some("DP-1".into()),
            outputs: vec![super::super::runtime::OutputTopology {
                output_id: "DP-1".into(),
                enabled: true,
                authorized: true,
                current_workspace: Some("work".into()),
                workspaces: vec!["work".into()],
            }],
        };
        let delta = runtime.apply_topology(topology, 1);
        assert!(delta.revoked.is_empty());
        for id in [
            "window.desktop",
            "group.bottom-taskbar",
            "window.notification-center",
        ] {
            assert!(
                runtime.instance("DP-1", id).is_some(),
                "assembled stable ID {id} must exist on the output"
            );
        }
        assert!(runtime
            .instance("DP-1", "window.notification-center")
            .is_some());

        let gate = assembly.host_api_gate(3);
        assert_eq!(gate.generation(), 3);
        assert!(gate.open_capabilities().contains("window.observe"));
        assert!(gate.open_capabilities().contains("audio.control"));
    }

    #[test]
    fn quick_settings_projection_is_isolated_per_output_and_tracks_removed_triggers() {
        let mut assembly = default_assembly();
        let default_a1 = assembly
            .quick_settings_projection_for_output("a1")
            .expect("a1 projection");
        assert!(!default_a1.is_placeholder());
        assert_eq!(default_a1.resolved.len(), 3);

        for provider in ["org.luwe.network", "org.luwe.audio", "org.luwe.battery"] {
            assembly.set_output_provider_unavailable("a1", provider, "输出 a1 投影不可用");
        }
        let degraded_a1 = assembly
            .quick_settings_projection_for_output("a1")
            .expect("degraded a1");
        assert!(degraded_a1.is_placeholder());
        assert!(degraded_a1.resolved.is_empty());
        assert_eq!(degraded_a1.degraded.len(), 3);

        let healthy_a2 = assembly
            .quick_settings_projection_for_output("a2")
            .expect("a2 unaffected");
        assert!(!healthy_a2.is_placeholder());
        assert_eq!(healthy_a2.resolved.len(), 3);
        assert!(healthy_a2.degraded.is_empty());

        // Clearing trigger references in the document itself yields a
        // placeholder on every output regardless of read-model snapshot values.
        let empty_triggers = LayoutPatch::from_toml_str(
            r#"
[[objects]]
id = "widget.quick-settings-trigger"
kind = "widget"
parent = "container.tray-root"
config = { provider = "org.luwe.quick-settings", role = "trigger-container", popup = "popup.quick-settings", triggers = [] }
"#,
        )
        .expect("empty triggers patch");
        assembly
            .commit_patch(&empty_triggers, 1)
            .expect("commit empty triggers");
        let missing_a2 = assembly
            .quick_settings_projection_for_output("a2")
            .expect("a2 projection with empty triggers");
        assert!(missing_a2.is_placeholder());
        assert!(missing_a2.resolved.is_empty());
    }
}
