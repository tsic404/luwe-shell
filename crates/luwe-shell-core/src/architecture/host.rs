//! Host API capability enforcement, permission revocation, transactional
//! layout editing and isolated Playground simulation (M-203, C-201, C-203,
//! AC-204, AC-205, AC-207, AC-210).

use std::collections::{BTreeMap, BTreeSet};

use super::config::{
    merge_layout, selected_preset, LayoutDocument, LayoutObject, LayoutPatch, ObjectId,
    RemovedObject, UserObject, UserProfile,
};
use super::objects::{apply_patch, copy_subtree, delete_object, validate_layout};
use super::registry::{ExtensionRegistry, HostCatalog};

// ---------------------------------------------------------------------------
// Capabilities and permission checks (M-203, C-201, C-203)
// ---------------------------------------------------------------------------

pub const HIGH_RISK_CAPABILITIES: [&str; 6] = [
    "window.activate",
    "audio.control",
    "network.access",
    "portal.capture",
    "session.control",
    "power.control",
];

pub const HOST_CAPABILITIES: [&str; 16] = [
    "window.observe",
    "window.activate",
    "audio.control",
    "network.access",
    "location.read",
    "notifications.read",
    "notifications.control",
    "display.brightness",
    "power.observe",
    "power.control",
    "app-index.read",
    "files.read",
    "bluetooth.control",
    "portal.capture",
    "session.control",
    "locale.read",
];

