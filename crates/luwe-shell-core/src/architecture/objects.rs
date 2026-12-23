//! Stable-ID object model, composition validation and all-or-nothing
//! replacement transactions (M-202, C-209).

use std::collections::{BTreeMap, BTreeSet};

use super::config::{LayoutDocument, LayoutObject, LayoutPatch, ObjectId, ObjectKind, PatchEntry};
use super::registry::{resolve_object_provider, ExtensionRegistry, HostCatalog, ProviderState};

pub const SPLIT_TASKBAR_REPLACEMENT: &str = r#"
[[objects]]
id = "group.bottom-taskbar"
kind = "window-group"
parent = ""
config = { output = "all", layout = "layout.taskbar-group-split", members = ["window.tasks-left", "window.tray-right"], remove_members = ["window.tasks", "window.tray"], remove_objects = ["window.tasks", "window.tray"], anchor = "bottom-center" }

[[objects]]
id = "window.tasks-left"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tasks-root", anchor = "bottom-start", reserve = "group-managed" }

[[objects]]
id = "window.tray-right"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tray-root", anchor = "bottom-end", reserve = "group-managed" }

[[objects]]
id = "container.tasks-root"
kind = "container"
parent = "window.tasks-left"
config = { mode = "Managed", layout = "layout.tasks-flex" }

[[objects]]
id = "container.tray-root"
kind = "container"
parent = "window.tray-right"
config = { mode = "Managed", layout = "layout.tray-flex" }

[[objects]]
id = "popup.quick-settings"
kind = "popup"
parent = "window.tray-right"
config = { layout = "layout.quick-settings-grid", local_state = "state.quick-settings" }
"#;

pub fn split_taskbar_patch() -> Result<LayoutPatch, String> {
    LayoutPatch::from_toml_str(SPLIT_TASKBAR_REPLACEMENT)
}

pub fn apply_split_taskbar(document: &LayoutDocument) -> Result<LayoutDocument, Vec<String>> {
    let patch = split_taskbar_patch().map_err(|error| vec![error])?;
    let updated = apply_patch(document, &patch)?;
    verify_split_taskbar(&updated)?;
    Ok(updated)
}

/// Checks the split-taskbar invariants stated by AC-202, including the fact
/// that the group owns the only reserve.
pub fn verify_split_taskbar(document: &LayoutDocument) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let Some(group) = document.object("group.bottom-taskbar") else {
        return Err(vec!["缺少 group.bottom-taskbar".into()]);
    };
    let members: Vec<&str> = group.config_str_list("members");
    if members != ["window.tasks-left", "window.tray-right"] {
        errors.push(format!(
            "group.bottom-taskbar 成员必须仅为 window.tasks-left 与 window.tray-right，实际为 {members:?}"
        ));
    }
    for old in ["window.tasks", "window.tray"] {
        if document.contains(old) {
            errors.push(format!("旧窗口 {old} 仍残留"));
        }
    }
    let Some(popup) = document.object("popup.quick-settings") else {
        errors.push("缺少 popup.quick-settings".into());
        return Err(errors);
    };
    if popup.parent.as_ref().map(ObjectId::as_str) != Some("window.tray-right") {
        errors.push("popup.quick-settings 必须改挂到 window.tray-right".into());
    }
    let group_reserve = group.config_table("reserve");
    let member_reserves: Vec<Option<&str>> = ["window.tasks-left", "window.tray-right"]
        .iter()
        .map(|id| {
            document
                .object(id)
                .and_then(|window| window.config_str("reserve"))
        })
        .collect();
    if group_reserve.is_none() {
        errors.push("group.bottom-taskbar 必须统一预留一次".into());
    }
    if member_reserves
        .iter()
        .any(|reserve| *reserve != Some("group-managed"))
    {
        errors.push("成员窗口必须由 Group 统一预留，不能单独预留".into());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub const QUICK_SETTINGS_WINDOW_REPLACEMENT: &str = r#"
[[objects]]
id = "window.quick-settings"
kind = "window"
parent = ""
config = { output = "all", workspace = "all", anchor = "top-right", role = "quick-settings-window", root = "container.quick-settings-window-root" }

[[objects]]
id = "container.quick-settings-window-root"
kind = "container"
parent = "window.quick-settings"
config = { mode = "Mixed", layout = "layout.quick-settings-grid", editable = true }

[[objects]]
id = "container.quick-settings-window-content"
kind = "container"
parent = "container.quick-settings-window-root"
config = { mode = "Mixed", layout = "layout.quick-settings-grid", editable = true, role = "quick-settings-content" }

[[objects]]
id = "widget.quick-settings-window.network"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.network", service = "service.network" }

[[objects]]
id = "widget.quick-settings-window.audio"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.audio", service = "service.audio" }

[[objects]]
id = "widget.quick-settings-window.bluetooth"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.bluetooth", service = "service.bluetooth" }

[[objects]]
id = "widget.quick-settings-window.brightness"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.brightness", service = "service.display" }

[[objects]]
id = "widget.quick-settings-window.do-not-disturb"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.do-not-disturb", service = "service.notifications" }

[[objects]]
id = "widget.quick-settings-window.capture"
kind = "widget"
parent = "container.quick-settings-window-content"
config = { provider = "org.luwe.capture", service = "service.portal" }
"#;

/// Explicitly hosts quick settings in a new top-level Window with its own root
/// Container and output binding instead of promoting the existing Popup
/// (C-209, AC-204).
pub fn quick_settings_window_patch() -> Result<LayoutPatch, String> {
    LayoutPatch::from_toml_str(QUICK_SETTINGS_WINDOW_REPLACEMENT)
}

pub fn apply_quick_settings_window(
    document: &LayoutDocument,
) -> Result<LayoutDocument, Vec<String>> {
    let patch = quick_settings_window_patch().map_err(|error| vec![error])?;
    let updated = apply_patch(document, &patch)?;
    let Some(window) = updated.object("window.quick-settings") else {
        return Err(vec!["缺少 window.quick-settings".into()]);
    };
    if window.config_str("output").is_none() {
        return Err(vec!["window.quick-settings 缺少输出绑定".into()]);
    }
    let Some(root_id) = window.config_str("root") else {
        return Err(vec!["window.quick-settings 缺少根 Container".into()]);
    };
    if updated
        .object("container.quick-settings-window-content")
        .and_then(|content| content.parent.as_ref())
        .map(ObjectId::as_str)
        != Some(root_id)
    {
        return Err(vec![
            "container.quick-settings-window-content 必须挂到 window.quick-settings 的根 Container"
                .into(),
        ]);
    }
    Ok(updated)
}

// ---------------------------------------------------------------------------
// Structural validation
// ---------------------------------------------------------------------------

fn parent_chain<'a>(
    objects: &'a BTreeMap<&'a str, &'a LayoutObject>,
    start: &'a str,
) -> Result<Vec<&'a str>, String> {
    let mut chain = Vec::new();
    let mut current = start;
    let mut seen = BTreeSet::new();
    while let Some(object) = objects.get(current) {
        if !seen.insert(current) {
            return Err(format!("对象父链存在环：{current}"));
        }
        chain.push(current);
        match object.parent.as_ref() {
            Some(parent) => current = parent.as_str(),
            None => break,
        }
    }
    Ok(chain)
}

