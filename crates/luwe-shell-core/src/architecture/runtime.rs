//! Multi-output and workspace bindings, core facts/generations and Behavior
//! request merging (M-200, M-202, C-208, AC-206, AC-208).

use std::collections::{BTreeMap, BTreeSet};

use crate::model::Rect;

use super::config::{LayoutDocument, LayoutObject, ObjectId, ObjectKind};

// ---------------------------------------------------------------------------
// Output and workspace bindings
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum OutputBinding {
    Fixed(String),
    FollowCurrent,
    All,
    Primary,
}

impl OutputBinding {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "all" => Ok(Self::All),
            "follow-current" => Ok(Self::FollowCurrent),
            "primary" => Ok(Self::Primary),
            other if other.starts_with("fixed:") => {
                let target = &other["fixed:".len()..];
                if target.is_empty() {
                    return Err("fixed:<id> 需要目标 ID".to_string());
                }
                Ok(Self::Fixed(target.to_string()))
            }
            other => Err(format!("未知输出绑定：{other}")),
        }
    }

    pub fn canonical(&self) -> String {
        match self {
            OutputBinding::Fixed(target) => format!("fixed:{target}"),
            OutputBinding::FollowCurrent => "follow-current".to_string(),
            OutputBinding::All => "all".to_string(),
            OutputBinding::Primary => "primary".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum WorkspaceBinding {
    Fixed(String),
    FollowCurrent,
    All,
}

impl WorkspaceBinding {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "all" => Ok(Self::All),
            "follow-current" => Ok(Self::FollowCurrent),
            other if other.starts_with("fixed:") => {
                let target = &other["fixed:".len()..];
                if target.is_empty() {
                    return Err("fixed:<id> 需要目标 ID".to_string());
                }
                Ok(Self::Fixed(target.to_string()))
            }
            other => Err(format!("未知工作区绑定：{other}")),
        }
    }

    pub fn canonical(&self) -> String {
        match self {
            WorkspaceBinding::Fixed(target) => format!("fixed:{target}"),
            WorkspaceBinding::FollowCurrent => "follow-current".to_string(),
            WorkspaceBinding::All => "all".to_string(),
        }
    }
}

fn nearest_group<'a>(
    document: &'a LayoutDocument,
    object: &'a LayoutObject,
) -> Option<&'a LayoutObject> {
    if object.kind == ObjectKind::WindowGroup {
        return Some(object);
    }
    let mut current = object.parent.clone();
    let mut seen = BTreeSet::new();
    while let Some(parent) = current {
        if !seen.insert(parent.as_str().to_string()) {
            return None;
        }
        let parent_object = document.object(parent.as_str())?;
        if parent_object.kind == ObjectKind::WindowGroup {
            return Some(parent_object);
        }
        current = parent_object.parent.clone();
    }
    None
}

pub fn resolve_output_binding(document: &LayoutDocument, object: &LayoutObject) -> OutputBinding {
    let explicit = object
        .config_str("output")
        .and_then(|value| OutputBinding::parse(value).ok());
    if let Some(binding) = explicit {
        return binding;
    }
    if let Some(group) = nearest_group(document, object) {
        if let Some(binding) = group
            .config_str("output")
            .and_then(|value| OutputBinding::parse(value).ok())
        {
            return binding;
        }
    }
    OutputBinding::All
}

pub fn resolve_workspace_binding(
    document: &LayoutDocument,
    object: &LayoutObject,
    overrides: &BTreeMap<String, WorkspaceBinding>,
) -> WorkspaceBinding {
    if let Some(binding) = overrides.get(object.id.as_str()) {
        return binding.clone();
    }
    let explicit = object
        .config_str("workspace")
        .and_then(|value| WorkspaceBinding::parse(value).ok());
    if let Some(binding) = explicit {
        return binding;
    }
    if let Some(group) = nearest_group(document, object) {
        if let Some(binding) = group
            .config_str("workspace")
            .and_then(|value| WorkspaceBinding::parse(value).ok())
        {
            return binding;
        }
    }
    WorkspaceBinding::All
}

// ---------------------------------------------------------------------------
// Multi-output runtime
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputTopology {
    pub output_id: String,
    pub enabled: bool,
    pub authorized: bool,
    pub current_workspace: Option<String>,
    pub workspaces: Vec<String>,
}

