//! Extension manifests, the trusted provider registry and host external-ID
//! catalog (M-201, M-203, C-200).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use super::config::{LayoutObject, ObjectId, ObjectKind};

pub const MANIFEST_SCHEMA: &str = "org.luwe.shell.extension";
pub const MANIFEST_VERSION: u32 = 1;
pub const NATIVE_RUST_GTK4: &str = "native-rust-gtk4";
pub const HOST_SDK: SdkVersion = SdkVersion { major: 2, minor: 0 };

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SdkVersion {
    pub major: u32,
    pub minor: u32,
}

impl SdkVersion {
    pub fn parse(value: &str) -> Result<Self, String> {
        let (major, minor) = value
            .split_once('.')
            .ok_or_else(|| format!("SDK 版本必须为 major.minor：{value}"))?;
        Ok(Self {
            major: major
                .parse()
                .map_err(|_| format!("SDK 主版本无效：{value}"))?,
            minor: minor
                .parse()
                .map_err(|_| format!("SDK 次版本无效：{value}"))?,
        })
    }
}

impl fmt::Display for SdkVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdkRange {
    pub min: SdkVersion,
    pub max: SdkVersion,
    pub max_wildcard: bool,
}

impl SdkRange {
    pub fn parse(min: &str, max: &str) -> Result<Self, String> {
        let min = SdkVersion::parse(min)?;
        let (major_text, minor_text) = max
            .split_once('.')
            .ok_or_else(|| format!("SDK 上限必须为 major.minor 或 major.x：{max}"))?;
        let major: u32 = major_text
            .parse()
            .map_err(|_| format!("SDK 上限主版本无效：{max}"))?;
        if minor_text == "x" {
            return Ok(Self {
                min,
                max: SdkVersion { major, minor: 0 },
                max_wildcard: true,
            });
        }
        let minor: u32 = minor_text
            .parse()
            .map_err(|_| format!("SDK 上限次版本无效：{max}"))?;
        Ok(Self {
            min,
            max: SdkVersion { major, minor },
            max_wildcard: false,
        })
    }