fn parent_allowed(kind: ObjectKind, parent_kind: ObjectKind) -> bool {
    match kind {
        ObjectKind::Window => parent_kind == ObjectKind::WindowGroup,
        ObjectKind::WindowGroup => false,
        ObjectKind::Container => matches!(
            parent_kind,
            ObjectKind::Window | ObjectKind::Container | ObjectKind::Popup | ObjectKind::Menu
        ),
        ObjectKind::Widget => matches!(
            parent_kind,
            ObjectKind::Container | ObjectKind::Popup | ObjectKind::Menu
        ),
        ObjectKind::Popup | ObjectKind::Menu | ObjectKind::Tooltip => matches!(
            parent_kind,
            ObjectKind::Window | ObjectKind::Widget | ObjectKind::Container
        ),
        ObjectKind::Behavior => {
            matches!(parent_kind, ObjectKind::WindowGroup | ObjectKind::Window)
        }
        ObjectKind::Layout => false,
    }
}

fn reserve_spec(object: &LayoutObject) -> Result<Option<(f64, f64)>, String> {
    match object.config.get("reserve") {
        None => Ok(None),
        Some(toml::Value::Boolean(false)) => Ok(None),
        Some(toml::Value::Boolean(true)) => {
            Err("reserve 不能为 true，请声明预留表或使用 group-managed".into())
        }
        Some(toml::Value::String(label)) => {
            if label == "group-managed" {
                Ok(None)
            } else {
                Err(format!("未知预留标记 {label}"))
            }
        }
        Some(toml::Value::Table(table)) => {
            let mode = table
                .get("mode")
                .and_then(toml::Value::as_str)
                .ok_or_else(|| "reserve 缺少 mode".to_string())?;
            if mode != "group" && mode != "window" {
                return Err(format!("reserve.mode 无效：{mode}"));
            }
            let thickness = table
                .get("thickness")
                .and_then(|value| match value {
                    toml::Value::Float(number) => Some(*number),
                    toml::Value::Integer(number) => Some(*number as f64),
                    _ => None,
                })
                .ok_or_else(|| "reserve.thickness 必须是数值".to_string())?;
            let margin = table
                .get("margin")
                .and_then(|value| match value {
                    toml::Value::Float(number) => Some(*number),
                    toml::Value::Integer(number) => Some(*number as f64),
                    _ => None,
                })
                .unwrap_or(0.0);
            if thickness <= 0.0 || margin < 0.0 {
                return Err("reserve.thickness 必须为正且 margin 不能为负".to_string());
            }
            if mode == "group" && object.kind != ObjectKind::WindowGroup {
                return Err("reserve.mode = group 只能用于 Window Group".into());
            }
            if mode == "window" && object.kind != ObjectKind::Window {
                return Err("reserve.mode = window 只能用于 Window".into());
            }
            Ok(Some((thickness, margin)))
        }
        Some(_) => Err("reserve 必须是标记或表".into()),
    }
}

/// Validates stable IDs, ownership directions, host-attached objects and
/// composition constraints on a final layout document.
pub fn validate_layout(document: &LayoutDocument) -> Vec<String> {
    let mut errors = Vec::new();
    let mut by_id: BTreeMap<&str, &LayoutObject> = BTreeMap::new();
    for object in &document.objects {
        if by_id.insert(object.id.as_str(), object).is_some() {
            errors.push(format!("重复的对象 ID：{}", object.id));
        }
    }

    let mut groups: Vec<&LayoutObject> = Vec::new();
    for object in &document.objects {
        if let Some(parent) = &object.parent {
            match by_id.get(parent.as_str()) {
                None => errors.push(format!("对象 {} 的 parent {} 不存在", object.id, parent)),
                Some(parent_object) => {
                    if !parent_allowed(object.kind, parent_object.kind) {
                        errors.push(format!(
                            "对象 {}（{}）不能挂在 {}（{}）下",
                            object.id, object.kind, parent_object.id, parent_object.kind
                        ));
                    }
                }
            }
        }
        if parent_chain(&by_id, object.id.as_str()).is_err() {
            errors.push(format!("对象 {} 的父链形成环", object.id));
        }
        if object.config.contains_key("remove_members")
            || object.config.contains_key("remove_objects")
        {
            errors.push(format!(
                "迁移字段 remove_members/remove_objects 不能出现在最终布局的 {}",
                object.id
            ));
        }
        if object.kind != ObjectKind::WindowGroup && object.config.contains_key("members") {
            errors.push(format!("只有 Window Group 可以声明 members：{}", object.id));
        }
        if object.kind == ObjectKind::WindowGroup {
            groups.push(object);
        }
        match reserve_spec(object) {
            Ok(spec) => {
                if let Some((_, _)) = spec {
                    if object.config_str("reserve") == Some("group-managed") {
                        errors.push(format!("{} 的预留声明不明确", object.id));
                    }
                }
            }
            Err(error) => errors.push(format!("{}：{error}", object.id)),
        }
        if object.kind == ObjectKind::Behavior {
            let has_fact_trigger = object
                .config_str("trigger")
                .is_some_and(|trigger| !trigger.is_empty());
            let has_edge_trigger = object
                .config_str("edge")
                .is_some_and(|edge| !edge.is_empty());
            if !has_fact_trigger && !has_edge_trigger {
                errors.push(format!(
                    "Behavior {} 必须声明外部事实 trigger 或边缘触发 edge",
                    object.id
                ));
            }
            if let Some(merge) = object.config_str("merge") {
                if !matches!(
                    merge,
                    "priority" | "exclusive" | "additive" | "multiply" | "custom"
                ) {
                    errors.push(format!("Behavior {} 的合并策略无效：{merge}", object.id));
                }
            }
        }
        if object.kind == ObjectKind::Container {
            if let Some(mode) = object.config_str("mode") {
                if !matches!(mode, "Open" | "Restricted" | "Managed" | "Mixed") {
                    errors.push(format!("Container {} 的管理模式无效：{mode}", object.id));
                }
            }
        }
    }

    validate_groups(document, &by_id, &groups, &mut errors);
    validate_window_roots(document, &by_id, &mut errors);
    validate_popups(document, &by_id, &mut errors);
    validate_triggers(document, &by_id, &mut errors);
    errors
}