impl OutputTopology {
    pub fn usable(&self) -> bool {
        self.enabled && self.authorized
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatTopology {
    pub seat_id: String,
    pub current_output: Option<String>,
    pub primary_output: Option<String>,
    pub outputs: Vec<OutputTopology>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeInstance {
    pub object_id: ObjectId,
    pub output_id: String,
    pub output_binding: OutputBinding,
    pub workspace_binding: WorkspaceBinding,
    pub workspaces: Vec<String>,
    pub present: bool,
    pub authorized: bool,
    pub generation: u64,
    pub open_popups: Vec<ObjectId>,
    pub focus: Option<ObjectId>,
}

impl RuntimeInstance {
    pub fn visible_in(&self, workspace_id: &str) -> bool {
        self.present
            && self.authorized
            && self
                .workspaces
                .iter()
                .any(|workspace| workspace == workspace_id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RuntimeDelta {
    pub created: Vec<RuntimeInstance>,
    pub moved: Vec<RuntimeInstance>,
    pub revoked: Vec<RuntimeInstance>,
}

#[derive(Clone, Debug)]
pub struct MultiOutputRuntime {
    document: LayoutDocument,
    seat_id: String,
    generation: u64,
    instances: BTreeMap<(String, String), RuntimeInstance>,
    workspace_overrides: BTreeMap<String, WorkspaceBinding>,
}

impl MultiOutputRuntime {
    pub fn new(seat_id: impl Into<String>, document: LayoutDocument) -> Self {
        Self {
            document,
            seat_id: seat_id.into(),
            generation: 0,
            instances: BTreeMap::new(),
            workspace_overrides: BTreeMap::new(),
        }
    }

    pub fn seat_id(&self) -> &str {
        &self.seat_id
    }

    pub fn document(&self) -> &LayoutDocument {
        &self.document
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn instances(&self) -> Vec<&RuntimeInstance> {
        self.instances.values().collect()
    }

    pub fn instance(&self, output_id: &str, object_id: &str) -> Option<&RuntimeInstance> {
        self.instances
            .get(&(output_id.to_string(), object_id.to_string()))
    }

    pub fn instance_mut(
        &mut self,
        output_id: &str,
        object_id: &str,
    ) -> Option<&mut RuntimeInstance> {
        self.instances
            .get_mut(&(output_id.to_string(), object_id.to_string()))
    }

    /// Whether a hit on this output/object can still reach a visible surface.
    pub fn accepts_hit(&self, output_id: &str, object_id: &ObjectId) -> bool {
        self.instance(output_id, object_id.as_str())
            .is_some_and(|instance| instance.present && instance.authorized)
    }

    pub fn set_workspace_override(&mut self, window_id: &ObjectId, binding: WorkspaceBinding) {
        self.workspace_overrides
            .insert(window_id.as_str().to_string(), binding);
    }

    pub fn workspace_override(&self, window_id: &ObjectId) -> Option<&WorkspaceBinding> {
        self.workspace_overrides.get(window_id.as_str())
    }

    /// Applies a new authoritative topology and updates per-output instances.
    /// Disconnected outputs are revoked immediately; a later reconnect builds
    /// a fresh instance from the stable binding without old popups or focus.
    ///
    /// A topology for another seat or an older generation is ignored: this
    /// runtime never adopts another seat's outputs or migrates surfaces there.
    pub fn apply_topology(&mut self, topology: SeatTopology, generation: u64) -> RuntimeDelta {
        if topology.seat_id != self.seat_id || generation < self.generation {
            return RuntimeDelta::default();
        }
        self.generation = generation;
        let mut delta = RuntimeDelta::default();

        let usable: BTreeSet<String> = topology
            .outputs
            .iter()
            .filter(|output| output.usable())
            .map(|output| output.output_id.clone())
            .collect();
        let mut desired: BTreeMap<(String, String), RuntimeInstance> = BTreeMap::new();
        for object in &self.document.objects {
            if !matches!(object.kind, ObjectKind::Window | ObjectKind::WindowGroup) {
                continue;
            }
            let output_binding = resolve_output_binding(&self.document, object);
            let workspace_binding =
                resolve_workspace_binding(&self.document, object, &self.workspace_overrides);
            for output_id in self.target_outputs(&output_binding, &usable, &topology) {
                let output = topology
                    .outputs
                    .iter()
                    .find(|output| output.output_id == output_id)
                    .expect("target output is in usable set");
                let workspaces = resolve_workspaces(&workspace_binding, output);
                if workspaces.is_empty() {
                    continue;
                }
                desired.insert(
                    (output_id.clone(), object.id.as_str().to_string()),
                    RuntimeInstance {
                        object_id: object.id.clone(),
                        output_id,
                        output_binding: output_binding.clone(),
                        workspace_binding: workspace_binding.clone(),
                        workspaces,
                        present: true,
                        authorized: true,
                        generation,
                        open_popups: Vec::new(),
                        focus: None,
                    },
                );
            }
        }

        let existing = std::mem::take(&mut self.instances);
        let mut next = BTreeMap::new();
        for (key, mut instance) in desired {
            if let Some(old) = existing.get(&key) {
                // A still-connected instance keeps its transient focus and
                // popup stack and its instance generation across unrelated
                // topology updates; only a rebuilt instance gets a new one.
                instance.open_popups = old.open_popups.clone();
                instance.focus = old.focus.clone();
                instance.generation = old.generation;
            } else {
                // A stable object whose binding now targets another output is
                // surfaced as moved; the old output is revoked below.
                if let Some(old) = existing.values().find(|old| {
                    old.object_id == instance.object_id && old.output_id != instance.output_id
                }) {
                    delta.moved.push(old.clone());
                }
                delta.created.push(instance.clone());
            }
            next.insert(key, instance);
        }
        for (key, mut old) in existing {
            if next.contains_key(&key) {
                continue;
            }
            // Disconnected, unauthorized or re-bound instances lose their
            // surface, menus and focus immediately; reconnecting builds a
            // fresh instance from the stable ID and never restores old popups.
            old.present = false;
            old.authorized = false;
            old.open_popups.clear();
            old.focus = None;
            delta.revoked.push(old);
        }
        self.instances = next;
        delta
    }

    fn target_outputs(
        &self,
        binding: &OutputBinding,
        usable: &BTreeSet<String>,
        topology: &SeatTopology,
    ) -> Vec<String> {
        match binding {
            OutputBinding::All => usable.iter().cloned().collect(),
            OutputBinding::Fixed(target) => usable
                .contains(target)
                .then(|| target.clone())
                .into_iter()
                .collect(),
            OutputBinding::FollowCurrent => topology
                .current_output
                .as_deref()
                .filter(|current| usable.contains(*current))
                .map(|current| current.to_string())
                .into_iter()
                .collect(),
            OutputBinding::Primary => topology
                .primary_output
                .as_deref()
                .filter(|primary| usable.contains(*primary))
                .map(|primary| primary.to_string())
                .into_iter()
                .collect(),
        }
    }

    /// Explicit permission revocation for one output. The surface, menus and
    /// focus are dropped immediately; nothing is re-routed to another output.
    pub fn revoke_output(&mut self, output_id: &str) -> Vec<RuntimeInstance> {
        let revoked: Vec<RuntimeInstance> = self
            .instances
            .values()
            .filter(|instance| instance.output_id == output_id)
            .map(|instance| {
                let mut revoked = instance.clone();
                revoked.present = false;
                revoked.authorized = false;
                revoked.open_popups.clear();
                revoked.focus = None;
                revoked
            })
            .collect();
        self.instances.retain(|(output, _), _| output != output_id);
        revoked
    }

    pub fn open_popup(
        &mut self,
        output_id: &str,
        object_id: &ObjectId,
        popup_id: &ObjectId,
    ) -> bool {
        match self.instance_mut(output_id, object_id.as_str()) {
            Some(instance) if instance.present && instance.authorized => {
                if !instance.open_popups.contains(popup_id) {
                    instance.open_popups.push(popup_id.clone());
                }
                true
            }
            _ => false,
        }
    }

    pub fn close_popup(
        &mut self,
        output_id: &str,
        object_id: &ObjectId,
        popup_id: &ObjectId,
    ) -> bool {
        match self.instance_mut(output_id, object_id.as_str()) {
            Some(instance) => {
                let before = instance.open_popups.len();
                instance.open_popups.retain(|popup| popup != popup_id);
                instance.open_popups.len() != before
            }
            None => false,
        }
    }

    pub fn focus(&mut self, output_id: &str, object_id: &ObjectId, target: &ObjectId) -> bool {
        match self.instance_mut(output_id, object_id.as_str()) {
            Some(instance) if instance.present && instance.authorized => {
                instance.focus = Some(target.clone());
                true
            }
            _ => false,
        }
    }
}

fn resolve_workspaces(binding: &WorkspaceBinding, output: &OutputTopology) -> Vec<String> {
    match binding {
        WorkspaceBinding::All => output.workspaces.clone(),
        WorkspaceBinding::Fixed(target) => {
            if output.workspaces.contains(target) {
                vec![target.clone()]
            } else {
                Vec::new()
            }
        }
        WorkspaceBinding::FollowCurrent => output.current_workspace.clone().into_iter().collect(),
    }
}

// ---------------------------------------------------------------------------
// Core facts and generations
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentFact {
    pub seat_id: String,
    pub output_id: String,
    pub workspace_id: String,
    pub window_id: Option<String>,
    pub generation: u64,
    pub revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FactOutcome {
    Accepted,
    Stale,
    Mismatch,
}

#[derive(Clone, Debug, Default)]
pub struct CoreFacts {
    seat_id: String,
    generation: u64,
    scopes: BTreeMap<(String, String, String), u64>,
}

impl CoreFacts {
    pub fn new(seat_id: impl Into<String>, generation: u64) -> Self {
        Self {
            seat_id: seat_id.into(),
            generation,
            scopes: BTreeMap::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn advance_generation(&mut self, generation: u64) {
        if generation != self.generation {
            self.scopes.clear();
        }
        self.generation = generation;
    }

    /// Only facts from the current generation and a newer revision for the
    /// same seat/output/workspace scope change the read model.
    pub fn accept_fact(&mut self, fact: &EnvironmentFact) -> FactOutcome {
        if fact.generation != self.generation {
            return FactOutcome::Stale;
        }
        if fact.seat_id != self.seat_id {
            return FactOutcome::Mismatch;
        }
        let key = (
            fact.seat_id.clone(),
            fact.output_id.clone(),
            fact.workspace_id.clone(),
        );
        if fact.revision <= self.scopes.get(&key).copied().unwrap_or(0) {
            return FactOutcome::Stale;
        }
        self.scopes.insert(key, fact.revision);
        FactOutcome::Accepted
    }
}

// ---------------------------------------------------------------------------
// Behavior requests
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BehaviorProperty {
    Visibility,
    Placement,
    Layer,
    Activation,
    Reserve,
}

impl BehaviorProperty {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "visibility" => Some(Self::Visibility),
            "placement" => Some(Self::Placement),
            "layer" => Some(Self::Layer),
            "activation" => Some(Self::Activation),
            "reserve" => Some(Self::Reserve),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MergeStrategy {
    Priority,
    Exclusive,
    Additive,
    Multiply,
    Custom,
}

impl MergeStrategy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "priority" => Some(Self::Priority),
            "exclusive" => Some(Self::Exclusive),
            "additive" => Some(Self::Additive),
            "multiply" => Some(Self::Multiply),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BehaviorValue {
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Text(String),
    Rectangle(Rect),
}

impl BehaviorValue {
    pub fn numeric(&self) -> Option<f64> {
        match self {
            BehaviorValue::Integer(value) => Some(*value as f64),
            BehaviorValue::Float(value) => Some(*value),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BehaviorRequest {
    pub behavior_id: String,
    pub property: BehaviorProperty,
    pub strategy: MergeStrategy,
    pub fact: EnvironmentFact,
    pub priority: u8,
    pub value: BehaviorValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MergedBehavior {
    pub property: BehaviorProperty,
    pub strategy: MergeStrategy,
    pub winner: String,
    pub value: BehaviorValue,
    pub accepted: bool,
    pub diagnostics: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BehaviorOutcome {
    Accepted,
    Stale,
    Mismatch,
    Rejected,
}

/// Checks generation, seat and scope before a Behavior request is merged.
pub fn evaluate_behavior_request(facts: &CoreFacts, request: &BehaviorRequest) -> BehaviorOutcome {
    if request.fact.generation != facts.generation() {
        return BehaviorOutcome::Stale;
    }
    if request.fact.seat_id != facts.seat_id {
        return BehaviorOutcome::Mismatch;
    }
    let key = (
        request.fact.seat_id.clone(),
        request.fact.output_id.clone(),
        request.fact.workspace_id.clone(),
    );
    if request.fact.revision <= facts.scope_revision(&key).unwrap_or(0) {
        return BehaviorOutcome::Stale;
    }
    BehaviorOutcome::Accepted
}

impl CoreFacts {
    pub fn scope_revision(&self, key: &(String, String, String)) -> Option<u64> {
        self.scopes.get(key).copied()
    }
}

/// Merges requests for the same property and declared strategy. The winner is
/// deterministic and lower-priority or conflicting requests become diagnostics.
pub fn merge_behavior_requests(requests: &[BehaviorRequest]) -> Vec<MergedBehavior> {
    let mut groups: BTreeMap<(BehaviorProperty, MergeStrategy), Vec<&BehaviorRequest>> =
        BTreeMap::new();
    for request in requests {
        groups
            .entry((request.property, request.strategy))
            .or_default()
            .push(request);
    }
    let mut merged = Vec::new();
    for ((property, strategy), members) in groups {
        let mut ordered: Vec<&BehaviorRequest> = members.clone();
        ordered.sort_by(|left, right| {
            right
                .priority
                .cmp(&left.priority)
                .then_with(|| left.behavior_id.cmp(&right.behavior_id))
        });
        let Some(winner) = ordered.first().copied() else {
            continue;
        };
        let mut diagnostics = Vec::new();
        if strategy == MergeStrategy::Exclusive && ordered.len() > 1 {
            diagnostics.push(format!(
                "Exclusive 策略下 {} 的冲突请求：{}",
                winner.behavior_id,
                ordered
                    .iter()
                    .skip(1)
                    .map(|request| request.behavior_id.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            ));
        }
        let (value, accepted) = match strategy {
            MergeStrategy::Additive => {
                let total: Option<f64> = ordered
                    .iter()
                    .map(|request| request.value.numeric())
                    .collect::<Option<Vec<f64>>>()
                    .map(|values| values.into_iter().sum());
                match total {
                    Some(total) => {
                        let value = if total.fract() == 0.0 {
                            BehaviorValue::Integer(total as i64)
                        } else {
                            BehaviorValue::Float(total)
                        };
                        (value, true)
                    }
                    None => {
                        diagnostics.push(format!(
                            "{} 的 Additive 合并需要数值，无法叠加",
                            winner.behavior_id
                        ));
                        (winner.value.clone(), false)
                    }
                }
            }
            MergeStrategy::Multiply => {
                let product: Option<f64> = ordered
                    .iter()
                    .map(|request| request.value.numeric())
                    .collect::<Option<Vec<f64>>>()
                    .map(|values| values.into_iter().product());
                match product {
                    Some(product) => {
                        let value = if product.fract() == 0.0 {
                            BehaviorValue::Integer(product as i64)
                        } else {
                            BehaviorValue::Float(product)
                        };
                        (value, true)
                    }
                    None => {
                        diagnostics.push(format!(
                            "{} 的 Multiply 合并需要数值，无法叠加",
                            winner.behavior_id
                        ));
                        (winner.value.clone(), false)
                    }
                }
            }
            MergeStrategy::Priority | MergeStrategy::Exclusive => (winner.value.clone(), true),
            MergeStrategy::Custom => {
                // Custom needs a versioned adjudicator; with none registered the
                // request is rejected rather than silently merged.
                diagnostics.push(format!(
                    "{} 声明 Custom 但未注册裁决器，拒绝合并",
                    winner.behavior_id
                ));
                (winner.value.clone(), false)
            }
        };
        merged.push(MergedBehavior {
            property,
            strategy,
            winner: winner.behavior_id.clone(),
            value,
            accepted,
            diagnostics,
        });
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::config::windows_default_layout;

    fn config(source: &str) -> toml::Table {
        toml::from_str(source).expect("valid test config")
    }

    fn extra_window(id: &str, output: &str, workspace: &str) -> Vec<LayoutObject> {
        let root_id = format!("container.{id}-root");
        vec![
            LayoutObject {
                id: ObjectId::new(id),
                kind: ObjectKind::Window,
                parent: None,
                config: config(&format!(
                    "output = \"{output}\"\nworkspace = \"{workspace}\"\nroot = \"{root_id}\""
                )),
            },
            LayoutObject {
                id: ObjectId::new(root_id),
                kind: ObjectKind::Container,
                parent: Some(ObjectId::new(id)),
                config: config("mode = \"Managed\""),
            },
        ]
    }

    fn runtime_document() -> LayoutDocument {
        let mut document = windows_default_layout();
        document
            .objects
            .extend(extra_window("window.fixed", "fixed:a1", "fixed:work"));
        document.objects.extend(extra_window(
            "window.follow",
            "follow-current",
            "follow-current",
        ));
        document
            .objects
            .extend(extra_window("window.primary", "primary", "all"));
        document
    }

    fn output(
        id: &str,
        workspaces: &[&str],
        current_workspace: &str,
        enabled: bool,
        authorized: bool,
    ) -> OutputTopology {
        OutputTopology {
            output_id: id.to_string(),
            enabled,
            authorized,
            current_workspace: Some(current_workspace.to_string()),
            workspaces: workspaces
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
        }
    }

    fn topology(
        current_output: Option<&str>,
        primary_output: Option<&str>,
        outputs: Vec<OutputTopology>,
    ) -> SeatTopology {
        SeatTopology {
            seat_id: "seat-1".to_string(),
            current_output: current_output.map(str::to_string),
            primary_output: primary_output.map(str::to_string),
            outputs,
        }
    }

    fn two_outputs(current_output: Option<&str>) -> SeatTopology {
        topology(
            current_output,
            Some("a1"),
            vec![
                output("a1", &["work", "read"], "work", true, true),
                output("a2", &["work", "read"], "read", true, true),
            ],
        )
    }

    fn fact(generation: u64, revision: u64) -> EnvironmentFact {
        EnvironmentFact {
            seat_id: "seat-1".into(),
            output_id: "a1".into(),
            workspace_id: "work".into(),
            window_id: Some("w1".into()),
            generation,
            revision,
        }
    }

    fn behavior_request(
        id: &str,
        property: BehaviorProperty,
        strategy: MergeStrategy,
        priority: u8,
        value: BehaviorValue,
        revision: u64,
    ) -> BehaviorRequest {
        BehaviorRequest {
            behavior_id: id.into(),
            property,
            strategy,
            fact: fact(3, revision),
            priority,
            value,
        }
    }

    #[test]
    fn bindings_parse_and_inherit_from_the_nearest_group() {
        assert_eq!(OutputBinding::parse("all"), Ok(OutputBinding::All));
        assert_eq!(
            OutputBinding::parse("fixed:HDMI-1"),
            Ok(OutputBinding::Fixed("HDMI-1".into()))
        );
        assert_eq!(
            OutputBinding::parse("follow-current"),
            Ok(OutputBinding::FollowCurrent)
        );
        assert!(OutputBinding::parse("fixed:").is_err());
        assert_eq!(
            WorkspaceBinding::parse("fixed:work"),
            Ok(WorkspaceBinding::Fixed("work".into()))
        );

        let document = runtime_document();
        let tasks = document.object("window.tasks").expect("window.tasks");
        assert_eq!(resolve_output_binding(&document, tasks), OutputBinding::All);
        assert_eq!(
            resolve_workspace_binding(&document, tasks, &BTreeMap::new()),
            WorkspaceBinding::All
        );
        let desktop = document.object("window.desktop").expect("desktop");
        assert_eq!(
            resolve_output_binding(&document, desktop),
            OutputBinding::All
        );

        let mut overrides = BTreeMap::new();
        overrides.insert("window.tasks".to_string(), WorkspaceBinding::FollowCurrent);
        assert_eq!(
            resolve_workspace_binding(&document, tasks, &overrides),
            WorkspaceBinding::FollowCurrent
        );
    }

    #[test]
    fn core_facts_reject_stale_generations_revisions_and_foreign_seats() {
        let mut facts = CoreFacts::new("seat-1", 3);
        assert_eq!(facts.accept_fact(&fact(3, 10)), FactOutcome::Accepted);
        assert_eq!(facts.accept_fact(&fact(3, 10)), FactOutcome::Stale);
        assert_eq!(facts.accept_fact(&fact(3, 11)), FactOutcome::Accepted);
        assert_eq!(facts.accept_fact(&fact(2, 12)), FactOutcome::Stale);
        let mut foreign = fact(3, 12);
        foreign.seat_id = "seat-2".into();
        assert_eq!(facts.accept_fact(&foreign), FactOutcome::Mismatch);

        facts.advance_generation(4);
        assert_eq!(facts.accept_fact(&fact(3, 20)), FactOutcome::Stale);
        assert_eq!(facts.accept_fact(&fact(4, 1)), FactOutcome::Accepted);
    }

    #[test]
    fn behavior_requests_must_match_the_current_generation_and_scope() {
        let mut facts = CoreFacts::new("seat-1", 3);
        assert_eq!(facts.accept_fact(&fact(3, 10)), FactOutcome::Accepted);
        let request = behavior_request(
            "behavior.auto-dock",
            BehaviorProperty::Placement,
            MergeStrategy::Priority,
            1,
            BehaviorValue::Text("bottom".into()),
            11,
        );
        assert_eq!(
            evaluate_behavior_request(&facts, &request),
            BehaviorOutcome::Accepted
        );
        let stale = behavior_request(
            "behavior.auto-dock",
            BehaviorProperty::Placement,
            MergeStrategy::Priority,
            1,
            BehaviorValue::Text("bottom".into()),
            10,
        );
        assert_eq!(
            evaluate_behavior_request(&facts, &stale),
            BehaviorOutcome::Stale
        );
        let mut old_generation = stale.clone();
        old_generation.fact.revision = 12;
        old_generation.fact.generation = 2;
        assert_eq!(
            evaluate_behavior_request(&facts, &old_generation),
            BehaviorOutcome::Stale
        );
        let mut other_seat = request.clone();
        other_seat.fact.seat_id = "seat-2".into();
        assert_eq!(
            evaluate_behavior_request(&facts, &other_seat),
            BehaviorOutcome::Mismatch
        );
    }

    #[test]
    fn behavior_merging_applies_declared_strategies_in_stable_order() {
        let priority = merge_behavior_requests(&[
            behavior_request(
                "behavior.low",
                BehaviorProperty::Visibility,
                MergeStrategy::Priority,
                1,
                BehaviorValue::Text("hidden".into()),
                11,
            ),
            behavior_request(
                "behavior.high",
                BehaviorProperty::Visibility,
                MergeStrategy::Priority,
                5,
                BehaviorValue::Text("visible".into()),
                11,
            ),
        ]);
        assert_eq!(priority.len(), 1);
        assert!(priority[0].accepted);
        assert_eq!(priority[0].winner, "behavior.high");
        assert_eq!(priority[0].value, BehaviorValue::Text("visible".into()));

        let exclusive = merge_behavior_requests(&[
            behavior_request(
                "behavior.auto-dock",
                BehaviorProperty::Placement,
                MergeStrategy::Exclusive,
                3,
                BehaviorValue::Text("docked".into()),
                11,
            ),
            behavior_request(
                "behavior.auto-hide",
                BehaviorProperty::Placement,
                MergeStrategy::Exclusive,
                3,
                BehaviorValue::Text("hidden".into()),
                11,
            ),
        ]);
        assert_eq!(exclusive.len(), 1);
        assert!(exclusive[0].accepted);
        assert!(!exclusive[0].diagnostics.is_empty());
        assert_eq!(exclusive[0].winner, "behavior.auto-dock");

        let additive = merge_behavior_requests(&[
            behavior_request(
                "behavior.a",
                BehaviorProperty::Reserve,
                MergeStrategy::Additive,
                1,
                BehaviorValue::Integer(64),
                11,
            ),
            behavior_request(
                "behavior.b",
                BehaviorProperty::Reserve,
                MergeStrategy::Additive,
                2,
                BehaviorValue::Integer(16),
                11,
            ),
        ]);
        assert_eq!(additive[0].value, BehaviorValue::Integer(80));
        assert!(additive[0].accepted);

        let multiply = merge_behavior_requests(&[
            behavior_request(
                "behavior.a",
                BehaviorProperty::Layer,
                MergeStrategy::Multiply,
                1,
                BehaviorValue::Float(1.5),
                11,
            ),
            behavior_request(
                "behavior.b",
                BehaviorProperty::Layer,
                MergeStrategy::Multiply,
                2,
                BehaviorValue::Integer(2),
                11,
            ),
        ]);
        assert_eq!(multiply[0].value, BehaviorValue::Integer(3));
        assert!(multiply[0].accepted);

        let custom = merge_behavior_requests(&[behavior_request(
            "behavior.custom",
            BehaviorProperty::Activation,
            MergeStrategy::Custom,
            1,
            BehaviorValue::Boolean(true),
            11,
        )]);
        assert!(!custom[0].accepted);
        assert!(!custom[0].diagnostics.is_empty());

        let non_numeric = merge_behavior_requests(&[behavior_request(
            "behavior.text",
            BehaviorProperty::Reserve,
            MergeStrategy::Additive,
            1,
            BehaviorValue::Text("wide".into()),
            11,
        )]);
        assert!(!non_numeric[0].accepted);
    }

    #[test]
    fn all_output_instances_share_configuration_but_not_focus_or_popups() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        let delta = runtime.apply_topology(two_outputs(Some("a1")), 1);
        assert!(delta.revoked.is_empty());

        // output = all expands to one independent instance per output.
        for output_id in ["a1", "a2"] {
            let desktop = runtime
                .instance(output_id, "window.desktop")
                .expect("desktop on each output");
            assert_eq!(desktop.workspaces, vec!["work", "read"]);
            assert_eq!(desktop.output_binding, OutputBinding::All);
        }
        let fixed = runtime
            .instance("a1", "window.fixed")
            .expect("fixed only on a1");
        assert_eq!(fixed.workspaces, vec!["work"]);
        assert!(runtime.instance("a2", "window.fixed").is_none());
        assert!(runtime.instance("a1", "window.follow").is_some());
        assert!(runtime.instance("a2", "window.follow").is_none());
        assert!(runtime.instance("a1", "window.primary").is_some());
        // `primary` only uses the current seat's confirmed primary output.
        assert!(runtime.instance("a2", "window.primary").is_none());

        // Popups and focus belong to one output instance only.
        let desktop_id = ObjectId::new("window.desktop");
        let popup = ObjectId::new("popup.start-menu");
        assert!(runtime.open_popup("a1", &desktop_id, &popup));
        assert!(runtime.focus("a1", &desktop_id, &ObjectId::new("widget.custom")));
        assert!(runtime
            .instance("a2", "window.desktop")
            .unwrap()
            .open_popups
            .is_empty());
        assert!(runtime
            .instance("a2", "window.desktop")
            .unwrap()
            .focus
            .is_none());

        // A topology update on the same output keeps the live transient state.
        runtime.apply_topology(two_outputs(Some("a1")), 2);
        let desktop = runtime.instance("a1", "window.desktop").unwrap();
        assert_eq!(desktop.open_popups, vec![popup]);
        assert_eq!(desktop.focus, Some(ObjectId::new("widget.custom")));
    }

    #[test]
    fn workspace_overrides_only_affect_the_bound_window_on_this_seat() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        runtime.apply_topology(two_outputs(Some("a1")), 1);
        runtime.set_workspace_override(
            &ObjectId::new("window.desktop"),
            WorkspaceBinding::Fixed("read".into()),
        );
        runtime.apply_topology(two_outputs(Some("a1")), 2);
        for output_id in ["a1", "a2"] {
            assert_eq!(
                runtime
                    .instance(output_id, "window.desktop")
                    .unwrap()
                    .workspaces,
                vec!["read"]
            );
            // The other window on the same output still spans both workspaces.
            assert_eq!(
                runtime
                    .instance(output_id, "window.tasks")
                    .unwrap()
                    .workspaces,
                vec!["work", "read"]
            );
        }
        // A second Seat starts from its own runtime without inheriting the
        // first Seat's override.
        let mut other_seat = MultiOutputRuntime::new("seat-2", runtime_document());
        let mut other_topology = two_outputs(Some("a1"));
        other_topology.seat_id = "seat-2".into();
        other_seat.apply_topology(other_topology, 1);
        assert_eq!(
            other_seat
                .instance("a1", "window.desktop")
                .unwrap()
                .workspaces,
            vec!["work", "read"]
        );
    }

    #[test]
    fn disconnecting_an_output_revokes_surfaces_and_reconnect_rebuilds_fresh() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        runtime.apply_topology(two_outputs(Some("a1")), 1);
        let desktop = ObjectId::new("window.desktop");
        let popup = ObjectId::new("popup.start-menu");
        let target = ObjectId::new("widget.custom");
        runtime.open_popup("a1", &desktop, &popup);
        runtime.focus("a1", &desktop, &target);
        runtime.open_popup("a2", &desktop, &ObjectId::new("popup.other-surface"));
        runtime.focus("a2", &desktop, &ObjectId::new("widget.other"));

        // The revoked output really had a visible, focused surface with an
        // open menu before the disconnect; the other output did too.
        let live = runtime
            .instance("a1", "window.desktop")
            .expect("a1 desktop before disconnect");
        assert!(live.visible_in("work"));
        assert_eq!(live.open_popups, vec![popup.clone()]);
        assert_eq!(live.focus.as_ref(), Some(&target));
        assert!(runtime.accepts_hit("a1", &desktop));
        let other = runtime
            .instance("a2", "window.desktop")
            .expect("a2 desktop before disconnect");
        let other_popup = other.open_popups.clone();
        let other_focus = other.focus.clone();
        assert!(!other_popup.is_empty() && other_focus.is_some());

        let disconnected = topology(
            Some("a2"),
            Some("a2"),
            vec![output("a2", &["work", "read"], "read", true, true)],
        );
        let delta = runtime.apply_topology(disconnected, 2);
        let revoked = delta
            .revoked
            .iter()
            .find(|instance| {
                instance.output_id == "a1" && instance.object_id.as_str() == "window.desktop"
            })
            .expect("disconnected desktop must be reported as revoked");
        assert!(!revoked.present && !revoked.authorized);
        assert!(revoked.open_popups.is_empty());
        assert!(revoked.focus.is_none());
        assert!(!revoked.visible_in("work"));
        assert!(delta.revoked.iter().all(|instance| {
            !instance.present
                && !instance.authorized
                && instance.open_popups.is_empty()
                && instance.focus.is_none()
        }));
        assert!(runtime.instance("a1", "window.desktop").is_none());
        assert!(runtime.instance("a1", "window.fixed").is_none());
        // Stale hits against the disconnected output are rejected.
        assert!(!runtime.accepts_hit("a1", &desktop));
        assert!(!runtime.open_popup("a1", &desktop, &popup));
        assert!(!runtime.focus("a1", &desktop, &target));
        // Fixed output binding is not guessed onto another output.
        assert!(runtime.instance("a2", "window.fixed").is_none());
        // follow-current picked the new current output and has no stale state.
        let follow = runtime
            .instance("a2", "window.follow")
            .expect("follow-current migrated");
        assert!(follow.open_popups.is_empty());
        assert!(follow.focus.is_none());
        // The still-connected output keeps its own popups and focus.
        let kept = runtime.instance("a2", "window.desktop").unwrap();
        assert_eq!(kept.open_popups, other_popup);
        assert_eq!(kept.focus, other_focus);

        // Reconnecting a1 rebuilds by stable ID, not by any other output guess.
        let reconnected = topology(
            Some("a2"),
            Some("a1"),
            vec![
                output("a1", &["work", "read"], "work", true, true),
                output("a2", &["work", "read"], "read", true, true),
            ],
        );
        let delta = runtime.apply_topology(reconnected, 3);
        assert!(delta
            .created
            .iter()
            .any(|instance| instance.output_id == "a1"
                && instance.object_id.as_str() == "window.fixed"));
        let rebuilt = runtime
            .instance("a1", "window.desktop")
            .expect("same stable ID rebuilt on a1");
        assert_eq!(rebuilt.object_id, desktop);
        assert!(rebuilt.present && rebuilt.authorized);
        assert_eq!(rebuilt.generation, 3);
        assert!(rebuilt.open_popups.is_empty());
        assert!(rebuilt.focus.is_none());
        assert!(runtime.accepts_hit("a1", &desktop));
        // The reconnected fresh instance never migrates the other output's
        // menu or focus onto a1.
        assert!(rebuilt.open_popups.is_empty());
        assert_ne!(rebuilt.focus, other_focus);
        let kept = runtime.instance("a2", "window.desktop").unwrap();
        assert_eq!(kept.open_popups, other_popup);
        assert_eq!(kept.focus, other_focus);
        assert_eq!(
            kept.generation, 1,
            "a still-connected output keeps its instance generation when another output reconnects"
        );
        assert_eq!(runtime.generation(), 3);

        // Revoking an output through authorization has the same effect.
        let unauthorized = topology(
            Some("a2"),
            Some("a1"),
            vec![
                output("a1", &["work", "read"], "work", true, false),
                output("a2", &["work", "read"], "read", true, true),
            ],
        );
        runtime.apply_topology(unauthorized, 4);
        assert!(runtime.instance("a1", "window.desktop").is_none());
        assert!(runtime.instance("a2", "window.desktop").is_some());
    }

    #[test]
    fn follow_current_and_primary_never_guess_missing_targets() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        let no_current = topology(
            None,
            None,
            vec![output("a1", &["work", "read"], "work", true, true)],
        );
        runtime.apply_topology(no_current, 1);
        assert!(runtime.instance("a1", "window.follow").is_none());
        assert!(runtime.instance("a1", "window.primary").is_none());
        // all still places independent instances.
        assert!(runtime.instance("a1", "window.desktop").is_some());

        runtime.apply_topology(two_outputs(Some("a2")), 2);
        assert!(runtime.instance("a2", "window.follow").is_some());
        assert!(runtime.instance("a1", "window.follow").is_none());
    }

    #[test]
    fn revoked_output_drops_focus_menus_and_instances() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        runtime.apply_topology(two_outputs(Some("a1")), 1);
        let desktop = ObjectId::new("window.desktop");
        let popup = ObjectId::new("popup.start-menu");
        let focus = ObjectId::new("widget.custom");
        runtime.open_popup("a1", &desktop, &ObjectId::new("popup.kept"));
        runtime.focus("a1", &desktop, &ObjectId::new("widget.kept"));
        runtime.open_popup("a2", &desktop, &popup);
        runtime.focus("a2", &desktop, &focus);
        let live = runtime.instance("a2", "window.desktop").unwrap();
        assert!(live.visible_in("work"));
        assert_eq!(live.open_popups, vec![popup.clone()]);
        assert_eq!(live.focus.as_ref(), Some(&focus));
        let revoked = runtime.revoke_output("a2");
        assert!(!revoked.is_empty());
        assert!(revoked.iter().all(|instance| instance.output_id == "a2"));
        assert!(revoked.iter().all(|instance| {
            !instance.present
                && !instance.authorized
                && instance.open_popups.is_empty()
                && instance.focus.is_none()
                && !instance.visible_in("work")
        }));
        assert!(runtime.instance("a2", "window.desktop").is_none());
        assert!(!runtime.accepts_hit("a2", &desktop));
        assert!(!runtime.open_popup("a2", &desktop, &popup));
        assert!(!runtime.focus("a2", &desktop, &focus));
        let kept = runtime
            .instance("a1", "window.desktop")
            .expect("other output remains");
        assert_eq!(kept.open_popups, vec![ObjectId::new("popup.kept")]);
        assert_eq!(kept.focus, Some(ObjectId::new("widget.kept")));
    }

    #[test]
    fn foreign_seat_and_stale_topologies_are_ignored_without_migrating_surfaces() {
        let mut runtime = MultiOutputRuntime::new("seat-1", runtime_document());
        runtime.apply_topology(two_outputs(Some("a1")), 4);
        let before: Vec<(String, String)> = runtime
            .instances()
            .into_iter()
            .map(|instance| {
                (
                    instance.output_id.clone(),
                    instance.object_id.as_str().to_string(),
                )
            })
            .collect();

        let mut foreign = topology(
            Some("a2"),
            Some("a2"),
            vec![output("a2", &["work"], "work", true, true)],
        );
        foreign.seat_id = "seat-2".into();
        let delta = runtime.apply_topology(foreign, 5);
        assert!(delta.created.is_empty());
        assert!(delta.revoked.is_empty());
        assert_eq!(runtime.seat_id(), "seat-1");
        assert_eq!(runtime.generation(), 4);
        assert!(runtime.instance("a2", "window.desktop").is_some());

        let stale = topology(
            Some("a1"),
            Some("a1"),
            vec![output("a1", &["work"], "work", true, true)],
        );
        let delta = runtime.apply_topology(stale, 3);
        assert!(delta.created.is_empty());
        assert!(delta.revoked.is_empty());
        assert_eq!(runtime.generation(), 4);
        let after: Vec<(String, String)> = runtime
            .instances()
            .into_iter()
            .map(|instance| {
                (
                    instance.output_id.clone(),
                    instance.object_id.as_str().to_string(),
                )
            })
            .collect();
        assert_eq!(before, after);
    }
}