pub fn is_high_risk(capability: &str) -> bool {
    HIGH_RISK_CAPABILITIES.contains(&capability)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CapabilityScope {
    pub user_id: String,
    pub seat_id: String,
    pub output_id: String,
    pub target_id: String,
}

impl CapabilityScope {
    pub fn new(
        user_id: impl Into<String>,
        seat_id: impl Into<String>,
        output_id: impl Into<String>,
        target_id: impl Into<String>,
    ) -> Self {
        Self {
            user_id: user_id.into(),
            seat_id: seat_id.into(),
            output_id: output_id.into(),
            target_id: target_id.into(),
        }
    }

    pub fn label(&self) -> String {
        format!(
            "user={}/seat={}/output={}/target={}",
            self.user_id, self.seat_id, self.output_id, self.target_id
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapabilityGrant {
    pub extension_id: String,
    pub capability: String,
    pub scope: CapabilityScope,
    pub generation: u64,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRequest {
    pub request_id: u64,
    pub extension_id: String,
    pub capability: String,
    pub scope: CapabilityScope,
    pub generation: u64,
    pub action: String,
    pub requires_write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisabledReason {
    pub capability: String,
    pub scope_label: String,
    pub high_risk: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostOutcome {
    Accepted { request_id: u64 },
    Fact { request_id: u64, summary: String },
    Pending { request_id: u64 },
    Rejected { request_id: u64, reason: String },
    Stale { request_id: u64, reason: String },
    PermissionDenied(DisabledReason),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveSubscription {
    pub subscription_id: u64,
    pub extension_id: String,
    pub capability: String,
    pub scope: CapabilityScope,
    pub generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFlightAction {
    pub request_id: u64,
    pub extension_id: String,
    pub capability: String,
    pub scope: CapabilityScope,
    pub generation: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RevocationEffect {
    pub revoked_surfaces: Vec<String>,
    pub dropped_subscriptions: Vec<u64>,
    pub invalidated_actions: Vec<u64>,
    pub dropped_notifications: bool,
}

/// Authoritative Host API gate for same-process extensions (ADR-003 A).
///
/// Every request checks host exposure, extension manifest declaration, exact
/// user/seat/output/target grant and current capability generation. Cross-
/// package calls never borrow the caller's permissions, and revocation drops
/// surfaces, subscriptions and in-flight results immediately.
#[derive(Clone, Debug)]
pub struct HostApiGate {
    open_capabilities: BTreeSet<String>,
    generation: u64,
    grants: BTreeMap<(String, String, CapabilityScope), CapabilityGrant>,
    active_surfaces: BTreeMap<(String, CapabilityScope), String>,
    subscriptions: BTreeMap<u64, ActiveSubscription>,
    in_flight: BTreeMap<u64, InFlightAction>,
    invalidated_requests: BTreeSet<u64>,
    next_subscription_id: u64,
    active_banners: Vec<u64>,
    active_toasts: Vec<u64>,
}

impl HostApiGate {
    pub fn new(generation: u64) -> Self {
        Self {
            open_capabilities: HOST_CAPABILITIES
                .iter()
                .map(|cap| (*cap).to_string())
                .collect(),
            generation,
            grants: BTreeMap::new(),
            active_surfaces: BTreeMap::new(),
            subscriptions: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            invalidated_requests: BTreeSet::new(),
            next_subscription_id: 1,
            active_banners: Vec::new(),
            active_toasts: Vec::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn open_capabilities(&self) -> &BTreeSet<String> {
        &self.open_capabilities
    }

    pub fn close_capability(&mut self, capability: &str) {
        self.open_capabilities.remove(capability);
    }

    pub fn grant(&mut self, grant: CapabilityGrant) {
        self.grants.insert(
            (
                grant.extension_id.clone(),
                grant.capability.clone(),
                grant.scope.clone(),
            ),
            grant,
        );
    }

    pub fn register_surface(
        &mut self,
        extension_id: impl Into<String>,
        scope: CapabilityScope,
        surface_id: impl Into<String>,
    ) {
        self.active_surfaces
            .insert((extension_id.into(), scope), surface_id.into());
    }

    pub fn track_banner(&mut self, id: u64) {
        self.active_banners.push(id);
    }

    pub fn track_toast(&mut self, id: u64) {
        self.active_toasts.push(id);
    }

    pub fn active_banners(&self) -> &[u64] {
        &self.active_banners
    }

    pub fn active_toasts(&self) -> &[u64] {
        &self.active_toasts
    }

    pub fn subscriptions(&self) -> Vec<&ActiveSubscription> {
        self.subscriptions.values().collect()
    }

    pub fn in_flight(&self) -> Vec<&InFlightAction> {
        self.in_flight.values().collect()
    }

    fn check_permission(
        &self,
        registry: &ExtensionRegistry,
        extension_id: &str,
        capability: &str,
        scope: &CapabilityScope,
        request_generation: u64,
        requires_write: bool,
    ) -> Result<&CapabilityGrant, HostOutcome> {
        if request_generation != self.generation {
            return Err(HostOutcome::Stale {
                request_id: 0,
                reason: format!(
                    "视图或能力代已过期：请求代 {request_generation}，当代 {}",
                    self.generation
                ),
            });
        }
        let manifest = registry.resolve(extension_id).map_err(|reason| {
            HostOutcome::PermissionDenied(DisabledReason {
                capability: capability.to_string(),
                scope_label: scope.label(),
                high_risk: is_high_risk(capability),
                message: format!("扩展 {extension_id} 不可用：{}", reason.message()),
            })
        })?;
        if !self.open_capabilities.contains(capability) {
            return Err(HostOutcome::PermissionDenied(DisabledReason {
                capability: capability.to_string(),
                scope_label: scope.label(),
                high_risk: is_high_risk(capability),
                message: format!("宿主未开放能力 {capability}"),
            }));
        }
        if !manifest.declares(capability) {
            return Err(HostOutcome::PermissionDenied(DisabledReason {
                capability: capability.to_string(),
                scope_label: scope.label(),
                high_risk: is_high_risk(capability),
                message: format!("扩展 {extension_id} 清单未声明能力 {capability}"),
            }));
        }
        let Some(grant) = self.grants.get(&(
            extension_id.to_string(),
            capability.to_string(),
            scope.clone(),
        )) else {
            return Err(HostOutcome::PermissionDenied(DisabledReason {
                capability: capability.to_string(),
                scope_label: scope.label(),
                high_risk: is_high_risk(capability),
                message: format!("能力 {capability} 在作用域 {} 下未获授权", scope.label()),
            }));
        };
        if grant.generation != self.generation {
            return Err(HostOutcome::Stale {
                request_id: 0,
                reason: "授权代已失效，请重新读取".into(),
            });
        }
        if requires_write && !grant.writable {
            return Err(HostOutcome::PermissionDenied(DisabledReason {
                capability: capability.to_string(),
                scope_label: scope.label(),
                high_risk: is_high_risk(capability),
                message: format!(
                    "能力 {capability} 在作用域 {} 仅为只读，不能以本地意愿报成功",
                    scope.label()
                ),
            }));
        }
        Ok(grant)
    }

    /// Submits an extension Action. Returns `Pending` when an async operation
    /// starts; the caller must not treat `Pending`/`Accepted` as confirmed fact.
    pub fn submit_action(
        &mut self,
        registry: &ExtensionRegistry,
        request: HostRequest,
        async_pending: bool,
    ) -> HostOutcome {
        if let Err(outcome) = self.check_permission(
            registry,
            &request.extension_id,
            &request.capability,
            &request.scope,
            request.generation,
            request.requires_write,
        ) {
            return match outcome {
                HostOutcome::Stale { reason, .. } => HostOutcome::Stale {
                    request_id: request.request_id,
                    reason,
                },
                other => other,
            };
        }
        if request.action.trim().is_empty() {
            return HostOutcome::Rejected {
                request_id: request.request_id,
                reason: "动作名不能为空".into(),
            };
        }
        if async_pending {
            self.in_flight.insert(
                request.request_id,
                InFlightAction {
                    request_id: request.request_id,
                    extension_id: request.extension_id,
                    capability: request.capability,
                    scope: request.scope,
                    generation: request.generation,
                },
            );
            HostOutcome::Pending {
                request_id: request.request_id,
            }
        } else {
            HostOutcome::Accepted {
                request_id: request.request_id,
            }
        }
    }

    /// Cross-package call check: a callee must hold its own manifest
    /// declaration and grant for the target scope; it never borrows the
    /// caller's permission (modules.md §5.3, replacement example 2).
    pub fn submit_cross_package_action(
        &mut self,
        registry: &ExtensionRegistry,
        _caller_extension_id: &str,
        callee_request: HostRequest,
        async_pending: bool,
    ) -> HostOutcome {
        self.submit_action(registry, callee_request, async_pending)
    }

    pub fn subscribe(
        &mut self,
        registry: &ExtensionRegistry,
        extension_id: &str,
        capability: &str,
        scope: CapabilityScope,
        generation: u64,
    ) -> Result<u64, HostOutcome> {
        self.check_permission(
            registry,
            extension_id,
            capability,
            &scope,
            generation,
            false,
        )?;
        let id = self.next_subscription_id;
        self.next_subscription_id += 1;
        self.subscriptions.insert(
            id,
            ActiveSubscription {
                subscription_id: id,
                extension_id: extension_id.to_string(),
                capability: capability.to_string(),
                scope,
                generation,
            },
        );
        Ok(id)
    }

    /// Completes an async action when its authoritative Service/Compositor
    /// receipt arrives. If permission was revoked or generation advanced while
    /// the action was in flight, the late receipt is discarded as `Stale`
    /// (C-207, AC-210).
    pub fn complete_async(
        &mut self,
        request_id: u64,
        receipt_generation: u64,
        summary: impl Into<String>,
    ) -> HostOutcome {
        if self.invalidated_requests.remove(&request_id) {
            return HostOutcome::Stale {
                request_id,
                reason: "在途动作在权限撤销后失效，迟到回执已丢弃".into(),
            };
        }
        let Some(action) = self.in_flight.remove(&request_id) else {
            return HostOutcome::Stale {
                request_id,
                reason: "未找到对应的在途动作或已被撤销".into(),
            };
        };
        if receipt_generation != self.generation || action.generation != self.generation {
            return HostOutcome::Stale {
                request_id,
                reason: "回执代已过期，不能改写当代状态".into(),
            };
        }
        let grant_key = (
            action.extension_id.clone(),
            action.capability.clone(),
            action.scope.clone(),
        );
        if !self.grants.contains_key(&grant_key) {
            return HostOutcome::Stale {
                request_id,
                reason: "授权已撤销，回执作废".into(),
            };
        }
        HostOutcome::Fact {
            request_id,
            summary: summary.into(),
        }
    }

    /// Immediately revokes one grant and drops affected surfaces,
    /// subscriptions and in-flight actions without waiting for animation or
    /// timeout (C-203, C-207).
    pub fn revoke_grant(
        &mut self,
        extension_id: &str,
        capability: &str,
        scope: &CapabilityScope,
    ) -> RevocationEffect {
        let mut effect = RevocationEffect::default();
        self.grants.remove(&(
            extension_id.to_string(),
            capability.to_string(),
            scope.clone(),
        ));
        if let Some(surface) = self
            .active_surfaces
            .remove(&(extension_id.to_string(), scope.clone()))
        {
            effect.revoked_surfaces.push(surface);
        }
        let dropped_subs: Vec<u64> = self
            .subscriptions
            .iter()
            .filter(|(_, sub)| {
                sub.extension_id == extension_id
                    && sub.capability == capability
                    && &sub.scope == scope
            })
            .map(|(id, _)| *id)
            .collect();
        for id in &dropped_subs {
            self.subscriptions.remove(id);
        }
        effect.dropped_subscriptions = dropped_subs;

        let dropped_actions: Vec<u64> = self
            .in_flight
            .iter()
            .filter(|(_, action)| {
                action.extension_id == extension_id
                    && action.capability == capability
                    && &action.scope == scope
            })
            .map(|(id, _)| *id)
            .collect();
        for id in &dropped_actions {
            self.in_flight.remove(id);
            self.invalidated_requests.insert(*id);
        }
        effect.invalidated_actions = dropped_actions;

        if capability == "notifications.read" || capability == "notifications.control" {
            self.active_banners.clear();
            self.active_toasts.clear();
            effect.dropped_notifications = true;
        }
        effect
    }

    /// Revokes all presentation/notification surfaces on lock, trusted UI or
    /// generation change (C-19, C-203, C-205, C-207).
    pub fn revoke_presentation(&mut self, next_generation: u64) -> RevocationEffect {
        self.generation = next_generation;
        let revoked_surfaces: Vec<String> = self.active_surfaces.values().cloned().collect();
        self.active_surfaces.clear();
        let dropped_subscriptions: Vec<u64> = self.subscriptions.keys().copied().collect();
        self.subscriptions.clear();
        let invalidated_actions: Vec<u64> = self.in_flight.keys().copied().collect();
        for id in &invalidated_actions {
            self.invalidated_requests.insert(*id);
        }
        self.in_flight.clear();
        let dropped_notifications =
            !self.active_banners.is_empty() || !self.active_toasts.is_empty();
        self.active_banners.clear();
        self.active_toasts.clear();
        RevocationEffect {
            revoked_surfaces,
            dropped_subscriptions,
            invalidated_actions,
            dropped_notifications,
        }
    }
}

// ---------------------------------------------------------------------------
// Transactional layout editor and isolated Playground (AC-207)
// ---------------------------------------------------------------------------

/// Computes the minimal user-difference profile between a system preset and an
/// edited document so saving never writes the entire layout document (AC-207,
/// C-204). Overrides whose target object is absent from both `system_default`
/// and `edited` (for example a temporarily uninstalled extension) are preserved
/// across unrelated saves so reinstalling that provider restores the user's
/// original values.
pub fn diff_layout_to_profile(
    system_default: &LayoutDocument,
    edited: &LayoutDocument,
    base_profile: &UserProfile,
) -> UserProfile {
    let default_by_id: BTreeMap<&str, &LayoutObject> = system_default
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();
    let edited_by_id: BTreeMap<&str, &LayoutObject> = edited
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object))
        .collect();

    let preserved_missing: Vec<_> = base_profile
        .overrides
        .iter()
        .filter(|entry| {
            entry.layout_id == edited.layout_id
                && !default_by_id.contains_key(entry.object_id.as_str())
                && !edited_by_id.contains_key(entry.object_id.as_str())
        })
        .cloned()
        .collect();

    let mut profile = base_profile.clone();
    profile.selected_layout = Some(edited.layout_id.clone());
    profile.restore_layout_defaults(&edited.layout_id);
    profile.overrides.extend(preserved_missing);

    if edited.style_id != system_default.style_id {
        profile.set_style_override(&edited.layout_id, &edited.style_id);
    }

    for default_object in &system_default.objects {
        if !edited_by_id.contains_key(default_object.id.as_str()) {
            profile.removed_objects.push(RemovedObject {
                layout_id: edited.layout_id.clone(),
                object_id: default_object.id.clone(),
            });
        }
    }

    for edited_object in &edited.objects {
        match default_by_id.get(edited_object.id.as_str()) {
            None => {
                profile.objects.push(UserObject {
                    layout_id: edited.layout_id.clone(),
                    id: edited_object.id.clone(),
                    kind: edited_object.kind,
                    parent: edited_object.parent.clone(),
                    config: edited_object.config.clone(),
                });
            }
            Some(default_object) => {
                if edited_object.parent != default_object.parent {
                    let parent_text = edited_object
                        .parent
                        .as_ref()
                        .map(ObjectId::as_str)
                        .unwrap_or("")
                        .to_string();
                    profile.set_override(
                        &edited.layout_id,
                        edited_object.id.as_str(),
                        &["parent"],
                        toml::Value::String(parent_text),
                    );
                }
                let mut diff_keys: BTreeSet<&str> = BTreeSet::new();
                for key in edited_object.config.keys() {
                    diff_keys.insert(key.as_str());
                }
                for key in default_object.config.keys() {
                    diff_keys.insert(key.as_str());
                }
                for key in diff_keys {
                    let edited_val = edited_object.config.get(key);
                    let default_val = default_object.config.get(key);
                    if edited_val != default_val {
                        if let Some(value) = edited_val {
                            profile.set_override(
                                &edited.layout_id,
                                edited_object.id.as_str(),
                                &["config", key],
                                value.clone(),
                            );
                        }
                    }
                }
            }
        }
    }
    profile
}

/// Shared constraint and diagnostic check used by both `window.settings-editor`
/// and `window.playground` (AC-207).
pub fn diagnose_layout(
    document: &LayoutDocument,
    registry: &ExtensionRegistry,
    catalog: &HostCatalog,
) -> Vec<String> {
    let mut diagnostics = validate_layout(document);
    for object in &document.objects {
        if let Some(provider) = object.config_str("provider") {
            if let Err(reason) = registry.resolve(provider) {
                diagnostics.push(format!(
                    "{} 的 provider {provider} 不可用：{}",
                    object.id,
                    reason.message()
                ));
            }
        }
        for missing in catalog.missing_references(object) {
            diagnostics.push(format!("{}：{missing}", object.id));
        }
    }
    diagnostics
}

#[derive(Clone, Debug)]
struct EditorSnapshot {
    system_default: LayoutDocument,
    working: LayoutDocument,
}

#[derive(Clone, Debug)]
pub struct EditorSession {
    saved_profile: UserProfile,
    system_default: LayoutDocument,
    working: LayoutDocument,
    undo_stack: Vec<EditorSnapshot>,
    redo_stack: Vec<EditorSnapshot>,
    last_diagnostics: Vec<String>,
    saved_presets: BTreeMap<String, LayoutDocument>,
}

impl EditorSession {
    pub fn open(profile: UserProfile) -> Result<Self, String> {
        let system_default = selected_preset(&profile)?;
        let merged = merge_layout(&system_default, &profile);
        Ok(Self {
            saved_profile: profile,
            system_default,
            working: merged.layout,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_diagnostics: merged.diagnostics,
            saved_presets: BTreeMap::new(),
        })
    }

    pub fn working(&self) -> &LayoutDocument {
        &self.working
    }

    pub fn saved_profile(&self) -> &UserProfile {
        &self.saved_profile
    }

    pub fn diagnostics(&self) -> &[String] {
        &self.last_diagnostics
    }

    pub fn saved_presets(&self) -> &BTreeMap<String, LayoutDocument> {
        &self.saved_presets
    }

    fn snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            system_default: self.system_default.clone(),
            working: self.working.clone(),
        }
    }

    fn push_undo(&mut self, previous: EditorSnapshot) {
        self.undo_stack.push(previous);
        self.redo_stack.clear();
    }

    pub fn copy_object(&mut self, root_id: &str) -> Result<String, Vec<String>> {
        match copy_subtree(&self.working, root_id) {
            Ok((updated, new_id)) => {
                let previous = self.snapshot();
                self.working = updated;
                self.push_undo(previous);
                self.last_diagnostics.clear();
                Ok(new_id)
            }
            Err(errors) => {
                self.last_diagnostics = errors.clone();
                Err(errors)
            }
        }
    }

    pub fn delete_object(&mut self, target_id: &str) -> Result<(), Vec<String>> {
        match delete_object(&self.working, target_id) {
            Ok(updated) => {
                let previous = self.snapshot();
                self.working = updated;
                self.push_undo(previous);
                self.last_diagnostics.clear();
                Ok(())
            }
            Err(errors) => {
                self.last_diagnostics = errors.clone();
                Err(errors)
            }
        }
    }

    pub fn apply_patch(&mut self, patch: &LayoutPatch) -> Result<(), Vec<String>> {
        match apply_patch(&self.working, patch) {
            Ok(updated) => {
                let previous = self.snapshot();
                self.working = updated;
                self.push_undo(previous);
                self.last_diagnostics.clear();
                Ok(())
            }
            Err(errors) => {
                self.last_diagnostics = errors.clone();
                Err(errors)
            }
        }
    }

    pub fn switch_style(&mut self, style_id: impl Into<String>) -> Result<(), Vec<String>> {
        let style_id = style_id.into();
        if style_id.trim().is_empty() {
            let errors = vec!["样式 ID 不能为空".to_string()];
            self.last_diagnostics = errors.clone();
            return Err(errors);
        }
        let previous = self.snapshot();
        self.working.style_id = style_id;
        self.push_undo(previous);
        self.last_diagnostics.clear();
        Ok(())
    }

    pub fn switch_layout(&mut self, layout_id: &str) -> Result<(), Vec<String>> {
        let mut probe = self.saved_profile.clone();
        probe.selected_layout = Some(layout_id.to_string());
        let preset = selected_preset(&probe).map_err(|error| {
            let errors = vec![error];
            self.last_diagnostics = errors.clone();
            errors
        })?;
        let merged = merge_layout(&preset, &probe);
        let previous = self.snapshot();
        self.working = merged.layout;
        self.system_default = preset;
        self.push_undo(previous);
        self.last_diagnostics = merged.diagnostics;
        Ok(())
    }

    pub fn import_toml(&mut self, source: &str) -> Result<(), Vec<String>> {
        let parsed = LayoutDocument::from_toml_str(source).map_err(|error| {
            let errors = vec![error];
            self.last_diagnostics = errors.clone();
            errors
        })?;
        let errors = validate_layout(&parsed);
        if !errors.is_empty() {
            self.last_diagnostics = errors.clone();
            return Err(errors);
        }
        let previous = self.snapshot();
        let mut probe = self.saved_profile.clone();
        probe.selected_layout = Some(parsed.layout_id.clone());
        if let Ok(preset) = selected_preset(&probe) {
            self.system_default = preset;
        }
        self.working = parsed;
        self.push_undo(previous);
        self.last_diagnostics.clear();
        Ok(())
    }

    pub fn export_toml(&self) -> Result<String, String> {
        self.working.to_toml_string()
    }

    pub fn save_as_preset(&mut self, preset_id: impl Into<String>) -> Result<(), Vec<String>> {
        let preset_id = preset_id.into();
        if preset_id.trim().is_empty() {
            let errors = vec!["预设 ID 不能为空".to_string()];
            self.last_diagnostics = errors.clone();
            return Err(errors);
        }
        let errors = validate_layout(&self.working);
        if !errors.is_empty() {
            self.last_diagnostics = errors.clone();
            return Err(errors);
        }
        let mut preset = self.working.clone();
        preset.layout_id = preset_id.clone();
        self.saved_presets.insert(preset_id, preset);
        Ok(())
    }

    /// Saves only the differences against the selected system preset.
    pub fn save_differences(&mut self) -> Result<UserProfile, Vec<String>> {
        let errors = validate_layout(&self.working);
        if !errors.is_empty() {
            self.last_diagnostics = errors.clone();
            return Err(errors);
        }
        let profile =
            diff_layout_to_profile(&self.system_default, &self.working, &self.saved_profile);
        self.saved_profile = profile.clone();
        self.last_diagnostics.clear();
        Ok(profile)
    }

    pub fn undo(&mut self) -> bool {
        let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.system_default = previous.system_default;
        self.working = previous.working;
        self.redo_stack.push(current);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = self.snapshot();
        self.system_default = next.system_default;
        self.working = next.working;
        self.undo_stack.push(current);
        true
    }

    pub fn discard(&mut self) {
        let preset =
            selected_preset(&self.saved_profile).unwrap_or_else(|_| self.system_default.clone());
        let merged = merge_layout(&preset, &self.saved_profile);
        self.system_default = preset;
        self.working = merged.layout;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_diagnostics = merged.diagnostics;
    }

    /// Opens a temporary Playground initialized from the editor's current
    /// working snapshot. Nothing done inside the Playground ever writes back
    /// to the editor or saved profile.
    pub fn open_playground(&self) -> PlaygroundSession {
        PlaygroundSession::new(self.working.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaygroundOrientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SimulatedWindowState {
    Normal,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulatedServiceReceipt {
    pub service_id: String,
    pub status: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct PlaygroundSession {
    preview_layout: LayoutDocument,
    last_valid_preview: LayoutDocument,
    pub orientation: PlaygroundOrientation,
    pub viewport: (u32, u32),
    pub window_state: SimulatedWindowState,
    pub simulated_outputs: Vec<(String, f64)>,
    pub simulated_theme: String,
    pub simulated_receipts: Vec<SimulatedServiceReceipt>,
    pub hot_reload_count: u32,
    pub diagnostics: Vec<String>,
}

impl PlaygroundSession {
    pub fn new(layout: LayoutDocument) -> Self {
        let theme = layout.style_id.clone();
        Self {
            last_valid_preview: layout.clone(),
            preview_layout: layout,
            orientation: PlaygroundOrientation::Horizontal,
            viewport: (1920, 1080),
            window_state: SimulatedWindowState::Normal,
            simulated_outputs: vec![("DP-1".into(), 1.0)],
            simulated_theme: theme,
            simulated_receipts: Vec::new(),
            hot_reload_count: 0,
            diagnostics: Vec::new(),
        }
    }

    pub fn preview_layout(&self) -> &LayoutDocument {
        &self.preview_layout
    }

    pub fn set_breakpoint(&mut self, orientation: PlaygroundOrientation, width: u32, height: u32) {
        self.orientation = orientation;
        self.viewport = (width, height);
    }

    pub fn set_window_state(&mut self, state: SimulatedWindowState) {
        self.window_state = state;
    }

    pub fn set_outputs(&mut self, outputs: Vec<(String, f64)>) {
        self.simulated_outputs = outputs;
    }

    pub fn set_theme(&mut self, theme: impl Into<String>) {
        let theme = theme.into();
        self.simulated_theme = theme.clone();
        self.preview_layout.style_id = theme;
    }

    pub fn push_simulated_receipt(
        &mut self,
        service_id: impl Into<String>,
        status: impl Into<String>,
        detail: impl Into<String>,
    ) {
        self.simulated_receipts.push(SimulatedServiceReceipt {
            service_id: service_id.into(),
            status: status.into(),
            detail: detail.into(),
        });
    }

    /// Hot-reloads a candidate layout in the Playground using the same
    /// validation/diagnostics as the editor. Invalid candidates fall back to
    /// the last valid preview without touching any persisted layout.
    pub fn hot_reload(
        &mut self,
        candidate: LayoutDocument,
        registry: &ExtensionRegistry,
        catalog: &HostCatalog,
    ) -> bool {
        let structural = validate_layout(&candidate);
        let all_diagnostics = diagnose_layout(&candidate, registry, catalog);
        if !structural.is_empty() {
            self.diagnostics = all_diagnostics;
            self.preview_layout = self.last_valid_preview.clone();
            return false;
        }
        self.diagnostics = all_diagnostics;
        self.preview_layout = candidate.clone();
        self.last_valid_preview = candidate;
        self.hot_reload_count += 1;
        true
    }

    /// Closing the Playground drops all temporary simulation state.
    pub fn close(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::config::{
        windows_compat_layout, windows_default_layout, ObjectKind, WINDOWS_COMPAT_LAYOUT_ID,
        WINDOWS_DEFAULT_LAYOUT_ID,
    };
    use crate::architecture::registry::official_registry;

    fn scope(seat: &str, output: &str, target: &str) -> CapabilityScope {
        CapabilityScope::new("u1", seat, output, target)
    }

    #[test]
    fn host_api_enforces_manifest_scope_readonly_and_revocation() {
        let registry = official_registry();
        let mut gate = HostApiGate::new(5);
        let target_scope = scope("seat-1", "DP-1", "service.audio");

        // High-risk capability without grant reports capability name and scope.
        let denied = gate.submit_action(
            &registry,
            HostRequest {
                request_id: 1,
                extension_id: "org.luwe.audio".into(),
                capability: "audio.control".into(),
                scope: target_scope.clone(),
                generation: 5,
                action: "set-volume".into(),
                requires_write: true,
            },
            false,
        );
        match denied {
            HostOutcome::PermissionDenied(reason) => {
                assert_eq!(reason.capability, "audio.control");
                assert!(reason.high_risk);
                assert!(reason.scope_label.contains("seat-1"));
                assert!(reason.scope_label.contains("DP-1"));
            }
            other => panic!("expected permission denied, got {other:?}"),
        }

        // Read-only audio grant cannot fake a successful write.
        gate.grant(CapabilityGrant {
            extension_id: "org.luwe.audio".into(),
            capability: "audio.control".into(),
            scope: target_scope.clone(),
            generation: 5,
            writable: false,
        });
        let readonly = gate.submit_action(
            &registry,
            HostRequest {
                request_id: 2,
                extension_id: "org.luwe.audio".into(),
                capability: "audio.control".into(),
                scope: target_scope.clone(),
                generation: 5,
                action: "set-volume".into(),
                requires_write: true,
            },
            false,
        );
        assert!(matches!(readonly, HostOutcome::PermissionDenied(_)));

        // Writable grant allows async action; another seat or output is never
        // accepted as fallback.
        gate.grant(CapabilityGrant {
            extension_id: "org.luwe.audio".into(),
            capability: "audio.control".into(),
            scope: target_scope.clone(),
            generation: 5,
            writable: true,
        });
        let wrong_output = gate.submit_action(
            &registry,
            HostRequest {
                request_id: 3,
                extension_id: "org.luwe.audio".into(),
                capability: "audio.control".into(),
                scope: scope("seat-1", "HDMI-2", "service.audio"),
                generation: 5,
                action: "set-volume".into(),
                requires_write: true,
            },
            false,
        );
        assert!(matches!(wrong_output, HostOutcome::PermissionDenied(_)));

        // Cross-package call cannot borrow caller's grant.
        let borrowed = gate.submit_cross_package_action(
            &registry,
            "org.luwe.audio",
            HostRequest {
                request_id: 4,
                extension_id: "org.luwe.network".into(),
                capability: "audio.control".into(),
                scope: target_scope.clone(),
                generation: 5,
                action: "set-volume".into(),
                requires_write: true,
            },
            false,
        );
        assert!(matches!(borrowed, HostOutcome::PermissionDenied(_)));

        // In-flight async action becomes stale immediately upon revocation.
        gate.register_surface("org.luwe.audio", target_scope.clone(), "surface.audio");
        let sub_id = gate
            .subscribe(
                &registry,
                "org.luwe.audio",
                "audio.control",
                target_scope.clone(),
                5,
            )
            .expect("subscribe");
        assert_eq!(
            gate.submit_action(
                &registry,
                HostRequest {
                    request_id: 10,
                    extension_id: "org.luwe.audio".into(),
                    capability: "audio.control".into(),
                    scope: target_scope.clone(),
                    generation: 5,
                    action: "set-volume".into(),
                    requires_write: true,
                },
                true,
            ),
            HostOutcome::Pending { request_id: 10 }
        );
        let effect = gate.revoke_grant("org.luwe.audio", "audio.control", &target_scope);
        assert_eq!(effect.revoked_surfaces, vec!["surface.audio"]);
        assert_eq!(effect.dropped_subscriptions, vec![sub_id]);
        assert_eq!(effect.invalidated_actions, vec![10]);
        assert!(matches!(
            gate.complete_async(10, 5, "volume=50"),
            HostOutcome::Stale { request_id: 10, .. }
        ));
    }

    #[test]
    fn notification_and_presentation_revocation_drop_banners_and_toasts_immediately() {
        let mut gate = HostApiGate::new(2);
        let notif_scope = scope("seat-1", "DP-1", "service.notifications");
        gate.grant(CapabilityGrant {
            extension_id: "org.luwe.notifications".into(),
            capability: "notifications.read".into(),
            scope: notif_scope.clone(),
            generation: 2,
            writable: false,
        });
        gate.track_banner(101);
        gate.track_toast(202);
        let effect =
            gate.revoke_grant("org.luwe.notifications", "notifications.read", &notif_scope);
        assert!(effect.dropped_notifications);
        assert!(gate.active_banners().is_empty());
        assert!(gate.active_toasts().is_empty());

        gate.track_banner(103);
        gate.track_toast(204);
        let lock_effect = gate.revoke_presentation(3);
        assert!(lock_effect.dropped_notifications);
        assert_eq!(gate.generation(), 3);
        assert!(gate.active_banners().is_empty());
        assert!(gate.active_toasts().is_empty());
    }

    #[test]
    fn editor_copies_subtrees_rejects_strong_delete_saves_differences_and_undoes() {
        let mut editor = EditorSession::open(UserProfile::default()).expect("open editor");
        let original = editor.working().clone();

        // Copy window.tray subtree: root container, child widgets, popup, nested
        // popup and trigger references are rewritten to fresh IDs.
        let new_tray = editor.copy_object("window.tray").expect("copy window.tray");
        assert_eq!(new_tray, "window.tray-copy");
        let copied_tray = editor.working().object(&new_tray).expect("copied tray");
        assert!(copied_tray.parent.is_none());
        assert_eq!(
            copied_tray.config_str("root"),
            Some("container.tray-root-copy")
        );
        let copied_popup = editor
            .working()
            .object("popup.quick-settings-copy")
            .expect("copied popup");
        assert_eq!(
            copied_popup.parent.as_ref().map(ObjectId::as_str),
            Some("window.tray-copy")
        );
        let copied_details = editor
            .working()
            .object("popup.network-details-copy")
            .expect("copied nested popup");
        assert_eq!(
            copied_details.parent.as_ref().map(ObjectId::as_str),
            Some("widget.network-copy")
        );
        assert_eq!(
            copied_details.config_str("parent_popup"),
            Some("popup.quick-settings-copy")
        );
        let copied_trigger = editor
            .working()
            .object("widget.quick-settings-trigger-copy")
            .expect("copied trigger");
        assert_eq!(
            copied_trigger.config_str("popup"),
            Some("popup.quick-settings-copy")
        );
        assert_eq!(
            copied_trigger.config_str_list("triggers"),
            vec![
                "widget.network-copy",
                "widget.audio-copy",
                "widget.battery-copy"
            ]
        );

        // Deleting an object with unresolved strong references fails and leaves
        // the working document intact.
        let before_delete = editor.working().clone();
        let delete_error = editor
            .delete_object("container.tray-root")
            .expect_err("strong reference must reject deletion");
        assert!(delete_error.iter().any(|msg| msg.contains("强引用")));
        assert_eq!(editor.working(), &before_delete);

        // Switch style, save differences, and verify only differences are stored.
        editor
            .switch_style("style.taskbar-floating")
            .expect("style");
        let saved = editor.save_differences().expect("save diff");
        assert_eq!(
            saved.selected_layout.as_deref(),
            Some(WINDOWS_DEFAULT_LAYOUT_ID)
        );
        assert_eq!(
            saved
                .style_overrides
                .get(WINDOWS_DEFAULT_LAYOUT_ID)
                .map(String::as_str),
            Some("style.taskbar-floating")
        );
        assert!(saved
            .objects
            .iter()
            .any(|obj| obj.id.as_str() == "window.tray-copy"));
        assert!(!saved
            .objects
            .iter()
            .any(|obj| obj.id.as_str() == "window.desktop"));

        // Undo restores full snapshots back to the initial state; redo reapplies.
        assert!(editor.undo());
        assert_eq!(editor.working().style_id, original.style_id);
        assert!(editor.undo());
        assert_eq!(editor.working(), &original);
        assert!(editor.redo());
        assert!(editor.working().contains("window.tray-copy"));

        // Switch layout preset to compat and export/import round-trip.
        editor
            .switch_layout(WINDOWS_COMPAT_LAYOUT_ID)
            .expect("switch to compat");
        assert_eq!(
            editor.working().layout_id,
            windows_compat_layout().layout_id
        );
        editor
            .save_as_preset("layout.user-custom")
            .expect("save preset");
        assert!(editor.saved_presets().contains_key("layout.user-custom"));
        let exported = editor.export_toml().expect("export");
        editor.import_toml(&exported).expect("import valid");
        let before_bad_import = editor.working().clone();
        assert!(editor
            .import_toml("schema = \"wrong\"\nversion = 99")
            .is_err());
        assert_eq!(editor.working(), &before_bad_import);
    }

    #[test]
    fn editor_save_preserves_missing_id_overrides_until_provider_reinstalled() {
        let mut profile = UserProfile::default();
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "widget.temporarily-missing",
            &["config", "detail"],
            toml::Value::String("percent".into()),
        );
        let mut editor = EditorSession::open(profile).expect("open editor");
        assert!(!editor.working().contains("widget.temporarily-missing"));
        assert!(editor
            .diagnostics()
            .iter()
            .any(|line| line.contains("widget.temporarily-missing")));

        // An unrelated edit and ordinary save must not drop the override whose
        // object is currently missing.
        editor
            .switch_style("style.taskbar-floating")
            .expect("style");
        let saved = editor.save_differences().expect("save");
        assert!(
            saved.overrides.iter().any(|entry| {
                entry.layout_id == WINDOWS_DEFAULT_LAYOUT_ID
                    && entry.object_id.as_str() == "widget.temporarily-missing"
                    && entry.path == vec!["config".to_string(), "detail".to_string()]
            }),
            "{:?}",
            saved.overrides
        );
        assert_eq!(
            saved
                .style_overrides
                .get(WINDOWS_DEFAULT_LAYOUT_ID)
                .map(String::as_str),
            Some("style.taskbar-floating")
        );
        assert!(!saved
            .overrides
            .iter()
            .any(|entry| entry.object_id.as_str() == "window.tasks"));

        // Reinstalling the provider with the same stable ID restores the
        // original user value.
        let mut reinstalled_default = windows_default_layout();
        reinstalled_default.objects.push(LayoutObject {
            id: ObjectId::new("widget.temporarily-missing"),
            kind: ObjectKind::Widget,
            parent: Some(ObjectId::new("container.tray-root")),
            config: toml::Table::new(),
        });
        let merged = merge_layout(&reinstalled_default, &saved);
        assert!(
            merged.preserved_overrides.is_empty(),
            "{:?}",
            merged.diagnostics
        );
        assert_eq!(
            merged
                .layout
                .object("widget.temporarily-missing")
                .unwrap()
                .config_str("detail"),
            Some("percent")
        );
    }

    #[test]
    fn editor_undo_and_redo_save_against_the_matching_preset_baseline() {
        let mut editor = EditorSession::open(UserProfile::default()).expect("open editor");
        let default_layout = windows_default_layout();
        let compat_layout = windows_compat_layout();
        assert_eq!(editor.working(), &default_layout);

        editor
            .switch_layout(WINDOWS_COMPAT_LAYOUT_ID)
            .expect("switch to compat");
        assert_eq!(editor.working(), &compat_layout);
        assert!(editor.undo());
        assert_eq!(editor.working(), &default_layout);

        // Saving after undoing back to the default preset uses the default
        // baseline, so no taskbar value from the compat snapshot leaks in.
        let saved_default = editor.save_differences().expect("save default");
        assert_eq!(
            saved_default.selected_layout.as_deref(),
            Some(WINDOWS_DEFAULT_LAYOUT_ID)
        );
        assert!(
            saved_default.overrides.is_empty(),
            "{:?}",
            saved_default.overrides
        );
        assert!(saved_default.objects.is_empty());
        assert!(saved_default.removed_objects.is_empty());
        assert!(saved_default.style_overrides.is_empty());
        assert_eq!(
            merge_layout(&default_layout, &saved_default).layout,
            default_layout
        );
        assert_eq!(
            merge_layout(&compat_layout, &saved_default).layout,
            compat_layout
        );

        // Redo returns to compat; saving then diffs against compat, not default.
        assert!(editor.redo());
        assert_eq!(editor.working(), &compat_layout);
        let saved_compat = editor.save_differences().expect("save compat");
        assert_eq!(
            saved_compat.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
        assert!(
            saved_compat.overrides.is_empty(),
            "{:?}",
            saved_compat.overrides
        );
        assert!(saved_compat.objects.is_empty());
        assert!(saved_compat.removed_objects.is_empty());
        assert_eq!(
            merge_layout(&compat_layout, &saved_compat).layout,
            compat_layout
        );
        assert_eq!(
            merge_layout(&default_layout, &saved_compat).layout,
            default_layout
        );

        // Later upgrade defaults are still inherited independently for both
        // presets without touching the saved overrides.
        let mut upgraded_default = default_layout.clone();
        upgraded_default
            .object_mut("window.tasks")
            .unwrap()
            .set_config_path(
                &["config".into(), "style".into()],
                toml::Value::String("style.upgraded".into()),
            )
            .unwrap();
        let mut upgraded_compat = compat_layout.clone();
        upgraded_compat
            .object_mut("window.tray")
            .unwrap()
            .set_config_path(
                &["config".into(), "new_default_field".into()],
                toml::Value::String("inherited".into()),
            )
            .unwrap();
        let merged_default = merge_layout(&upgraded_default, &saved_default);
        assert_eq!(
            merged_default
                .layout
                .object("window.tasks")
                .unwrap()
                .config_str("style"),
            Some("style.upgraded")
        );
        let merged_compat = merge_layout(&upgraded_compat, &saved_compat);
        assert_eq!(
            merged_compat
                .layout
                .object("window.tray")
                .unwrap()
                .config_str("new_default_field"),
            Some("inherited")
        );
    }

    #[test]
    fn playground_simulation_never_writes_current_layout_and_shares_diagnostics() {
        let registry = official_registry();
        let catalog = HostCatalog::bundled_official();
        let editor = EditorSession::open(UserProfile::default()).expect("open editor");
        let baseline_working = editor.working().clone();
        let baseline_profile = editor.saved_profile().clone();

        let mut playground = editor.open_playground();
        playground.set_breakpoint(PlaygroundOrientation::Vertical, 1080, 1920);
        playground.set_window_state(SimulatedWindowState::Fullscreen);
        playground.set_outputs(vec![("DP-1".into(), 1.5), ("HDMI-1".into(), 1.0)]);
        playground.set_theme("style.high-contrast");
        playground.push_simulated_receipt("service.network", "offline", "模拟网络离线");

        // Valid hot reload increments counter.
        let first_candidate = windows_default_layout();
        assert!(playground.hot_reload(first_candidate.clone(), &registry, &catalog));
        assert_eq!(playground.hot_reload_count, 1);
        assert_eq!(playground.preview_layout(), &first_candidate);

        // A second distinct valid snapshot replaces the preview.
        let mut second_candidate = windows_default_layout();
        second_candidate.style_id = "style.taskbar-floating".into();
        assert!(playground.hot_reload(second_candidate.clone(), &registry, &catalog));
        assert_eq!(playground.hot_reload_count, 2);
        assert_eq!(playground.preview_layout(), &second_candidate);

        // Invalid hot reload reports diagnostics and keeps last valid preview.
        let mut invalid_candidate = windows_default_layout();
        invalid_candidate.objects.push(LayoutObject {
            id: ObjectId::new("popup.orphan"),
            kind: ObjectKind::Popup,
            parent: None,
            config: toml::Table::new(),
        });
        assert!(!playground.hot_reload(invalid_candidate, &registry, &catalog));
        assert!(!playground.diagnostics.is_empty());
        assert_eq!(
            playground.diagnostics,
            diagnose_layout(&second_candidate_with_orphan(), &registry, &catalog)
        );
        assert!(!playground.preview_layout().contains("popup.orphan"));
        assert_eq!(playground.preview_layout(), &second_candidate);

        playground.close();

        // Closing Playground leaves the editor's working layout and saved
        // profile completely untouched.
        assert_eq!(editor.working(), &baseline_working);
        assert_eq!(editor.saved_profile(), &baseline_profile);
    }

    fn second_candidate_with_orphan() -> LayoutDocument {
        let mut candidate = windows_default_layout();
        candidate.style_id = "style.taskbar-floating".into();
        candidate.objects.push(LayoutObject {
            id: ObjectId::new("popup.orphan"),
            kind: ObjectKind::Popup,
            parent: None,
            config: toml::Table::new(),
        });
        candidate
    }
}