fn validate_groups(
    document: &LayoutDocument,
    by_id: &BTreeMap<&str, &LayoutObject>,
    groups: &[&LayoutObject],
    errors: &mut Vec<String>,
) {
    let mut member_owner: BTreeMap<&str, &str> = BTreeMap::new();
    for group in groups {
        let members = group.config_str_list("members");
        if members.is_empty() {
            errors.push(format!("Window Group {} 没有成员", group.id));
        }
        let mut seen = BTreeSet::new();
        for member_id in &members {
            if !seen.insert(*member_id) {
                errors.push(format!(
                    "Window Group {} 重复列出成员 {member_id}",
                    group.id
                ));
                continue;
            }
            let Some(member) = by_id.get(member_id) else {
                errors.push(format!(
                    "Window Group {} 的成员 {member_id} 不存在",
                    group.id
                ));
                continue;
            };
            if member.kind != ObjectKind::Window {
                errors.push(format!(
                    "Window Group {} 的成员 {member_id} 不是 Window",
                    group.id
                ));
                continue;
            }
            if member.parent.as_ref().map(ObjectId::as_str) != Some(group.id.as_str()) {
                errors.push(format!(
                    "Group → 成员一致但 {} 的 parent 不是 {}",
                    member.id, group.id
                ));
            }
            if let Some(previous) = member_owner.insert(member_id, group.id.as_str()) {
                errors.push(format!(
                    "Window {} 同时属于 {previous} 与 {}",
                    member_id, group.id
                ));
            }
        }
        let group_reserves = reserve_spec(group).ok().flatten().is_some();
        for member_id in &members {
            let Some(member) = by_id.get(member_id) else {
                continue;
            };
            let member_reserve = member.config.get("reserve");
            match member_reserve {
                Some(toml::Value::String(label)) if label == "group-managed" => {
                    if !group_reserves {
                        errors.push(format!(
                            "{} 标记 group-managed，但 {} 未统一预留",
                            member.id, group.id
                        ));
                    }
                }
                Some(toml::Value::Table(_)) => {
                    if group_reserves {
                        errors.push(format!(
                            "{} 已统一预留，成员 {} 不能单独申请预留",
                            group.id, member.id
                        ));
                    }
                }
                None => {}
                Some(_) => {}
            }
        }
    }
    for object in &document.objects {
        if object.kind == ObjectKind::Window {
            if let Some(parent) = &object.parent {
                let Some(parent_object) = by_id.get(parent.as_str()) else {
                    continue;
                };
                if parent_object.kind == ObjectKind::WindowGroup {
                    let members = parent_object.config_str_list("members");
                    if !members.contains(&object.id.as_str()) {
                        errors.push(format!(
                            "{} 的 parent 为 {}，但该 Group 的 members 未包含它",
                            object.id, parent_object.id
                        ));
                    }
                }
            }
        }
    }
}

fn validate_window_roots(
    document: &LayoutDocument,
    by_id: &BTreeMap<&str, &LayoutObject>,
    errors: &mut Vec<String>,
) {
    let mut root_owner: BTreeMap<&str, &str> = BTreeMap::new();
    for object in &document.objects {
        if object.kind != ObjectKind::Window {
            continue;
        }
        let Some(root_id) = object.config_str("root") else {
            errors.push(format!("Window {} 缺少根 Container", object.id));
            continue;
        };
        let Some(root) = by_id.get(root_id) else {
            errors.push(format!(
                "Window {} 的根 Container {root_id} 不存在",
                object.id
            ));
            continue;
        };
        if root.kind != ObjectKind::Container {
            errors.push(format!(
                "Window {} 的 root {root_id} 不是 Container",
                object.id
            ));
        }
        if root.parent.as_ref().map(ObjectId::as_str) != Some(object.id.as_str()) {
            errors.push(format!(
                "Window → root 一致但 {} 的 parent 不是 {}",
                root.id, object.id
            ));
        }
        if let Some(previous) = root_owner.insert(root_id, object.id.as_str()) {
            errors.push(format!(
                "Container {root_id} 同时作为 {previous} 与 {} 的根",
                object.id
            ));
        }
    }
    for object in &document.objects {
        if let (ObjectKind::Container, Some(parent)) = (object.kind, &object.parent) {
            let Some(parent_object) = by_id.get(parent.as_str()) else {
                continue;
            };
            if parent_object.kind == ObjectKind::Window
                && parent_object.config_str("root") != Some(object.id.as_str())
            {
                errors.push(format!(
                    "Container {} 的 parent 为 Window {}，但它不是该 Window 的 root",
                    object.id, parent_object.id
                ));
            }
        }
    }
}