    pub fn accepts(&self, host: SdkVersion) -> bool {
        if host < self.min {
            return false;
        }
        if self.max_wildcard {
            host.major == self.max.major
        } else {
            host <= self.max
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionManifest {
    pub schema: String,
    pub manifest_version: u32,
    pub id: String,
    pub kind: ObjectKind,
    pub version: String,
    pub execution: String,
    pub sdk: SdkRange,
    pub entry: String,
    pub dependencies: Vec<String>,
    pub permissions: BTreeSet<String>,
    pub composable_with: Vec<String>,
    pub config_schema: String,
    pub state_schema: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSdk {
    min: String,
    max: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    schema: String,
    manifest_version: u32,
    id: String,
    kind: String,
    version: String,
    execution: String,
    sdk: RawSdk,
    entry: String,
    #[serde(default)]
    dependencies: Vec<String>,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    composable_with: Vec<String>,
    config_schema: String,
    state_schema: String,
}

fn parse_version(value: &str) -> Result<(), String> {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|part| part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit()))
    {
        return Err(format!("版本号必须为 major.minor.patch：{value}"));
    }
    Ok(())
}

impl ExtensionManifest {
    pub fn from_toml_str(source: &str) -> Result<Self, String> {
        let raw: RawManifest =
            toml::from_str(source).map_err(|error| format!("扩展清单解析失败：{error}"))?;
        if raw.schema != MANIFEST_SCHEMA {
            return Err(format!("不支持的清单 schema：{}", raw.schema));
        }
        if raw.manifest_version != MANIFEST_VERSION {
            return Err(format!("不支持的清单版本：{}", raw.manifest_version));
        }
        if raw.id.trim().is_empty() {
            return Err("扩展 ID 不能为空".into());
        }
        let kind =
            ObjectKind::parse(&raw.kind).ok_or_else(|| format!("未知扩展类型：{}", raw.kind))?;
        if !kind.is_extension_class() {
            return Err(format!("{} 不是六类扩展对象", raw.kind));
        }
        parse_version(&raw.version)?;
        if raw.execution.trim().is_empty() {
            return Err("execution 不能为空".into());
        }
        if raw.entry.trim().is_empty() {
            return Err("entry 不能为空".into());
        }
        if raw.config_schema.trim().is_empty() || raw.state_schema.trim().is_empty() {
            return Err("config_schema 与 state_schema 不能为空".into());
        }
        let sdk = SdkRange::parse(&raw.sdk.min, &raw.sdk.max)?;
        Ok(Self {
            schema: raw.schema,
            manifest_version: raw.manifest_version,
            id: raw.id,
            kind,
            version: raw.version,
            execution: raw.execution,
            sdk,
            entry: raw.entry,
            dependencies: raw.dependencies,
            permissions: raw.permissions.into_iter().collect(),
            composable_with: raw.composable_with,
            config_schema: raw.config_schema,
            state_schema: raw.state_schema,
        })
    }

    pub fn declares(&self, permission: &str) -> bool {
        self.permissions.contains(permission)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    InvalidManifest(String),
    DuplicateId(String),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::InvalidManifest(reason) => write!(f, "清单无效：{reason}"),
            RegistryError::DuplicateId(id) => write!(f, "扩展 ID 重复：{id}"),
        }
    }
}

impl std::error::Error for RegistryError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MissingReason {
    UnknownProvider,
    UnsupportedExecution(String),
    MissingNativeBinding(String),
    IncompatibleSdk {
        min: String,
        max: String,
        host: String,
    },
    MissingDependency(String),
    DependencyUnavailable {
        dependency: String,
        reason: String,
    },
}

impl MissingReason {
    pub fn message(&self) -> String {
        match self {
            MissingReason::UnknownProvider => "未注册的 provider".to_string(),
            MissingReason::UnsupportedExecution(execution) => {
                format!("执行模型 {execution} 未被当前宿主接受（仅支持 {NATIVE_RUST_GTK4}）")
            }
            MissingReason::MissingNativeBinding(provider) => {
                format!("provider {provider} 未绑定同版原生实现（{NATIVE_RUST_GTK4}）")
            }
            MissingReason::IncompatibleSdk { min, max, host } => {
                format!("SDK 版本不兼容：清单要求 {min}..{max}，宿主为 {host}")
            }
            MissingReason::MissingDependency(dependency) => {
                format!("依赖的扩展未注册：{dependency}")
            }
            MissingReason::DependencyUnavailable { dependency, reason } => {
                format!("依赖的扩展不可用：{dependency}（{reason}）")
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExtensionRegistry {
    manifests: BTreeMap<String, ExtensionManifest>,
    native_factories: BTreeMap<String, NativeFactory>,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, manifest: ExtensionManifest) -> Result<(), RegistryError> {
        if manifest.id.trim().is_empty() {
            return Err(RegistryError::InvalidManifest("扩展 ID 不能为空".into()));
        }
        if self.manifests.contains_key(&manifest.id) {
            return Err(RegistryError::DuplicateId(manifest.id));
        }
        self.manifests.insert(manifest.id.clone(), manifest);
        Ok(())
    }

    pub fn register_toml(&mut self, source: &str) -> Result<(), RegistryError> {
        let manifest =
            ExtensionManifest::from_toml_str(source).map_err(RegistryError::InvalidManifest)?;
        self.register(manifest)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.manifests.contains_key(id)
    }

    pub fn manifest(&self, id: &str) -> Option<&ExtensionManifest> {
        self.manifests.get(id)
    }

    /// Binds the same-build native implementation compiled into this Shell
    /// for an already registered manifest (ADR-003 option A).
    pub fn bind_native_factory(&mut self, id: &str) -> Result<NativeFactory, MissingReason> {
        let manifest = self.resolve(id)?;
        let factory = NativeFactory {
            provider: manifest.id.clone(),
            entry: manifest.entry.clone(),
            kind: manifest.kind,
            execution: manifest.execution.clone(),
        };
        self.native_factories
            .insert(id.to_string(), factory.clone());
        Ok(factory)
    }

    pub fn native_factory(&self, id: &str) -> Option<&NativeFactory> {
        self.native_factories.get(id)
    }

    /// Resolves a provider to its manifest and bound native factory. A
    /// manifest without a same-version native implementation is unavailable
    /// and must become a local placeholder.
    pub fn resolve_bound(&self, id: &str) -> Result<BoundProvider, MissingReason> {
        let manifest = self.resolve(id)?.clone();
        let factory = self
            .native_factories
            .get(id)
            .cloned()
            .ok_or_else(|| MissingReason::MissingNativeBinding(id.to_string()))?;
        Ok(BoundProvider { manifest, factory })
    }

    pub fn resolve(&self, id: &str) -> Result<&ExtensionManifest, MissingReason> {
        self.resolve_depth(id, 0)
    }

    fn resolve_depth(&self, id: &str, depth: usize) -> Result<&ExtensionManifest, MissingReason> {
        if depth > 16 {
            return Err(MissingReason::MissingDependency(id.to_string()));
        }
        let manifest = self
            .manifests
            .get(id)
            .ok_or(MissingReason::UnknownProvider)?;
        if manifest.execution != NATIVE_RUST_GTK4 {
            return Err(MissingReason::UnsupportedExecution(
                manifest.execution.clone(),
            ));
        }
        if !manifest.sdk.accepts(HOST_SDK) {
            let max = if manifest.sdk.max_wildcard {
                format!("{}.x", manifest.sdk.max.major)
            } else {
                manifest.sdk.max.to_string()
            };
            return Err(MissingReason::IncompatibleSdk {
                min: manifest.sdk.min.to_string(),
                max,
                host: HOST_SDK.to_string(),
            });
        }
        for dependency in &manifest.dependencies {
            self.resolve_depth(dependency, depth + 1)
                .map_err(|reason| MissingReason::DependencyUnavailable {
                    dependency: dependency.clone(),
                    reason: reason.message(),
                })?;
        }
        Ok(manifest)
    }

    /// Checks that a registered replacement keeps the original's composable
    /// capabilities and permission scope (replacement examples 1 and 2).
    pub fn validate_replacement(
        &self,
        original_provider: &str,
        replacement_provider: &str,
    ) -> Result<(), String> {
        let original = self
            .resolve(original_provider)
            .map_err(|reason| reason.message())?;
        let replacement = self
            .resolve(replacement_provider)
            .map_err(|reason| reason.message())?;
        if original.kind != replacement.kind {
            return Err(format!(
                "替换组件类型不一致：{} 为 {}，{} 为 {}",
                original.id, original.kind, replacement.id, replacement.kind
            ));
        }
        for capability in &original.composable_with {
            if !replacement.composable_with.contains(capability) {
                return Err(format!(
                    "替换组件 {} 缺少可组合能力 {capability}",
                    replacement.id
                ));
            }
        }
        for permission in &original.permissions {
            if !replacement.permissions.contains(permission) {
                return Err(format!("替换组件 {} 缺少权限 {permission}", replacement.id));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProviderState {
    Available {
        provider: String,
        manifest: Box<ExtensionManifest>,
        factory: NativeFactory,
    },
    Placeholder {
        provider: String,
        reason: String,
    },
}

impl ProviderState {
    pub fn is_available(&self) -> bool {
        matches!(self, ProviderState::Available { .. })
    }
}

/// Resolves the provider declared by one layout object. A missing provider
/// yields a placeholder for that object only; the rest of the layout remains
/// usable.
pub fn resolve_object_provider(
    registry: &ExtensionRegistry,
    object: &LayoutObject,
) -> Option<ProviderState> {
    let provider = object.config_str("provider")?;
    Some(match registry.resolve_bound(provider) {
        Ok(bound) => ProviderState::Available {
            provider: provider.to_string(),
            manifest: Box::new(bound.manifest),
            factory: bound.factory,
        },
        Err(reason) => ProviderState::Placeholder {
            provider: provider.to_string(),
            reason: format!("{provider}：{}", reason.message()),
        },
    })
}

/// The same-build native implementation bound to a registered manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeFactory {
    pub provider: String,
    pub entry: String,
    pub kind: ObjectKind,
    pub execution: String,
}

impl NativeFactory {
    /// Instantiates the native component for the stable object ID.
    pub fn instantiate(&self, object_id: &ObjectId) -> Result<NativeComponent, MissingReason> {
        if self.execution != NATIVE_RUST_GTK4 {
            return Err(MissingReason::UnsupportedExecution(self.execution.clone()));
        }
        Ok(NativeComponent {
            object_id: object_id.clone(),
            provider: self.provider.clone(),
            entry: self.entry.clone(),
            kind: self.kind,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeComponent {
    pub object_id: ObjectId,
    pub provider: String,
    pub entry: String,
    pub kind: ObjectKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundProvider {
    pub manifest: ExtensionManifest,
    pub factory: NativeFactory,
}

impl BoundProvider {
    pub fn instantiate(&self, object_id: &ObjectId) -> Result<NativeComponent, MissingReason> {
        self.factory.instantiate(object_id)
    }
}

/// Externally named references (`layout`, `style`, `action`, `service`,
/// `state`/`local_state`, `trigger`) are validated against the Host catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostCatalog {
    pub layouts: BTreeSet<String>,
    pub styles: BTreeSet<String>,
    pub actions: BTreeSet<String>,
    pub services: BTreeSet<String>,
    pub states: BTreeSet<String>,
    pub triggers: BTreeSet<String>,
}

impl HostCatalog {
    pub fn bundled_official() -> Self {
        let mut catalog = Self::default();
        for layout in [
            "layout.desktop-grid",
            "layout.network-list",
            "layout.notification-host",
            "layout.notification-list",
            "layout.playground",
            "layout.quick-settings-grid",
            "layout.settings-editor",
            "layout.start-menu-grid",
            "layout.taskbar-group",
            "layout.taskbar-group-split",
            "layout.tasks-flex",
            "layout.tray-flex",
        ] {
            catalog.layouts.insert(layout.to_string());
        }
        catalog.styles.insert("style.windows-default".to_string());
        catalog.styles.insert("style.taskbar-floating".to_string());
        for action in [
            "action.launcher.toggle",
            "action.power-menu",
            "action.session-menu",
        ] {
            catalog.actions.insert(action.to_string());
        }
        for service in [
            "service.app-index",
            "service.audio",
            "service.bluetooth",
            "service.display",
            "service.layout-editor",
            "service.locale-time",
            "service.network",
            "service.notifications",
            "service.portal",
            "service.power",
            "service.window-view",
        ] {
            catalog.services.insert(service.to_string());
        }
        for state in [
            "state.notification-center",
            "state.quick-settings",
            "state.start-menu",
            "state.toast",
        ] {
            catalog.states.insert(state.to_string());
        }
        for trigger in ["state.fullscreen", "state.maximized"] {
            catalog.triggers.insert(trigger.to_string());
        }
        catalog
    }

    pub fn missing_references(&self, object: &LayoutObject) -> Vec<String> {
        let mut missing = Vec::new();
        if let Some(layout) = object.config_str("layout") {
            if !self.layouts.contains(layout) {
                missing.push(format!("未知布局算法 {layout}"));
            }
        }
        if let Some(style) = object.config_str("style") {
            if !self.styles.contains(style) {
                missing.push(format!("未知样式 {style}"));
            }
        }
        if let Some(action) = object.config_str("action") {
            if !self.actions.contains(action) {
                missing.push(format!("未知动作 {action}"));
            }
        }
        if let Some(service) = object.config_str("service") {
            if !self.services.contains(service) {
                missing.push(format!("未知服务 {service}"));
            }
        }
        if let Some(state) = object.config_str("local_state") {
            if !self.states.contains(state) {
                missing.push(format!("未知局部状态 {state}"));
            }
        }
        if let Some(trigger) = object.config_str("trigger") {
            if !self.triggers.contains(trigger) {
                missing.push(format!("未知事实订阅 {trigger}"));
            }
        }
        missing
    }
}

fn official_manifest(
    kind: ObjectKind,
    id: &str,
    permissions: &[&str],
    composable: &[&str],
) -> ExtensionManifest {
    let slug = id.rsplit('.').next().unwrap_or(id);
    ExtensionManifest {
        schema: MANIFEST_SCHEMA.to_string(),
        manifest_version: MANIFEST_VERSION,
        id: id.to_string(),
        kind,
        version: "2.0.0".to_string(),
        execution: NATIVE_RUST_GTK4.to_string(),
        sdk: SdkRange::parse("2.0", "2.x").expect("bundled SDK range"),
        entry: format!("{id}.Extension"),
        dependencies: Vec::new(),
        permissions: permissions
            .iter()
            .map(|value| (*value).to_string())
            .collect(),
        composable_with: composable
            .iter()
            .map(|value| (*value).to_string())
            .collect(),
        config_schema: format!("org.luwe.{slug}.config.v1"),
        state_schema: format!("org.luwe.{slug}.state.v1"),
    }
}

/// Registry of the first-party providers shipped with the same Shell build.
pub fn official_registry() -> ExtensionRegistry {
    let mut registry = ExtensionRegistry::new();
    let widgets: [(&str, &[&str]); 24] = [
        ("org.luwe.desktop-apps", &["files.read"]),
        ("org.luwe.desktop-files", &["files.read"]),
        ("org.luwe.battery", &["power.observe"]),
        ("org.luwe.launcher", &["app-index.read"]),
        (
            "org.luwe.workspace-switcher",
            &["window.observe", "window.activate"],
        ),
        (
            "org.luwe.task-manager",
            &["window.observe", "window.activate"],
        ),
        ("org.luwe.tray", &["window.observe"]),
        ("org.luwe.quick-settings", &["window.observe"]),
        ("org.luwe.clock", &["locale.read"]),
        ("org.luwe.notifications", &["notifications.read"]),
        ("org.luwe.notification-list", &["notifications.read"]),
        ("org.luwe.network", &["network.access", "window.observe"]),
        ("org.luwe.audio", &["audio.control", "window.observe"]),
        ("org.luwe.bluetooth", &["bluetooth.control"]),
        ("org.luwe.brightness", &["display.brightness"]),
        ("org.luwe.do-not-disturb", &["notifications.control"]),
        ("org.luwe.capture", &["portal.capture"]),
        ("org.luwe.network-list", &["network.access"]),
        ("org.luwe.start-search", &["app-index.read"]),
        ("org.luwe.pinned-apps", &["app-index.read"]),
        ("org.luwe.recent-items", &["app-index.read"]),
        ("org.luwe.app-list", &["app-index.read"]),
        ("org.luwe.user-menu", &["session.control"]),
        ("org.luwe.power-menu", &["power.control"]),
    ];
    for (id, permissions) in widgets {
        let manifest = official_manifest(
            ObjectKind::Widget,
            id,
            permissions,
            &["container.open", "popup.host"],
        );
        registry
            .register(manifest)
            .expect("bundled official widget manifest");
        registry
            .bind_native_factory(id)
            .expect("bundled official widget native factory");
    }
    for id in [
        "org.luwe.auto-dock",
        "org.luwe.auto-hide",
        "org.luwe.edge-activation",
    ] {
        let manifest = official_manifest(
            ObjectKind::Behavior,
            id,
            &["window.observe"],
            &["group.behavior"],
        );
        registry
            .register(manifest)
            .expect("bundled official behavior manifest");
        registry
            .bind_native_factory(id)
            .expect("bundled official behavior native factory");
    }
    registry
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_manifests_declare_native_execution_and_resolve() {
        let registry = official_registry();
        for manifest in registry.manifests.values() {
            assert_eq!(manifest.execution, NATIVE_RUST_GTK4);
            let bound = registry
                .resolve_bound(&manifest.id)
                .expect("bundled manifest binds a native factory");
            assert_eq!(bound.factory.provider, manifest.id);
            assert_eq!(bound.factory.entry, manifest.entry);
            assert_eq!(bound.factory.execution, NATIVE_RUST_GTK4);
            let object_id = ObjectId::new(format!("widget.{}", manifest.id));
            let component = bound
                .instantiate(&object_id)
                .expect("bound native factory instantiates");
            assert_eq!(component.object_id, object_id);
            assert_eq!(component.provider, manifest.id);
            assert_eq!(component.entry, manifest.entry);
            assert_eq!(component.kind, manifest.kind);
        }
        assert!(registry.resolve("org.example.unknown").is_err());
    }

    #[test]
    fn manifest_without_native_binding_becomes_a_local_placeholder() {
        let mut registry = official_registry();
        registry
            .register(official_manifest(
                ObjectKind::Widget,
                "org.example.unbound",
                &[],
                &[],
            ))
            .expect("register manifest");
        assert!(matches!(
            registry.resolve_bound("org.example.unbound"),
            Err(MissingReason::MissingNativeBinding(ref id)) if id == "org.example.unbound"
        ));
        let mut document = super::super::config::windows_default_layout();
        document.object_mut("widget.clock").unwrap().config.insert(
            "provider".into(),
            toml::Value::String("org.example.unbound".into()),
        );
        let Some(ProviderState::Placeholder { reason, .. }) =
            resolve_object_provider(&registry, document.object("widget.clock").unwrap())
        else {
            panic!("unbound native provider must become a placeholder");
        };
        assert!(reason.contains("原生实现"), "{reason}");
    }

    #[test]
    fn unsupported_execution_and_incompatible_sdk_are_not_instantiated() {
        let mut registry = ExtensionRegistry::new();
        let mut wasm = official_manifest(ObjectKind::Widget, "org.example.wasm", &[], &[]);
        wasm.execution = "wasm-component".to_string();
        registry.register(wasm).expect("register");
        let mut incompatible = official_manifest(ObjectKind::Widget, "org.example.old", &[], &[]);
        incompatible.sdk = SdkRange::parse("1.0", "1.x").expect("range");
        registry.register(incompatible).expect("register");
        assert!(matches!(
            registry.resolve("org.example.wasm"),
            Err(MissingReason::UnsupportedExecution(_))
        ));
        assert!(matches!(
            registry.resolve("org.example.old"),
            Err(MissingReason::IncompatibleSdk { .. })
        ));
    }

    #[test]
    fn manifest_rejects_unknown_fields() {
        let source = r#"
schema = "org.luwe.shell.extension"
manifest_version = 1
id = "org.example.weather"
kind = "widget"
version = "2.0.0"
execution = "native-rust-gtk4"
sdk = { min = "2.0", max = "2.x" }
entry = "org.example.weather.Widget"
config_schema = "org.example.weather.config.v1"
state_schema = "org.example.weather.state.v1"
unknown_required = "nope"
"#;
        assert!(ExtensionManifest::from_toml_str(source).is_err());
    }

    #[test]
    fn unknown_provider_yields_local_placeholder_without_blocking_other_windows() {
        let registry = official_registry();
        let mut document = super::super::config::windows_default_layout();
        document
            .object_mut("widget.battery")
            .unwrap()
            .config
            .insert(
                "provider".into(),
                toml::Value::String("org.example.missing-battery".into()),
            );

        let battery_state =
            resolve_object_provider(&registry, document.object("widget.battery").unwrap())
                .expect("provider declared");
        assert!(matches!(
            battery_state,
            ProviderState::Placeholder { ref provider, .. }
                if provider == "org.example.missing-battery"
        ));

        // Other windows' widgets still resolve cleanly without substituting a
        // similar provider ID.
        for other in [
            "widget.desktop-apps",
            "widget.launcher-trigger",
            "widget.clock",
        ] {
            let state = resolve_object_provider(&registry, document.object(other).unwrap())
                .expect("provider declared");
            match state {
                ProviderState::Available { factory, .. } => {
                    let id = ObjectId::new(other);
                    let component = factory.instantiate(&id).expect("native component");
                    assert_eq!(component.object_id, id);
                }
                ProviderState::Placeholder { reason, .. } => {
                    panic!("{other} must remain available: {reason}");
                }
            }
        }
    }

    #[test]
    fn bundled_catalog_resolves_every_external_reference_in_bundled_presets() {
        let catalog = HostCatalog::bundled_official();
        for preset in crate::architecture::config::bundled_presets() {
            for object in &preset.objects {
                let missing = catalog.missing_references(object);
                assert!(
                    missing.is_empty(),
                    "{} {} has unresolved references: {missing:?}",
                    preset.layout_id,
                    object.id
                );
            }
        }
    }
}
