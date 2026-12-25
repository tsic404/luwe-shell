//! Versioned layout configuration, bundled presets and user-difference merging
//! (M-201, C-204).

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

pub const LAYOUT_SCHEMA: &str = "org.luwe.shell.layout";
pub const LAYOUT_VERSION: u32 = 2;
pub const WINDOWS_DEFAULT_LAYOUT_ID: &str = "layout.windows-default";
pub const WINDOWS_COMPAT_LAYOUT_ID: &str = "layout.windows-compat";
pub const WINDOWS_DEFAULT_STYLE_ID: &str = "style.windows-default";

const WINDOWS_DEFAULT_TOML: &str = include_str!("default_layout.toml");
const WINDOWS_COMPAT_TOML: &str = include_str!("compat_layout.toml");

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(String);

impl ObjectId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&str> for ObjectId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for ObjectId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ObjectKind {
    Window,
    Widget,
    Container,
    Behavior,
    Layout,
    WindowGroup,
    Popup,
    Menu,
    Tooltip,
}

impl ObjectKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ObjectKind::Window => "window",
            ObjectKind::Widget => "widget",
            ObjectKind::Container => "container",
            ObjectKind::Behavior => "behavior",
            ObjectKind::Layout => "layout",
            ObjectKind::WindowGroup => "window-group",
            ObjectKind::Popup => "popup",
            ObjectKind::Menu => "menu",
            ObjectKind::Tooltip => "tooltip",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "window" => Some(ObjectKind::Window),
            "widget" => Some(ObjectKind::Widget),
            "container" => Some(ObjectKind::Container),
            "behavior" => Some(ObjectKind::Behavior),
            "layout" => Some(ObjectKind::Layout),
            "window-group" => Some(ObjectKind::WindowGroup),
            "popup" => Some(ObjectKind::Popup),
            "menu" => Some(ObjectKind::Menu),
            "tooltip" => Some(ObjectKind::Tooltip),
            _ => None,
        }
    }

    pub fn is_extension_class(self) -> bool {
        matches!(
            self,
            ObjectKind::Window
                | ObjectKind::Widget
                | ObjectKind::Container
                | ObjectKind::Behavior
                | ObjectKind::Layout
                | ObjectKind::WindowGroup
        )
    }

    pub fn is_host_attached(self) -> bool {
        matches!(
            self,
            ObjectKind::Popup | ObjectKind::Menu | ObjectKind::Tooltip
        )
    }
}

impl fmt::Display for ObjectKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutObject {
    pub id: ObjectId,
    pub kind: ObjectKind,
    pub parent: Option<ObjectId>,
    pub config: toml::Table,
}

impl LayoutObject {
    pub fn config_str(&self, key: &str) -> Option<&str> {
        self.config.get(key).and_then(toml::Value::as_str)
    }

    pub fn config_str_list(&self, key: &str) -> Vec<&str> {
        self.config
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|items| items.iter().filter_map(toml::Value::as_str).collect())
            .unwrap_or_default()
    }

    pub fn config_table(&self, key: &str) -> Option<&toml::Table> {
        self.config.get(key).and_then(toml::Value::as_table)
    }

    pub fn config_bool(&self, key: &str) -> Option<bool> {
        self.config.get(key).and_then(toml::Value::as_bool)
    }

    pub fn config_f64(&self, key: &str) -> Option<f64> {
        self.config.get(key).and_then(|value| match value {
            toml::Value::Float(number) => Some(*number),
            toml::Value::Integer(number) => Some(*number as f64),
            _ => None,
        })
    }

    pub fn config_u32(&self, key: &str) -> Option<u32> {
        self.config
            .get(key)
            .and_then(toml::Value::as_integer)
            .and_then(|value| u32::try_from(value).ok())
    }

    /// Writes a value at a dotted config path, creating intermediate tables.
    pub fn set_config_path(&mut self, path: &[String], value: toml::Value) -> Result<(), String> {
        let Some((first, rest)) = path.split_first() else {
            return Err("配置路径不能为空".into());
        };
        if first == "parent" {
            if !rest.is_empty() {
                return Err("parent 是标量字段".into());
            }
            let parent = value
                .as_str()
                .ok_or_else(|| "parent 必须是对象 ID 字符串".to_string())?;
            self.parent = if parent.is_empty() {
                None
            } else {
                Some(ObjectId::new(parent))
            };
            return Ok(());
        }
        if first == "kind" {
            return Err("对象类型不能在覆盖中改写".into());
        }
        if first != "config" {
            return Err(format!("不支持的覆盖字段 {first}"));
        }
        if rest.is_empty() {
            let table = value
                .as_table()
                .ok_or_else(|| "config 必须是表".to_string())?
                .clone();
            self.config = table;
            return Ok(());
        }
        let mut table = std::mem::take(&mut self.config);
        set_table_path(&mut table, rest, value)?;
        self.config = table;
        Ok(())
    }
}