fn validate_popups(
    document: &LayoutDocument,
    by_id: &BTreeMap<&str, &LayoutObject>,
    errors: &mut Vec<String>,
) {
    for object in &document.objects {
        if let Some(popup_id) = object.config_str("popup") {
            match by_id.get(popup_id) {
                None => errors.push(format!("{} 打开的 Popup {popup_id} 不存在", object.id)),
                Some(popup) => {
                    if !matches!(popup.kind, ObjectKind::Popup | ObjectKind::Menu) {
                        errors.push(format!(
                            "{} 的 popup 目标 {popup_id} 不是 Popup/Menu",
                            object.id
                        ));
                    }
                    if popup.parent.is_none() {
                        errors.push(format!(
                            "Popup {popup_id} 必须是宿主附属对象，不能是顶级对象"
                        ));
                    }
                }
            }
        }
        if object.kind.is_host_attached() && object.parent.is_none() {
            errors.push(format!(
                "{} {} 必须是宿主附属对象，不能作为顶级对象",
                object.kind, object.id
            ));
        }
    }
    for object in &document.objects {
        if !object.kind.is_host_attached() {
            continue;
        }
        if let Some(parent_popup_id) = object.config_str("parent_popup") {
            match by_id.get(parent_popup_id) {
                None => errors.push(format!(
                    "{} 的 parent_popup {parent_popup_id} 不存在",
                    object.id
                )),
                Some(parent_popup) => {
                    if parent_popup.kind != ObjectKind::Popup {
                        errors.push(format!(
                            "{} 的 parent_popup {parent_popup_id} 不是 Popup",
                            object.id
                        ));
                    }
                    let reaches_parent = object
                        .parent
                        .as_ref()
                        .map(|parent| parent.as_str())
                        .and_then(|parent| parent_chain(by_id, parent).ok())
                        .is_some_and(|chain| chain.contains(&parent_popup_id));
                    if !reaches_parent {
                        errors.push(format!(
                            "{} 的宿主父链不包含 parent_popup {parent_popup_id}",
                            object.id
                        ));
                    }
                }
            }
        }
        if let Some(host_id) = object.config_str("host") {
            match by_id.get(host_id) {
                None => errors.push(format!("{} 的 host {host_id} 不存在", object.id)),
                Some(_) => {
                    let reaches_host = object
                        .parent
                        .as_ref()
                        .map(|parent| parent.as_str())
                        .and_then(|parent| parent_chain(by_id, parent).ok())
                        .is_some_and(|chain| chain.contains(&host_id));
                    if !reaches_host {
                        errors.push(format!("{} 的 host {host_id} 不在其宿主父链上", object.id));
                    }
                }
            }
        }
    }
}

