use std::path::PathBuf;

use luwe_shell_core::model::ThemeMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    Ready,
    Loading,
    Error,
    Empty,
    Partial,
    Recovery,
    Compact,
    TaskbarOverflow,
    TaskbarShared,
    Dark,
    HighContrast,
    ReducedTransparency,
    ReducedMotion,
    LauncherHome,
    LauncherSearch,
    LauncherNoMatch,
    LauncherAllApps,
    LauncherCalculator,
    LauncherCalculatorError,
    LauncherSettings,
    LauncherSettingsUnavailable,
    WindowSwitcher,
    TaskGroup,
    Workspaces,
    WorkspacesLost,
    Notifications,
    NotificationsDnd,
    NotificationPrivacy,
    BannerAndToast,
    QuickSettings,
    AudioDevices,
    AudioOffline,
    SharingDetails,
    PanelSettings,
    PanelSettingsPartial,
    SessionMenu,
    Calendar,
    DesktopMenu,
    EmptyTrash,
    TaskOverflow,
    Shell2Editor,
    Shell2Playground,
    Shell2QuickMissing,
    Shell2OutputRecovery,
}

impl Scenario {
    pub const ALL: [Scenario; 44] = [
        Scenario::Ready,
        Scenario::Loading,
        Scenario::Error,
        Scenario::Empty,
        Scenario::Partial,
        Scenario::Recovery,
        Scenario::Compact,
        Scenario::TaskbarOverflow,
        Scenario::TaskbarShared,
        Scenario::Dark,
        Scenario::HighContrast,
        Scenario::ReducedTransparency,
        Scenario::ReducedMotion,
        Scenario::LauncherHome,
        Scenario::LauncherSearch,
        Scenario::LauncherNoMatch,
        Scenario::LauncherAllApps,
        Scenario::LauncherCalculator,
        Scenario::LauncherCalculatorError,
        Scenario::LauncherSettings,
        Scenario::LauncherSettingsUnavailable,
        Scenario::WindowSwitcher,
        Scenario::TaskGroup,
        Scenario::Workspaces,
        Scenario::WorkspacesLost,
        Scenario::Notifications,
        Scenario::NotificationsDnd,
        Scenario::NotificationPrivacy,
        Scenario::BannerAndToast,
        Scenario::QuickSettings,
        Scenario::AudioDevices,
        Scenario::AudioOffline,
        Scenario::SharingDetails,
        Scenario::PanelSettings,
        Scenario::PanelSettingsPartial,
        Scenario::SessionMenu,
        Scenario::Calendar,
        Scenario::DesktopMenu,
        Scenario::EmptyTrash,
        Scenario::TaskOverflow,
        Scenario::Shell2Editor,
        Scenario::Shell2Playground,
        Scenario::Shell2QuickMissing,
        Scenario::Shell2OutputRecovery,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Scenario::Ready => "ready",
            Scenario::Loading => "loading",
            Scenario::Error => "error",
            Scenario::Empty => "empty",
            Scenario::Partial => "partial",
            Scenario::Recovery => "recovery",
            Scenario::Compact => "compact",
            Scenario::TaskbarOverflow => "taskbar-overflow",
            Scenario::TaskbarShared => "taskbar-shared",
            Scenario::Dark => "dark",
            Scenario::HighContrast => "high-contrast",
            Scenario::ReducedTransparency => "reduced-transparency",
            Scenario::ReducedMotion => "reduced-motion",
            Scenario::LauncherHome => "launcher-home",
            Scenario::LauncherSearch => "launcher-search",
            Scenario::LauncherNoMatch => "launcher-no-match",
            Scenario::LauncherAllApps => "launcher-all-apps",
            Scenario::LauncherCalculator => "launcher-calculator",
            Scenario::LauncherCalculatorError => "launcher-calculator-error",
            Scenario::LauncherSettings => "launcher-settings",
            Scenario::LauncherSettingsUnavailable => "launcher-settings-unavailable",
            Scenario::WindowSwitcher => "window-switcher",
            Scenario::TaskGroup => "task-group",
            Scenario::Workspaces => "workspaces",
            Scenario::WorkspacesLost => "workspaces-lost",
            Scenario::Notifications => "notifications",
            Scenario::NotificationsDnd => "notifications-dnd",
            Scenario::NotificationPrivacy => "notification-privacy",
            Scenario::BannerAndToast => "banner-and-toast",
            Scenario::QuickSettings => "quick-settings",
            Scenario::AudioDevices => "audio-devices",
            Scenario::AudioOffline => "audio-offline",
            Scenario::SharingDetails => "sharing-details",
            Scenario::PanelSettings => "panel-settings",
            Scenario::PanelSettingsPartial => "panel-settings-partial",
            Scenario::SessionMenu => "session-menu",
            Scenario::Calendar => "calendar",
            Scenario::DesktopMenu => "desktop-menu",
            Scenario::EmptyTrash => "empty-trash",
            Scenario::TaskOverflow => "task-overflow",
            Scenario::Shell2Editor => "shell2-editor",
            Scenario::Shell2Playground => "shell2-playground",
            Scenario::Shell2QuickMissing => "shell2-quick-missing",
            Scenario::Shell2OutputRecovery => "shell2-output-recovery",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|scenario| scenario.name() == value)
    }

    pub fn default_size(self) -> (i32, i32) {
        match self {
            Scenario::Compact
            | Scenario::LauncherHome
            | Scenario::LauncherSearch
            | Scenario::LauncherNoMatch
            | Scenario::LauncherAllApps
            | Scenario::LauncherCalculator
            | Scenario::LauncherCalculatorError
            | Scenario::LauncherSettings
            | Scenario::LauncherSettingsUnavailable
            | Scenario::WindowSwitcher
            | Scenario::Workspaces
            | Scenario::WorkspacesLost
            | Scenario::Notifications
            | Scenario::NotificationsDnd
            | Scenario::NotificationPrivacy
            | Scenario::QuickSettings
            | Scenario::AudioDevices
            | Scenario::AudioOffline
            | Scenario::SharingDetails
            | Scenario::PanelSettings
            | Scenario::PanelSettingsPartial
            | Scenario::SessionMenu
            | Scenario::Calendar
            | Scenario::DesktopMenu
            | Scenario::EmptyTrash => (640, 480),
            Scenario::TaskbarOverflow | Scenario::TaskbarShared | Scenario::TaskOverflow => {
                (488, 480)
            }
            Scenario::Shell2Editor => (1280, 800),
            Scenario::Shell2Playground => (1120, 720),
            _ => (1280, 800),
        }
    }

    pub fn default_theme(self) -> ThemeMode {
        match self {
            Scenario::Dark => ThemeMode::Dark,
            Scenario::HighContrast => ThemeMode::HighContrast,
            _ => ThemeMode::Light,
        }
    }

    pub fn compact(self) -> bool {
        let (width, _) = self.default_size();
        width <= 640
    }
}