fn set_table_path(
    table: &mut toml::Table,
    path: &[String],
    value: toml::Value,
) -> Result<(), String> {
    let Some((key, rest)) = path.split_first() else {
        return Err("配置路径不能为空".into());
    };
    if rest.is_empty() {
        table.insert(key.clone(), value);
        return Ok(());
    }
    let mut child = table
        .remove(key)
        .and_then(|existing| existing.as_table().cloned())
        .unwrap_or_default();
    set_table_path(&mut child, rest, value)?;
    table.insert(key.clone(), toml::Value::Table(child));
    Ok(())
}

fn lookup_table_path<'a>(table: &'a toml::Table, path: &[String]) -> Option<&'a toml::Value> {
    let (first, rest) = path.split_first()?;
    let value = table.get(first)?;
    if rest.is_empty() {
        return Some(value);
    }
    lookup_table_path(value.as_table()?, rest)
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutDocument {
    pub schema: String,
    pub version: u32,
    pub layout_id: String,
    pub style_id: String,
    pub overrides: Vec<String>,
    pub objects: Vec<LayoutObject>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayoutObject {
    id: String,
    kind: String,
    #[serde(default)]
    parent: String,
    #[serde(default)]
    config: toml::Table,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayoutDocument {
    schema: String,
    version: u32,
    layout_id: String,
    style_id: String,
    #[serde(default)]
    overrides: Vec<String>,
    #[serde(default)]
    objects: Vec<RawLayoutObject>,
}

#[derive(Serialize)]
struct OwnedLayoutObject {
    id: String,
    kind: &'static str,
    parent: String,
    config: toml::Table,
}

#[derive(Serialize)]
struct OwnedLayoutDocument {
    schema: String,
    version: u32,
    layout_id: String,
    style_id: String,
    overrides: Vec<String>,
    objects: Vec<OwnedLayoutObject>,
}

impl LayoutDocument {
    pub fn from_toml_str(source: &str) -> Result<Self, String> {
        let raw: RawLayoutDocument =
            toml::from_str(source).map_err(|error| format!("布局配置解析失败：{error}"))?;
        if raw.schema != LAYOUT_SCHEMA {
            return Err(format!("不支持的布局 schema：{}", raw.schema));
        }
        if raw.version != LAYOUT_VERSION {
            return Err(format!("不支持的布局版本：{}", raw.version));
        }
        if raw.layout_id.trim().is_empty() {
            return Err("layout_id 不能为空".into());
        }
        if raw.style_id.trim().is_empty() {
            return Err("style_id 不能为空".into());
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut objects = Vec::with_capacity(raw.objects.len());
        for raw_object in raw.objects {
            if raw_object.id.trim().is_empty() {
                return Err("对象 id 不能为空".into());
            }
            if !seen.insert(raw_object.id.clone()) {
                return Err(format!("重复的对象 ID：{}", raw_object.id));
            }
            let kind = ObjectKind::parse(&raw_object.kind)
                .ok_or_else(|| format!("未知对象类型：{}", raw_object.kind))?;
            objects.push(LayoutObject {
                id: ObjectId::new(raw_object.id),
                kind,
                parent: if raw_object.parent.is_empty() {
                    None
                } else {
                    Some(ObjectId::new(raw_object.parent))
                },
                config: raw_object.config,
            });
        }
        Ok(Self {
            schema: raw.schema,
            version: raw.version,
            layout_id: raw.layout_id,
            style_id: raw.style_id,
            overrides: raw.overrides,
            objects,
        })
    }

    pub fn to_toml_string(&self) -> Result<String, String> {
        let raw = OwnedLayoutDocument {
            schema: self.schema.clone(),
            version: self.version,
            layout_id: self.layout_id.clone(),
            style_id: self.style_id.clone(),
            overrides: self.overrides.clone(),
            objects: self
                .objects
                .iter()
                .map(|object| OwnedLayoutObject {
                    id: object.id.as_str().to_string(),
                    kind: object.kind.as_str(),
                    parent: object
                        .parent
                        .as_ref()
                        .map(|id| id.as_str().to_string())
                        .unwrap_or_default(),
                    config: object.config.clone(),
                })
                .collect(),
        };
        toml::to_string(&raw).map_err(|error| format!("布局序列化失败：{error}"))
    }

    pub fn object(&self, id: &str) -> Option<&LayoutObject> {
        self.objects.iter().find(|object| object.id.as_str() == id)
    }

    pub fn object_mut(&mut self, id: &str) -> Option<&mut LayoutObject> {
        self.objects
            .iter_mut()
            .find(|object| object.id.as_str() == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.object(id).is_some()
    }
}

/// A replacement or edit patch applied as one transaction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutPatch {
    pub entries: Vec<PatchEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PatchEntry {
    pub object: LayoutObject,
    pub parent_specified: bool,
}

impl LayoutPatch {
    pub fn from_toml_str(source: &str) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawPatchObject {
            id: String,
            kind: String,
            #[serde(default)]
            parent: Option<String>,
            #[serde(default)]
            config: toml::Table,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct RawPatch {
            #[serde(default)]
            objects: Vec<RawPatchObject>,
        }
        let raw: RawPatch =
            toml::from_str(source).map_err(|error| format!("布局补丁解析失败：{error}"))?;
        let mut entries = Vec::with_capacity(raw.objects.len());
        for raw_object in raw.objects {
            if raw_object.id.trim().is_empty() {
                return Err("补丁对象 id 不能为空".into());
            }
            let kind = ObjectKind::parse(&raw_object.kind)
                .ok_or_else(|| format!("未知对象类型：{}", raw_object.kind))?;
            let parent_specified = raw_object.parent.is_some();
            let parent = raw_object
                .parent
                .filter(|value| !value.is_empty())
                .map(ObjectId::new);
            entries.push(PatchEntry {
                object: LayoutObject {
                    id: ObjectId::new(raw_object.id),
                    kind,
                    parent,
                    config: raw_object.config,
                },
                parent_specified,
            });
        }
        Ok(Self { entries })
    }

    pub fn from_objects(objects: Vec<LayoutObject>) -> Self {
        let entries = objects
            .into_iter()
            .map(|object| PatchEntry {
                parent_specified: object.parent.is_some(),
                object,
            })
            .collect();
        Self { entries }
    }

    pub fn push(&mut self, object: LayoutObject) {
        let parent_specified = object.parent.is_some();
        self.entries.push(PatchEntry {
            object,
            parent_specified,
        });
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FieldOverride {
    pub layout_id: String,
    pub object_id: ObjectId,
    pub path: Vec<String>,
    pub value: toml::Value,
}

/// An object added or structurally changed by the user for one layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UserObject {
    pub layout_id: String,
    pub id: ObjectId,
    pub kind: ObjectKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ObjectId>,
    #[serde(default)]
    pub config: toml::Table,
}

/// A system-default object the user removed from one layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RemovedObject {
    pub layout_id: String,
    pub object_id: ObjectId,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UserProfile {
    pub selected_layout: Option<String>,
    pub overrides: Vec<FieldOverride>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub style_overrides: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<UserObject>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub removed_objects: Vec<RemovedObject>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub migrations: BTreeMap<String, String>,
}

impl UserProfile {
    pub fn from_toml_str(source: &str) -> Result<Self, String> {
        toml::from_str(source).map_err(|error| format!("用户配置解析失败：{error}"))
    }

    pub fn to_toml_string(&self) -> Result<String, String> {
        toml::to_string(self).map_err(|error| format!("用户配置序列化失败：{error}"))
    }

    pub fn set_override(
        &mut self,
        layout_id: &str,
        object_id: &str,
        path: &[&str],
        value: toml::Value,
    ) {
        let path: Vec<String> = path.iter().map(|part| (*part).to_string()).collect();
        if let Some(existing) = self.overrides.iter_mut().find(|entry| {
            entry.layout_id == layout_id
                && entry.object_id.as_str() == object_id
                && entry.path == path
        }) {
            existing.value = value;
            return;
        }
        self.overrides.push(FieldOverride {
            layout_id: layout_id.to_string(),
            object_id: ObjectId::new(object_id),
            path,
            value,
        });
    }

    pub fn set_style_override(&mut self, layout_id: &str, style_id: &str) {
        self.style_overrides
            .insert(layout_id.to_string(), style_id.to_string());
    }

    /// Removes only the selected layout's user differences. Other presets and
    /// the selected preset identity stay untouched (AC-209).
    pub fn restore_layout_defaults(&mut self, layout_id: &str) -> usize {
        let before = self.overrides.len()
            + self.objects.len()
            + self.removed_objects.len()
            + usize::from(self.style_overrides.contains_key(layout_id));
        self.overrides.retain(|entry| entry.layout_id != layout_id);
        self.objects.retain(|entry| entry.layout_id != layout_id);
        self.removed_objects
            .retain(|entry| entry.layout_id != layout_id);
        self.style_overrides.remove(layout_id);
        before
            - (self.overrides.len()
                + self.objects.len()
                + self.removed_objects.len()
                + usize::from(self.style_overrides.contains_key(layout_id)))
    }

    fn migrated_object_id(&self, id: &str) -> String {
        let mut current = id.to_string();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(next) = self.migrations.get(&current) {
            if !seen.insert(current.clone()) {
                break;
            }
            current = next.clone();
        }
        current
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MergedLayout {
    pub layout: LayoutDocument,
    pub preserved_overrides: Vec<FieldOverride>,
    pub diagnostics: Vec<String>,
}

/// Merges a new system default with the user's saved differences. Overridden
/// fields keep their values, uncovered fields inherit the new default, and
/// overrides for objects that no longer exist are retained for a later
/// reinstall instead of being dropped.
pub fn merge_layout(system_default: &LayoutDocument, profile: &UserProfile) -> MergedLayout {
    let mut layout = system_default.clone();
    let mut preserved_overrides = Vec::new();
    let mut diagnostics = Vec::new();

    if let Some(style) = profile.style_overrides.get(&system_default.layout_id) {
        if style.trim().is_empty() {
            diagnostics.push("样式覆盖不能为空，保留系统默认样式".into());
        } else {
            layout.style_id = style.clone();
        }
    }

    let before_objects = layout.clone();
    for removed in &profile.removed_objects {
        if removed.layout_id != system_default.layout_id {
            continue;
        }
        let migrated = profile.migrated_object_id(removed.object_id.as_str());
        layout
            .objects
            .retain(|object| object.id.as_str() != migrated);
    }
    for user_object in &profile.objects {
        if user_object.layout_id != system_default.layout_id {
            continue;
        }
        let migrated = profile.migrated_object_id(user_object.id.as_str());
        if let Some(existing) = layout.object_mut(&migrated) {
            for (key, value) in &user_object.config {
                existing.config.insert(key.clone(), value.clone());
            }
            if user_object.parent.is_some() {
                existing.parent = user_object.parent.clone();
            }
            if existing.kind != user_object.kind {
                diagnostics.push(format!(
                    "用户对象 {migrated} 的类型 {} 与系统默认 {} 冲突，保留系统默认结构",
                    user_object.kind, existing.kind
                ));
            }
        } else {
            layout.objects.push(LayoutObject {
                id: ObjectId::new(migrated),
                kind: user_object.kind,
                parent: user_object.parent.clone(),
                config: user_object.config.clone(),
            });
        }
    }
    let structural_errors = super::objects::validate_layout(&layout);
    if !structural_errors.is_empty() {
        diagnostics.push(format!(
            "用户增删对象后布局无效，保留原系统结构：{}",
            structural_errors.join("；")
        ));
        layout = before_objects;
    }

    for entry in &profile.overrides {
        if entry.layout_id != system_default.layout_id {
            continue;
        }
        let migrated = profile.migrated_object_id(entry.object_id.as_str());
        let Some(index) = layout
            .objects
            .iter()
            .position(|object| object.id.as_str() == migrated)
        else {
            diagnostics.push(format!(
                "覆盖引用的对象 {} 不存在，已保留等待恢复",
                entry.object_id
            ));
            preserved_overrides.push(entry.clone());
            continue;
        };
        let snapshot = layout.objects[index].clone();
        if let Err(error) = layout.objects[index].set_config_path(&entry.path, entry.value.clone())
        {
            diagnostics.push(format!("覆盖 {} 无效：{error}", entry.object_id));
            preserved_overrides.push(entry.clone());
            layout.objects[index] = snapshot;
            continue;
        }
        let validation = super::objects::validate_layout(&layout);
        if !validation.is_empty() {
            diagnostics.push(format!(
                "覆盖 {} 会破坏布局约束，已拒绝：{}",
                entry.object_id,
                validation.join("；")
            ));
            preserved_overrides.push(entry.clone());
            layout.objects[index] = snapshot;
        }
    }
    let final_errors = super::objects::validate_layout(&layout);
    if !final_errors.is_empty() {
        diagnostics.push(format!(
            "合并后的布局无效，已回退到系统默认：{}",
            final_errors.join("；")
        ));
        layout = system_default.clone();
    }
    MergedLayout {
        layout,
        preserved_overrides,
        diagnostics,
    }
}

pub fn windows_default_layout() -> LayoutDocument {
    LayoutDocument::from_toml_str(WINDOWS_DEFAULT_TOML)
        .expect("bundled windows-default layout must parse")
}

pub fn windows_compat_layout() -> LayoutDocument {
    LayoutDocument::from_toml_str(WINDOWS_COMPAT_TOML)
        .expect("bundled windows-compat layout must parse")
}

pub fn bundled_presets() -> [LayoutDocument; 2] {
    [windows_default_layout(), windows_compat_layout()]
}

pub fn selected_preset(profile: &UserProfile) -> Result<LayoutDocument, String> {
    let selected = profile
        .selected_layout
        .as_deref()
        .unwrap_or(WINDOWS_DEFAULT_LAYOUT_ID);
    match selected {
        WINDOWS_DEFAULT_LAYOUT_ID => Ok(windows_default_layout()),
        WINDOWS_COMPAT_LAYOUT_ID => Ok(windows_compat_layout()),
        other => Err(format!("未知布局预设：{other}")),
    }
}

pub fn resolve_selected_layout(profile: &UserProfile) -> Result<MergedLayout, String> {
    let preset = selected_preset(profile)?;
    Ok(merge_layout(&preset, profile))
}

/// Stable object references used by the eleven Shell 2.0 scenarios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScenarioReference {
    pub scenario: &'static str,
    pub object_ids: &'static [&'static str],
}

pub const SCENARIO_REFERENCES: [ScenarioReference; 11] = [
    ScenarioReference {
        scenario: "SCN-200",
        object_ids: &[
            "window.desktop",
            "group.bottom-taskbar",
            "window.notification-center",
        ],
    },
    ScenarioReference {
        scenario: "SCN-201",
        object_ids: &[
            "window.desktop",
            "container.desktop-root",
            "widget.desktop-apps",
            "widget.desktop-files",
        ],
    },
    ScenarioReference {
        scenario: "SCN-202",
        object_ids: &[
            "group.bottom-taskbar",
            "window.tasks",
            "window.tray",
            "container.tasks-root",
            "container.tray-root",
            "behavior.auto-dock",
            "behavior.auto-hide",
            "behavior.edge-activation",
        ],
    },
    ScenarioReference {
        scenario: "SCN-203",
        object_ids: &[
            "widget.launcher-trigger",
            "popup.start-menu",
            "container.start-menu-content",
            "widget.start-search",
            "widget.pinned-apps",
            "widget.recent-items",
            "widget.app-list",
            "widget.user-menu",
            "widget.power-menu",
        ],
    },
    ScenarioReference {
        scenario: "SCN-204",
        object_ids: &[
            "widget.quick-settings-trigger",
            "popup.quick-settings",
            "container.quick-settings-content",
            "widget.network",
            "widget.audio",
            "widget.bluetooth",
            "widget.brightness",
            "widget.do-not-disturb",
            "widget.capture",
            "popup.network-details",
            "widget.network-list",
            "widget.battery",
        ],
    },
    ScenarioReference {
        scenario: "SCN-205",
        object_ids: &[
            "widget.notification-trigger",
            "popup.notification-center",
            "container.notification-center-root",
            "widget.notification-list",
            "popup.toast-host",
        ],
    },
    ScenarioReference {
        scenario: "SCN-206",
        object_ids: &["widget.workspace-switcher", "widget.task-manager"],
    },
    ScenarioReference {
        scenario: "SCN-207",
        object_ids: &[
            "window.settings-editor",
            "container.settings-editor-root",
            "window.playground",
            "container.playground-root",
        ],
    },
    ScenarioReference {
        scenario: "SCN-208",
        object_ids: &[
            "window.desktop",
            "group.bottom-taskbar",
            "window.tasks",
            "window.tray",
        ],
    },
    ScenarioReference {
        scenario: "SCN-209",
        object_ids: &[
            "window.desktop",
            "group.bottom-taskbar",
            "widget.quick-settings-trigger",
        ],
    },
    ScenarioReference {
        scenario: "SCN-210",
        object_ids: &[
            "window.desktop",
            "group.bottom-taskbar",
            "widget.quick-settings-trigger",
        ],
    },
];

pub fn validate_scenario_references(document: &LayoutDocument) -> Result<(), Vec<String>> {
    let mut missing = Vec::new();
    for reference in &SCENARIO_REFERENCES {
        for id in reference.object_ids {
            if !document.contains(id) {
                missing.push(format!(
                    "{} 引用的稳定对象 {} 不存在",
                    reference.scenario, id
                ));
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

/// Reads a dotted path from an object config, useful to verify merged values.
pub fn read_config_path<'a>(object: &'a LayoutObject, path: &[&str]) -> Option<&'a toml::Value> {
    let path: Vec<String> = path.iter().map(|part| (*part).to_string()).collect();
    let (first, rest) = path.split_first()?;
    if first != "config" {
        return None;
    }
    lookup_table_path(&object.config, rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numeric(value: &toml::Value) -> Option<f64> {
        match value {
            toml::Value::Float(number) => Some(*number),
            toml::Value::Integer(number) => Some(*number as f64),
            _ => None,
        }
    }

    fn reserve_values(document: &LayoutDocument) -> (f64, f64) {
        let group = document
            .object("group.bottom-taskbar")
            .expect("taskbar group");
        let reserve = group.config_table("reserve").expect("group reserve");
        (
            numeric(&reserve["thickness"]).expect("thickness"),
            numeric(&reserve["margin"]).expect("margin"),
        )
    }

    #[test]
    fn bundled_presets_provide_default_and_compat_taskbar_targets() {
        let presets = bundled_presets();
        assert_eq!(presets.len(), 2);
        let default = windows_default_layout();
        let compat = windows_compat_layout();
        assert_eq!(default.layout_id, WINDOWS_DEFAULT_LAYOUT_ID);
        assert_eq!(compat.layout_id, WINDOWS_COMPAT_LAYOUT_ID);
        assert_eq!(reserve_values(&default), (64.0, 16.0));
        assert_eq!(reserve_values(&compat), (48.0, 0.0));
        assert_eq!(
            format!(
                "{}+{}",
                reserve_values(&default).0,
                reserve_values(&default).1
            ),
            "64+16"
        );
        assert_eq!(
            compat.object("window.tasks").unwrap().config_f64("height"),
            Some(48.0)
        );
        assert_eq!(
            compat.object("window.tray").unwrap().config_f64("height"),
            Some(48.0)
        );
        assert_eq!(default.style_id, WINDOWS_DEFAULT_STYLE_ID);
        for preset in presets {
            assert_eq!(
                super::super::objects::validate_layout(&preset),
                Vec::<String>::new()
            );
        }
    }

    #[test]
    fn scenario_references_resolve_in_both_bundled_presets() {
        for preset in bundled_presets() {
            validate_scenario_references(&preset)
                .unwrap_or_else(|errors| panic!("{}: {errors:?}", preset.layout_id));
        }
        assert_eq!(SCENARIO_REFERENCES.len(), 11);
        let scenarios: Vec<&str> = SCENARIO_REFERENCES
            .iter()
            .map(|reference| reference.scenario)
            .collect();
        assert_eq!(
            scenarios,
            vec![
                "SCN-200", "SCN-201", "SCN-202", "SCN-203", "SCN-204", "SCN-205", "SCN-206",
                "SCN-207", "SCN-208", "SCN-209", "SCN-210",
            ]
        );
    }

    #[test]
    fn layout_round_trips_through_toml() {
        let default = windows_default_layout();
        let text = default.to_toml_string().expect("serialize");
        let parsed = LayoutDocument::from_toml_str(&text).expect("parse");
        assert_eq!(parsed, default);
    }

    #[test]
    fn new_account_uses_default_and_compat_preference_stays_compat() {
        let fresh = UserProfile::default();
        let resolved = resolve_selected_layout(&fresh).expect("selected preset");
        assert_eq!(resolved.layout.layout_id, WINDOWS_DEFAULT_LAYOUT_ID);
        assert_eq!(reserve_values(&resolved.layout), (64.0, 16.0));

        let compat_profile = UserProfile {
            selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
            ..UserProfile::default()
        };
        let resolved = resolve_selected_layout(&compat_profile).expect("selected preset");
        assert_eq!(resolved.layout.layout_id, WINDOWS_COMPAT_LAYOUT_ID);
        assert_eq!(reserve_values(&resolved.layout), (48.0, 0.0));
    }

    #[test]
    fn upgrade_keeps_overridden_fields_and_inherits_new_default_fields() {
        let mut new_default = windows_default_layout();
        new_default
            .object_mut("window.tasks")
            .unwrap()
            .set_config_path(
                &["config".into(), "style".into()],
                toml::Value::String("style.taskbar-floating".into()),
            )
            .unwrap();
        new_default
            .object_mut("window.tray")
            .unwrap()
            .set_config_path(
                &["config".into(), "height".into()],
                toml::Value::Integer(64),
            )
            .unwrap();
        new_default
            .object_mut("window.tray")
            .unwrap()
            .set_config_path(
                &["config".into(), "new_default_field".into()],
                toml::Value::String("inherited".into()),
            )
            .unwrap();

        let mut profile = UserProfile::default();
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "window.tasks",
            &["config", "style"],
            toml::Value::String("style.user".into()),
        );
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "window.tray",
            &["config", "height"],
            toml::Value::Integer(52),
        );

        let merged = merge_layout(&new_default, &profile);
        assert!(merged.diagnostics.is_empty(), "{:?}", merged.diagnostics);
        let tasks = merged.layout.object("window.tasks").unwrap();
        let tray = merged.layout.object("window.tray").unwrap();
        assert_eq!(tasks.config_str("style"), Some("style.user"));
        assert_eq!(tray.config_f64("height"), Some(52.0));
        assert_eq!(tray.config_str("new_default_field"), Some("inherited"));
        assert_eq!(reserve_values(&merged.layout), (64.0, 16.0));
    }

    #[test]
    fn missing_object_override_is_preserved_until_the_provider_returns() {
        let mut without_battery = windows_default_layout();
        without_battery
            .objects
            .retain(|object| object.id.as_str() != "widget.battery");
        let mut profile = UserProfile::default();
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "widget.battery",
            &["config", "detail"],
            toml::Value::String("percent".into()),
        );

        let missing = merge_layout(&without_battery, &profile);
        assert!(!missing.layout.contains("widget.battery"));
        assert_eq!(missing.preserved_overrides.len(), 1);
        assert!(missing
            .diagnostics
            .iter()
            .any(|line| line.contains("widget.battery")));

        // The reference and its override are retained, so reinstalling the
        // original stable ID restores the user value.
        let reinstalled = merge_layout(&windows_default_layout(), &profile);
        assert!(reinstalled.preserved_overrides.is_empty());
        let battery = reinstalled.layout.object("widget.battery").unwrap();
        assert_eq!(battery.config_str("detail"), Some("percent"));
    }

    #[test]
    fn restore_layout_defaults_only_clears_the_selected_layout() {
        let mut profile = UserProfile {
            selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
            ..UserProfile::default()
        };
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "window.tasks",
            &["config", "role"],
            toml::Value::String("kept-default".into()),
        );
        profile.set_override(
            WINDOWS_COMPAT_LAYOUT_ID,
            "window.tasks",
            &["config", "height"],
            toml::Value::Integer(56),
        );
        profile.set_style_override(WINDOWS_COMPAT_LAYOUT_ID, "style.compat-custom");
        profile.objects.push(UserObject {
            layout_id: WINDOWS_COMPAT_LAYOUT_ID.to_string(),
            id: ObjectId::new("widget.custom"),
            kind: ObjectKind::Widget,
            parent: Some(ObjectId::new("container.tray-root")),
            config: toml::Table::new(),
        });
        profile.removed_objects.push(RemovedObject {
            layout_id: WINDOWS_DEFAULT_LAYOUT_ID.to_string(),
            object_id: ObjectId::new("widget.user-menu"),
        });

        let cleared = profile.restore_layout_defaults(WINDOWS_COMPAT_LAYOUT_ID);
        assert_eq!(cleared, 3);
        assert_eq!(
            profile.selected_layout.as_deref(),
            Some(WINDOWS_COMPAT_LAYOUT_ID)
        );
        assert!(profile
            .overrides
            .iter()
            .all(|entry| entry.layout_id != WINDOWS_COMPAT_LAYOUT_ID));
        assert!(profile
            .objects
            .iter()
            .all(|entry| entry.layout_id != WINDOWS_COMPAT_LAYOUT_ID));
        // The other layout is untouched, and restoring compat never turns it
        // into the 64/80 2.0 target preset.
        assert_eq!(
            profile
                .overrides
                .iter()
                .filter(|entry| entry.layout_id == WINDOWS_DEFAULT_LAYOUT_ID)
                .count(),
            1
        );
        assert_eq!(profile.removed_objects.len(), 1);
        let resolved = resolve_selected_layout(&profile).expect("compat layout");
        assert_eq!(resolved.layout.layout_id, WINDOWS_COMPAT_LAYOUT_ID);
        assert_eq!(reserve_values(&resolved.layout), (48.0, 0.0));
    }

    #[test]
    fn compat_profile_keeps_overrides_without_turning_into_default_reserve() {
        let mut profile = UserProfile {
            selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
            ..UserProfile::default()
        };
        profile.set_override(
            WINDOWS_COMPAT_LAYOUT_ID,
            "window.tasks",
            &["config", "height"],
            toml::Value::Integer(44),
        );
        let resolved = resolve_selected_layout(&profile).expect("compat layout");
        assert_eq!(
            resolved
                .layout
                .object("window.tasks")
                .unwrap()
                .config_f64("height"),
            Some(44.0)
        );
        assert_eq!(reserve_values(&resolved.layout), (48.0, 0.0));
    }

    #[test]
    fn invalid_override_keeps_the_original_value_and_reports_a_diagnostic() {
        let default = windows_default_layout();
        let mut profile = UserProfile::default();
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "window.tasks",
            &["kind"],
            toml::Value::String("window".into()),
        );
        let merged = merge_layout(&default, &profile);
        assert_eq!(merged.layout, default);
        assert_eq!(merged.preserved_overrides.len(), 1);
        assert_eq!(merged.diagnostics.len(), 1);
    }

    #[test]
    fn structurally_invalid_user_changes_fall_back_to_system_default() {
        let default = windows_default_layout();
        let mut profile = UserProfile::default();
        profile.removed_objects.push(RemovedObject {
            layout_id: WINDOWS_DEFAULT_LAYOUT_ID.to_string(),
            object_id: ObjectId::new("window.tasks"),
        });
        let merged = merge_layout(&default, &profile);
        assert_eq!(merged.layout, default);
        assert!(merged
            .diagnostics
            .iter()
            .any(|line| line.contains("保留原系统结构") || line.contains("回退")));
    }

    #[test]
    fn user_added_and_removed_objects_merge_and_restore() {
        let default = windows_default_layout();
        let mut profile = UserProfile::default();
        profile.objects.push(UserObject {
            layout_id: WINDOWS_DEFAULT_LAYOUT_ID.to_string(),
            id: ObjectId::new("widget.custom"),
            kind: ObjectKind::Widget,
            parent: Some(ObjectId::new("container.tray-root")),
            config: toml::Table::new(),
        });
        profile.removed_objects.push(RemovedObject {
            layout_id: WINDOWS_DEFAULT_LAYOUT_ID.to_string(),
            object_id: ObjectId::new("widget.user-menu"),
        });
        let merged = merge_layout(&default, &profile);
        assert_eq!(
            super::super::objects::validate_layout(&merged.layout),
            Vec::<String>::new()
        );
        assert!(merged.layout.contains("widget.custom"));
        assert!(!merged.layout.contains("widget.user-menu"));

        profile.restore_layout_defaults(WINDOWS_DEFAULT_LAYOUT_ID);
        let restored = merge_layout(&default, &profile);
        assert_eq!(restored.layout, default);
    }

    #[test]
    fn migration_mapping_redirects_overrides_to_the_stable_id() {
        let default = windows_default_layout();
        let mut profile = UserProfile::default();
        profile
            .migrations
            .insert("widget.old-battery".into(), "widget.battery".into());
        profile.set_override(
            WINDOWS_DEFAULT_LAYOUT_ID,
            "widget.old-battery",
            &["config", "detail"],
            toml::Value::String("icon".into()),
        );
        let merged = merge_layout(&default, &profile);
        assert!(merged.diagnostics.is_empty(), "{:?}", merged.diagnostics);
        assert_eq!(
            merged
                .layout
                .object("widget.battery")
                .unwrap()
                .config_str("detail"),
            Some("icon")
        );
    }

    #[test]
    fn profile_round_trips_through_toml() {
        let mut profile = UserProfile {
            selected_layout: Some(WINDOWS_COMPAT_LAYOUT_ID.to_string()),
            ..UserProfile::default()
        };
        profile.set_override(
            WINDOWS_COMPAT_LAYOUT_ID,
            "window.tasks",
            &["config", "height"],
            toml::Value::Integer(50),
        );
        profile.set_style_override(WINDOWS_COMPAT_LAYOUT_ID, "style.custom");
        profile.objects.push(UserObject {
            layout_id: WINDOWS_COMPAT_LAYOUT_ID.to_string(),
            id: ObjectId::new("widget.custom"),
            kind: ObjectKind::Widget,
            parent: Some(ObjectId::new("container.tray-root")),
            config: toml::Table::new(),
        });
        profile.removed_objects.push(RemovedObject {
            layout_id: WINDOWS_COMPAT_LAYOUT_ID.to_string(),
            object_id: ObjectId::new("widget.user-menu"),
        });
        let text = profile.to_toml_string().expect("serialize");
        let parsed = UserProfile::from_toml_str(&text).expect("parse");
        assert_eq!(parsed, profile);
    }
}