fn validate_triggers(
    document: &LayoutDocument,
    by_id: &BTreeMap<&str, &LayoutObject>,
    errors: &mut Vec<String>,
) {
    for object in &document.objects {
        let is_trigger_container = object.config_str("role") == Some("trigger-container");
        if is_trigger_container {
            if object.kind != ObjectKind::Widget {
                errors.push(format!(
                    "trigger-container {} 必须是 Widget，不能是 {}",
                    object.id, object.kind
                ));
            }
            let has_private_children = document
                .objects
                .iter()
                .any(|child| child.parent.as_ref() == Some(&object.id));
            if has_private_children {
                errors.push(format!(
                    "trigger-container {} 只能持有公开投影引用，不能包含私有子对象",
                    object.id
                ));
            }
        }
        if let Some(value) = object.config.get("triggers") {
            let Some(items) = value.as_array() else {
                errors.push(format!("{} 的 triggers 必须是数组", object.id));
                continue;
            };
            for item in items {
                let Some(target_id) = item.as_str() else {
                    errors.push(format!("{} 的 triggers 项必须是对象 ID", object.id));
                    continue;
                };
                if target_id == object.id.as_str() {
                    errors.push(format!("{} 的 triggers 不能引用自身", object.id));
                    continue;
                }
                if let Some(target) = by_id.get(target_id) {
                    if target.kind != ObjectKind::Widget {
                        errors.push(format!("{} 的触发源 {target_id} 不是 Widget", object.id));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Replacement transactions
// ---------------------------------------------------------------------------

fn merge_config(target: &mut toml::Table, patch: &toml::Table) {
    for (key, value) in patch {
        target.insert(key.clone(), value.clone());
    }
}

fn remove_from_members(group: &mut LayoutObject, member_id: &str) -> Result<(), String> {
    let Some(value) = group.config.get_mut("members") else {
        return Err(format!("{} 没有 members，不能 remove_members", group.id));
    };
    let mut removed = false;
    if let Some(items) = value.as_array_mut() {
        let before = items.len();
        items.retain(|item| item.as_str() != Some(member_id));
        removed = items.len() != before;
    }
    if !removed {
        return Err(format!(
            "remove_members 引用的 {member_id} 不是 {} 的现有成员",
            group.id
        ));
    }
    Ok(())
}

/// Applies a patch as a single configuration transaction. Any structural
/// violation rejects the whole patch and returns the original document
/// unchanged.
pub fn apply_patch(
    document: &LayoutDocument,
    patch: &LayoutPatch,
) -> Result<LayoutDocument, Vec<String>> {
    let mut working = document.clone();
    let mut errors = Vec::new();

    let mut remove_members: Vec<(ObjectId, ObjectId)> = Vec::new();
    let mut remove_objects: Vec<ObjectId> = Vec::new();
    let mut normalized_entries: Vec<PatchEntry> = Vec::new();

    for entry in &patch.entries {
        let mut object = entry.object.clone();
        if let Some(value) = object.config.remove("remove_members") {
            let Some(items) = value.as_array() else {
                errors.push(format!("{} 的 remove_members 必须是数组", object.id));
                continue;
            };
            for item in items {
                let Some(id) = item.as_str() else {
                    errors.push(format!("{} 的 remove_members 项必须是 ID", object.id));
                    continue;
                };
                remove_members.push((object.id.clone(), ObjectId::new(id)));
            }
        }
        if let Some(value) = object.config.remove("remove_objects") {
            let Some(items) = value.as_array() else {
                errors.push(format!("{} 的 remove_objects 必须是数组", object.id));
                continue;
            };
            for item in items {
                let Some(id) = item.as_str() else {
                    errors.push(format!("{} 的 remove_objects 项必须是 ID", object.id));
                    continue;
                };
                remove_objects.push(ObjectId::new(id));
            }
        }
        if let Some(existing) = working.object(entry.object.id.as_str()) {
            if existing.kind != object.kind {
                if existing.kind.is_host_attached() && object.kind == ObjectKind::Window {
                    errors.push(format!(
                        "{} 是宿主附属的 {}，不能直接升格为顶级 Window；必须显式创建新 Window、根 Container 与输出绑定",
                        object.id, existing.kind
                    ));
                } else {
                    errors.push(format!(
                        "{} 的对象类型不能从 {} 改为 {}",
                        object.id, existing.kind, object.kind
                    ));
                }
                continue;
            }
        }
        normalized_entries.push(super::config::PatchEntry {
            object,
            parent_specified: entry.parent_specified,
        });
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    // A member removal is evaluated against the current membership, before
    // the patch replaces the group's member list.
    for (group_id, member_id) in &remove_members {
        let Some(group) = working.object_mut(group_id.as_str()) else {
            errors.push(format!("remove_members 引用不存在的 Group {group_id}"));
            continue;
        };
        if group.kind != ObjectKind::WindowGroup {
            errors.push(format!("remove_members 只能用于 Window Group：{group_id}"));
            continue;
        }
        if let Err(error) = remove_from_members(group, member_id.as_str()) {
            errors.push(error);
        }
    }

    for entry in normalized_entries {
        let id = entry.object.id.clone();
        if let Some(existing) = working.object_mut(id.as_str()) {
            merge_config(&mut existing.config, &entry.object.config);
            if entry.parent_specified {
                existing.parent = entry.object.parent;
            }
        } else {
            working.objects.push(entry.object);
        }
    }

    for object_id in &remove_objects {
        if working.object(object_id.as_str()).is_none() {
            errors.push(format!("remove_objects 引用不存在的对象 {object_id}"));
            continue;
        }
        working.objects.retain(|object| &object.id != object_id);
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let validation = validate_layout(&working);
    if !validation.is_empty() {
        return Err(validation);
    }
    Ok(working)
}

// ---------------------------------------------------------------------------
// Copy and delete
// ---------------------------------------------------------------------------

fn subtree_ids(document: &LayoutDocument, root: &str) -> BTreeSet<String> {
    let mut included = BTreeSet::new();
    let Some(object) = document.object(root) else {
        return included;
    };
    include_with_descendants(document, object, &mut included);
    if object.kind == ObjectKind::WindowGroup {
        for member in object.config_str_list("members") {
            if let Some(window) = document.object(member) {
                include_with_descendants(document, window, &mut included);
            }
        }
    }
    included
}

fn include_with_descendants(
    document: &LayoutDocument,
    object: &LayoutObject,
    included: &mut BTreeSet<String>,
) {
    if !included.insert(object.id.as_str().to_string()) {
        return;
    }
    for child in &document.objects {
        if child.parent.as_ref() == Some(&object.id) {
            include_with_descendants(document, child, included);
        }
    }
}

fn rewrite_id_list(value: &mut toml::Value, mapping: &BTreeMap<String, String>) {
    if let Some(items) = value.as_array_mut() {
        for item in items {
            if let Some(id) = item.as_str() {
                if let Some(new_id) = mapping.get(id) {
                    *item = toml::Value::String(new_id.clone());
                }
            }
        }
    }
}

fn rewrite_single_id(config: &mut toml::Table, key: &str, mapping: &BTreeMap<String, String>) {
    if let Some(id) = config.get(key).and_then(toml::Value::as_str) {
        if let Some(new_id) = mapping.get(id) {
            config.insert(key.to_string(), toml::Value::String(new_id.clone()));
        }
    }
}

/// Duplicates a Window or Window Group subtree and rewrites every internal
/// relationship so the copy is independently addressable. External registry
/// IDs (provider, layout, style, action, service, state) are preserved.
pub fn copy_subtree(
    document: &LayoutDocument,
    root_id: &str,
) -> Result<(LayoutDocument, String), Vec<String>> {
    let Some(root) = document.object(root_id) else {
        return Err(vec![format!("复制目标 {root_id} 不存在")]);
    };
    if !matches!(
        root.kind,
        ObjectKind::Window
            | ObjectKind::WindowGroup
            | ObjectKind::Container
            | ObjectKind::Widget
            | ObjectKind::Popup
    ) {
        return Err(vec![format!(
            "只能复制 Window/Window Group/Widget/Popup 子树，{} 是 {}",
            root_id, root.kind
        )]);
    }
    let included = subtree_ids(document, root_id);
    let mut mapping = BTreeMap::new();
    let mut used: BTreeSet<String> = document
        .objects
        .iter()
        .map(|object| object.id.as_str().to_string())
        .collect();
    for id in &included {
        let new_id = copy_candidate(&used, id);
        used.insert(new_id.clone());
        mapping.insert(id.clone(), new_id);
    }
    let mut working = document.clone();

    for original in &document.objects {
        if !included.contains(original.id.as_str()) {
            continue;
        }
        let new_id = mapping
            .get(original.id.as_str())
            .expect("mapping generated for every copied object");
        let mut copy = original.clone();
        copy.id = ObjectId::new(new_id.clone());
        copy.parent = match original.parent.as_ref() {
            Some(parent) if mapping.contains_key(parent.as_str()) => mapping
                .get(parent.as_str())
                .map(|mapped| ObjectId::new(mapped.clone())),
            // A copied window leaves its original group instead of silently
            // joining it without the group's member list.
            Some(_) if original.id.as_str() == root_id && root.kind == ObjectKind::Window => None,
            other => other.cloned(),
        };
        rewrite_single_id(&mut copy.config, "root", &mapping);
        rewrite_single_id(&mut copy.config, "popup", &mapping);
        rewrite_single_id(&mut copy.config, "parent_popup", &mapping);
        rewrite_single_id(&mut copy.config, "host", &mapping);
        if let Some(members) = copy.config.get_mut("members") {
            rewrite_id_list(members, &mapping);
        }
        if let Some(triggers) = copy.config.get_mut("triggers") {
            rewrite_id_list(triggers, &mapping);
        }
        working.objects.push(copy);
    }
    let errors = validate_layout(&working);
    if !errors.is_empty() {
        return Err(errors);
    }
    let new_root = mapping
        .get(root_id)
        .cloned()
        .ok_or_else(|| vec!["复制映射缺失".to_string()])?;
    Ok((working, new_root))
}

fn copy_candidate(used: &BTreeSet<String>, original: &str) -> String {
    let candidate = format!("{original}-copy");
    if !used.contains(&candidate) {
        return candidate;
    }
    let mut suffix = 2;
    loop {
        let candidate = format!("{original}-copy-{suffix}");
        if !used.contains(&candidate) {
            return candidate;
        }
        suffix += 1;
    }
}

fn strong_references(document: &LayoutDocument, target: &str) -> Vec<String> {
    let mut references = Vec::new();
    for object in &document.objects {
        if object.id.as_str() == target {
            continue;
        }
        if object.parent.as_ref().map(ObjectId::as_str) == Some(target) {
            references.push(format!("{} 的 parent", object.id));
        }
        if object.config_str("root") == Some(target) {
            references.push(format!("{} 的 root", object.id));
        }
        if object.config_str("popup") == Some(target) {
            references.push(format!("{} 的 popup", object.id));
        }
        if object.config_str("parent_popup") == Some(target) {
            references.push(format!("{} 的 parent_popup", object.id));
        }
        if object.config_str("host") == Some(target) {
            references.push(format!("{} 的 host", object.id));
        }
        if object.kind == ObjectKind::WindowGroup
            && object.config_str_list("members").contains(&target)
        {
            references.push(format!("{} 的 members", object.id));
        }
    }
    references
}

/// Deletes an object only when no child or strong reference remains. Weak
/// `triggers` references are pruned; a trigger container that loses all
/// sources becomes a placeholder at resolution time.
pub fn delete_object(
    document: &LayoutDocument,
    target_id: &str,
) -> Result<LayoutDocument, Vec<String>> {
    if !document.contains(target_id) {
        return Err(vec![format!("删除目标 {target_id} 不存在")]);
    }
    let strong = strong_references(document, target_id);
    if !strong.is_empty() {
        return Err(vec![format!(
            "{target_id} 仍被强引用，需在同一事务中显式删除或改挂：{}",
            strong.join("、")
        )]);
    }
    let mut working = document.clone();
    working
        .objects
        .retain(|object| object.id.as_str() != target_id);
    for object in &mut working.objects {
        if let Some(triggers) = object.config.get_mut("triggers") {
            if let Some(items) = triggers.as_array_mut() {
                items.retain(|item| item.as_str() != Some(target_id));
            }
        }
    }
    let errors = validate_layout(&working);
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(working)
}

/// Outcome of resolving the public trigger projections of one
/// `role = "trigger-container"` widget on one output instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TriggerProjection {
    pub trigger_container: ObjectId,
    pub resolved: Vec<ObjectId>,
    pub degraded: Vec<(ObjectId, String)>,
    pub placeholder_reason: Option<String>,
}

impl TriggerProjection {
    pub fn is_placeholder(&self) -> bool {
        self.placeholder_reason.is_some()
    }
}

/// Resolves each referenced trigger widget against the registry and the
/// output-local availability predicate. Missing sources degrade one by one;
/// only losing all sources produces the entry placeholder.
pub fn resolve_trigger_container<F>(
    document: &LayoutDocument,
    registry: &ExtensionRegistry,
    catalog: &HostCatalog,
    trigger_container_id: &str,
    mut unavailable_on_output: F,
) -> Result<TriggerProjection, String>
where
    F: FnMut(&str) -> Option<String>,
{
    let Some(container) = document.object(trigger_container_id) else {
        return Err(format!("触发容器 {trigger_container_id} 不存在"));
    };
    if container.config_str("role") != Some("trigger-container") {
        return Err(format!(
            "{trigger_container_id} 未声明 role = \"trigger-container\""
        ));
    }
    let mut resolved = Vec::new();
    let mut degraded = Vec::new();
    for target_id in container.config_str_list("triggers") {
        let target = ObjectId::new(target_id);
        let Some(object) = document.object(target_id) else {
            degraded.push((target, "触发源对象已删除".into()));
            continue;
        };
        if object.kind != ObjectKind::Widget {
            degraded.push((target, "触发源不是 Widget".into()));
            continue;
        }
        let Some(provider) = object.config_str("provider") else {
            degraded.push((target, "触发源未声明 provider".into()));
            continue;
        };
        if let Some(reason) = unavailable_on_output(provider) {
            degraded.push((target, reason));
            continue;
        }
        match resolve_object_provider(registry, object) {
            Some(ProviderState::Available { .. }) => {}
            Some(ProviderState::Placeholder { reason, .. }) => {
                degraded.push((target, reason));
                continue;
            }
            None => {
                degraded.push((target, "触发源未声明 provider".into()));
                continue;
            }
        }
        let missing = catalog.missing_references(object);
        if !missing.is_empty() {
            degraded.push((target, missing.join("；")));
            continue;
        }
        resolved.push(target);
    }
    let placeholder_reason = if resolved.is_empty() {
        Some("全部触发源均不可用".into())
    } else {
        None
    };
    Ok(TriggerProjection {
        trigger_container: container.id.clone(),
        resolved,
        degraded,
        placeholder_reason,
    })
}

/// Resolves the default assembly's quick-settings trigger container for the
/// current output. Every projection is treated as available; availability
/// degrades through the registry and catalog. Only losing all sources
/// produces the AC-204 entry placeholder.
pub fn quick_settings_projection() -> Result<TriggerProjection, String> {
    let document = crate::architecture::config::windows_default_layout();
    let registry = crate::architecture::registry::official_registry();
    let catalog = crate::architecture::registry::HostCatalog::bundled_official();
    resolve_trigger_container(
        &document,
        &registry,
        &catalog,
        "widget.quick-settings-trigger",
        |_| None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architecture::config::windows_default_layout;
    use crate::architecture::registry::official_registry;

    fn parse_patch(source: &str) -> LayoutPatch {
        LayoutPatch::from_toml_str(source).expect("valid test patch")
    }

    #[test]
    fn split_taskbar_transaction_commits_atomically_and_updates_relationships() {
        let default = windows_default_layout();
        let updated = apply_split_taskbar(&default).expect("split taskbar must succeed");
        verify_split_taskbar(&updated).expect("split taskbar invariants");

        assert!(!updated.contains("window.tasks"));
        assert!(!updated.contains("window.tray"));
        let group = updated.object("group.bottom-taskbar").unwrap();
        assert_eq!(
            group.config_str_list("members"),
            vec!["window.tasks-left", "window.tray-right"]
        );
        assert_eq!(
            updated
                .object("container.tasks-root")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tasks-left")
        );
        assert_eq!(
            updated
                .object("container.tray-root")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tray-right")
        );
        assert_eq!(
            updated
                .object("popup.quick-settings")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tray-right")
        );
        assert!(group.config_table("reserve").is_some());
        for window in ["window.tasks-left", "window.tray-right"] {
            assert_eq!(
                updated.object(window).unwrap().config_str("reserve"),
                Some("group-managed")
            );
        }
    }

    #[test]
    fn split_taskbar_counterexamples_reject_the_whole_transaction() {
        let default = windows_default_layout();

        // Counterexample 1: remove_members without remove_objects leaves old
        // windows whose parent still points to group.bottom-taskbar.
        let keep_old_windows = parse_patch(
            r#"
[[objects]]
id = "group.bottom-taskbar"
kind = "window-group"
parent = ""
config = { output = "all", layout = "layout.taskbar-group-split", members = ["window.tasks-left", "window.tray-right"], remove_members = ["window.tasks", "window.tray"], anchor = "bottom-center" }

[[objects]]
id = "window.tasks-left"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tasks-root", anchor = "bottom-start", reserve = "group-managed" }

[[objects]]
id = "window.tray-right"
kind = "window"
parent = "group.bottom-taskbar"
config = { root = "container.tray-root", anchor = "bottom-end", reserve = "group-managed" }

[[objects]]
id = "container.tasks-root"
kind = "container"
parent = "window.tasks-left"
config = { mode = "Managed", layout = "layout.tasks-flex" }

[[objects]]
id = "container.tray-root"
kind = "container"
parent = "window.tray-right"
config = { mode = "Managed", layout = "layout.tray-flex" }

[[objects]]
id = "popup.quick-settings"
kind = "popup"
parent = "window.tray-right"
config = { layout = "layout.quick-settings-grid", local_state = "state.quick-settings" }
"#,
        );
        let errors = apply_patch(&default, &keep_old_windows).expect_err("old windows remain");
        assert!(errors.iter().any(|msg| msg.contains("members 未包含")));

        // Counterexample 2: Group -> member is valid, but member -> Group is broken.
        let broken_member_parent = parse_patch(&SPLIT_TASKBAR_REPLACEMENT.replace(
            "id = \"window.tasks-left\"\nkind = \"window\"\nparent = \"group.bottom-taskbar\"",
            "id = \"window.tasks-left\"\nkind = \"window\"\nparent = \"\"",
        ));
        let errors =
            apply_patch(&default, &broken_member_parent).expect_err("member parent broken");
        assert!(errors.iter().any(|msg| msg.contains("parent 不是")));

        // Counterexample 3: member -> Group is valid, but Group -> member omits it.
        let broken_group_members = parse_patch(&SPLIT_TASKBAR_REPLACEMENT.replace(
            "members = [\"window.tasks-left\", \"window.tray-right\"]",
            "members = [\"window.tasks-left\"]",
        ));
        let errors =
            apply_patch(&default, &broken_group_members).expect_err("group members broken");
        assert!(errors.iter().any(|msg| msg.contains("members 未包含")));

        // Counterexample 4: Window -> root is valid, but root -> Window points elsewhere.
        let broken_root_parent = parse_patch(&SPLIT_TASKBAR_REPLACEMENT.replace(
            "id = \"container.tasks-root\"\nkind = \"container\"\nparent = \"window.tasks-left\"",
            "id = \"container.tasks-root\"\nkind = \"container\"\nparent = \"window.tray-right\"",
        ));
        let errors = apply_patch(&default, &broken_root_parent).expect_err("root parent broken");
        assert!(errors.iter().any(|msg| msg.contains("parent 不是")));

        // Counterexample 5: root -> Window is valid, but Window -> root is missing.
        let broken_window_root = parse_patch(
            &SPLIT_TASKBAR_REPLACEMENT.replace("root = \"container.tasks-root\", ", ""),
        );
        let errors = apply_patch(&default, &broken_window_root).expect_err("window root missing");
        assert!(errors.iter().any(|msg| msg.contains("缺少根 Container")));

        // Counterexample 6: popup.quick-settings stays attached to deleted window.tray.
        let stale_popup_parent = parse_patch(&SPLIT_TASKBAR_REPLACEMENT.replace(
            "id = \"popup.quick-settings\"\nkind = \"popup\"\nparent = \"window.tray-right\"",
            "id = \"popup.quick-settings\"\nkind = \"popup\"\nparent = \"window.tray\"",
        ));
        let errors =
            apply_patch(&default, &stale_popup_parent).expect_err("popup left on old tray");
        assert!(errors
            .iter()
            .any(|msg| msg.contains("parent window.tray 不存在")));

        // Counterexample 7: both new windows claim their own reserve while group reserves.
        let duplicate_reserve = parse_patch(&SPLIT_TASKBAR_REPLACEMENT.replace(
            "reserve = \"group-managed\"",
            "reserve = { mode = \"window\", thickness = 64, margin = 16 }",
        ));
        let errors = apply_patch(&default, &duplicate_reserve).expect_err("duplicate reserve");
        assert!(errors.iter().any(|msg| msg.contains("不能单独申请预留")));
    }

    #[test]
    fn quick_settings_requires_explicit_window_and_rejects_direct_popup_promotion() {
        let default = windows_default_layout();

        // Explicit Window + root Container + output binding succeeds while
        // keeping popup.quick-settings intact.
        let pinned = apply_quick_settings_window(&default).expect("explicit window succeeds");
        assert!(pinned.contains("window.quick-settings"));
        assert!(pinned.contains("container.quick-settings-window-root"));
        assert!(pinned.contains("container.quick-settings-window-content"));
        // The existing popup and its focus stack remain in place.
        assert_eq!(
            pinned.object("popup.quick-settings").unwrap().kind,
            ObjectKind::Popup
        );
        assert_eq!(
            pinned
                .object("popup.quick-settings")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("window.tray")
        );
        assert_eq!(
            pinned
                .object("container.quick-settings-content")
                .unwrap()
                .parent
                .as_ref()
                .map(ObjectId::as_str),
            Some("popup.quick-settings")
        );
        assert_eq!(
            pinned
                .object("popup.network-details")
                .unwrap()
                .config_str("parent_popup"),
            Some("popup.quick-settings")
        );

        // Direct promotion of popup.quick-settings to Window must be rejected.
        let promote = parse_patch(
            r#"
[[objects]]
id = "popup.quick-settings"
kind = "window"
parent = ""
config = { output = "all", root = "container.quick-settings-content" }
"#,
        );
        let errors = apply_patch(&default, &promote).expect_err("direct promotion must fail");
        assert!(errors.iter().any(|msg| msg.contains("升格")));
    }

    #[test]
    fn trigger_container_resolves_per_output_and_shows_placeholder_only_when_all_missing() {
        let default = windows_default_layout();
        let registry = official_registry();
        let catalog = HostCatalog::bundled_official();

        // Output A lacks battery -> network and audio remain.
        let no_battery = resolve_trigger_container(
            &default,
            &registry,
            &catalog,
            "widget.quick-settings-trigger",
            |provider| (provider == "org.luwe.battery").then(|| "本输出无电池".into()),
        )
        .expect("resolve output A");
        assert!(!no_battery.is_placeholder());
        assert_eq!(no_battery.resolved.len(), 2);
        assert_eq!(no_battery.degraded.len(), 1);

        // Output B lacks network -> audio and battery remain.
        let no_network = resolve_trigger_container(
            &default,
            &registry,
            &catalog,
            "widget.quick-settings-trigger",
            |provider| (provider == "org.luwe.network").then(|| "网络离线".into()),
        )
        .expect("resolve output B");
        assert!(!no_network.is_placeholder());
        assert_eq!(no_network.resolved.len(), 2);

        // All three unavailable -> entry placeholder.
        let all_missing = resolve_trigger_container(
            &default,
            &registry,
            &catalog,
            "widget.quick-settings-trigger",
            |_| Some("不可用".into()),
        )
        .expect("resolve all missing");
        assert!(all_missing.is_placeholder());
        assert!(all_missing.resolved.is_empty());
        assert_eq!(all_missing.degraded.len(), 3);
    }

    #[test]
    fn copy_rewrites_group_members_and_host_and_delete_prunes_weak_triggers() {
        let mut document = windows_default_layout();
        // Add an explicit `host` field on popup.network-details to prove `host`
        // is rewritten alongside parent/root/members/popup/parent_popup/triggers.
        document
            .object_mut("popup.network-details")
            .unwrap()
            .config
            .insert("host".into(), toml::Value::String("widget.network".into()));

        let (copied_doc, new_group_id) =
            copy_subtree(&document, "group.bottom-taskbar").expect("copy group");
        assert_eq!(new_group_id, "group.bottom-taskbar-copy");
        let copied_group = copied_doc.object(&new_group_id).unwrap();
        assert_eq!(
            copied_group.config_str_list("members"),
            vec!["window.tasks-copy", "window.tray-copy"]
        );
        assert_eq!(
            copied_doc
                .object("popup.network-details-copy")
                .unwrap()
                .config_str("host"),
            Some("widget.network-copy")
        );

        // Deleting widget.battery succeeds (only weak triggers reference it)
        // and prunes it from widget.quick-settings-trigger.triggers.
        let after_delete = delete_object(&document, "widget.battery").expect("delete battery");
        assert!(!after_delete.contains("widget.battery"));
        assert_eq!(
            after_delete
                .object("widget.quick-settings-trigger")
                .unwrap()
                .config_str_list("triggers"),
            vec!["widget.network", "widget.audio"]
        );

        // Deleting widget.network fails because popup.network-details strongly
        // references it as parent and host.
        assert!(delete_object(&document, "widget.network").is_err());
    }

    #[test]
    fn quick_settings_projection_resolves_three_sources() {
        let projection = quick_settings_projection().expect("default assembly resolves");
        assert!(!projection.is_placeholder());
        assert_eq!(projection.resolved.len(), 3);
        assert!(projection.degraded.is_empty());
    }
}