#[derive(Clone, Debug)]
pub struct UiConfig {
    pub scenario: Scenario,
    pub width: i32,
    pub height: i32,
    pub theme_override: Option<ThemeMode>,
    pub reduced_motion: bool,
    pub language: Option<String>,
    pub screenshot_dir: Option<PathBuf>,
    pub profile_path: Option<PathBuf>,
    pub head_sha: String,
    pub caption: bool,
    pub script: Option<String>,
}

impl UiConfig {
    pub fn from_args() -> Result<Self, String> {
        Self::parse_args(std::env::args().skip(1))
    }

    pub fn parse_args<I, S>(args: I) -> Result<Self, String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut scenario = Scenario::Ready;
        let mut width: Option<i32> = None;
        let mut height: Option<i32> = None;
        let mut theme_override = None;
        let mut reduced_motion = false;
        let mut language = None;
        let mut screenshot_dir = None;
        let mut profile_path = std::env::var_os("LUWE_SHELL_PROFILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let mut head_sha =
            std::env::var("LUWE_SHELL_HEAD_SHA").unwrap_or_else(|_| "unknown".into());
        let mut caption = true;
        let mut script = None;

        let args: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            let mut next = |name: &str| -> Result<String, String> {
                index += 1;
                args.get(index)
                    .cloned()
                    .ok_or_else(|| format!("{name} requires a value"))
            };
            match arg {
                "--scenario" => {
                    let value = next("--scenario")?;
                    scenario = Scenario::parse(&value)
                        .ok_or_else(|| format!("unknown scenario: {value}"))?;
                }
                "--width" => {
                    width = Some(
                        next("--width")?
                            .parse()
                            .map_err(|_| "invalid --width".to_string())?,
                    );
                }
                "--height" => {
                    height = Some(
                        next("--height")?
                            .parse()
                            .map_err(|_| "invalid --height".to_string())?,
                    );
                }
                "--theme" => {
                    theme_override = Some(match next("--theme")?.as_str() {
                        "light" => ThemeMode::Light,
                        "dark" => ThemeMode::Dark,
                        "hc" | "high-contrast" => ThemeMode::HighContrast,
                        other => return Err(format!("unknown theme: {other}")),
                    });
                }
                "--reduced-motion" => reduced_motion = true,
                "--language" => {
                    let value = next("--language")?;
                    if value.trim().is_empty() || value.contains('\0') {
                        return Err("--language must be non-blank text".to_string());
                    }
                    language = Some(value);
                }
                "--screenshot-dir" => {
                    screenshot_dir = Some(PathBuf::from(next("--screenshot-dir")?));
                }
                "--profile" => {
                    let value = next("--profile")?;
                    if value.trim().is_empty() || value.contains('\0') {
                        return Err("--profile must be a valid path".to_string());
                    }
                    profile_path = Some(PathBuf::from(value));
                }
                "--head-sha" => head_sha = next("--head-sha")?,
                "--no-caption" => caption = false,
                "--script" => script = Some(next("--script")?),
                other => return Err(format!("unknown argument: {other}")),
            }
            index += 1;
        }
        let (default_width, default_height) = scenario.default_size();
        let caption = caption && screenshot_dir.is_some();
        Ok(Self {
            scenario,
            width: width.unwrap_or(default_width),
            height: height.unwrap_or(default_height),
            theme_override,
            reduced_motion,
            language,
            screenshot_dir,
            profile_path,
            head_sha,
            caption,
            script,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_names_are_unique_and_parse_round_trip() {
        let mut names = std::collections::HashSet::new();
        for scenario in Scenario::ALL {
            let name = scenario.name();
            assert!(
                names.insert(name.to_string()),
                "duplicate scenario name: {name}"
            );
            assert_eq!(Scenario::parse(name), Some(scenario));
            let (width, height) = scenario.default_size();
            assert!(width >= 320 && height >= 240);
            assert_eq!(scenario.compact(), width <= 640);
        }
        assert_eq!(names.len(), 44);
        assert_eq!(Scenario::parse("does-not-exist"), None);
    }

    #[test]
    fn scenario_catalog_covers_all_surfaces_and_states() {
        let names: Vec<&str> = Scenario::ALL
            .iter()
            .map(|scenario| scenario.name())
            .collect();
        for required in [
            "ready",
            "loading",
            "empty",
            "error",
            "partial",
            "recovery",
            "dark",
            "high-contrast",
            "reduced-transparency",
            "reduced-motion",
            "launcher-home",
            "launcher-search",
            "launcher-no-match",
            "launcher-all-apps",
            "launcher-calculator",
            "launcher-settings",
            "window-switcher",
            "task-group",
            "task-overflow",
            "workspaces",
            "notifications",
            "notifications-dnd",
            "notification-privacy",
            "banner-and-toast",
            "quick-settings",
            "audio-devices",
            "audio-offline",
            "sharing-details",
            "panel-settings",
            "panel-settings-partial",
            "taskbar-overflow",
            "taskbar-shared",
            "session-menu",
            "calendar",
            "desktop-menu",
            "empty-trash",
        ] {
            assert!(names.contains(&required), "missing scenario: {required}");
        }
    }

    #[test]
    fn parse_args_applies_options_and_caption_rule() {
        let config = UiConfig::parse_args([
            "--scenario",
            "launcher-search",
            "--width",
            "800",
            "--height",
            "600",
            "--theme",
            "dark",
            "--reduced-motion",
            "--language",
            "en-US",
            "--screenshot-dir",
            "shots",
            "--profile",
            "custom-profile.toml",
            "--head-sha",
            "abc123",
            "--script",
            "open-launcher,search:终端",
        ])
        .expect("valid arguments");
        assert_eq!(config.scenario, Scenario::LauncherSearch);
        assert_eq!((config.width, config.height), (800, 600));
        assert_eq!(config.theme_override, Some(ThemeMode::Dark));
        assert!(config.reduced_motion);
        assert_eq!(config.language.as_deref(), Some("en-US"));
        assert_eq!(config.screenshot_dir, Some(PathBuf::from("shots")));
        assert_eq!(
            config.profile_path,
            Some(PathBuf::from("custom-profile.toml"))
        );
        assert_eq!(config.head_sha, "abc123");
        assert!(config.caption);
        assert_eq!(config.script.as_deref(), Some("open-launcher,search:终端"));

        let defaults = UiConfig::parse_args(Vec::<&str>::new()).expect("defaults");
        assert_eq!(defaults.scenario, Scenario::Ready);
        assert_eq!((defaults.width, defaults.height), (1280, 800));
        assert!(!defaults.caption);
        assert!(!defaults.reduced_motion);
        assert_eq!(defaults.language, None);

        let no_caption = UiConfig::parse_args([
            "--scenario",
            "compact",
            "--theme",
            "high-contrast",
            "--screenshot-dir",
            "shots",
            "--no-caption",
        ])
        .expect("valid no-caption arguments");
        assert_eq!(no_caption.theme_override, Some(ThemeMode::HighContrast));
        assert!(!no_caption.caption);
        assert_eq!((no_caption.width, no_caption.height), (640, 480));
    }

    #[test]
    fn parse_args_rejects_invalid_input() {
        assert!(UiConfig::parse_args(["--scenario"]).is_err());
        assert!(UiConfig::parse_args(["--scenario", "unknown"]).is_err());
        assert!(UiConfig::parse_args(["--width", "wide"]).is_err());
        assert!(UiConfig::parse_args(["--theme", "sepia"]).is_err());
        assert!(UiConfig::parse_args(["--language", "  "]).is_err());
        assert!(UiConfig::parse_args(["--language", "en\0US"]).is_err());
        assert!(UiConfig::parse_args(["--profile"]).is_err());
        assert!(UiConfig::parse_args(["--profile", "   "]).is_err());
        assert!(UiConfig::parse_args(["--unknown"]).is_err());
    }
}
