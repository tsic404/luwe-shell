//! Launcher browsing, search, calculator entry and launch feedback (C-27,
//! C-60 .. C-63, C-76, C-84).

use std::collections::HashMap;

use crate::ids::AppId;
use crate::model::{AppCategory, AppEntry, LauncherView, SettingsSubpanel};

pub const RECENT_LIMIT: usize = 6;
pub const LAUNCH_TIMEOUT_MS: u64 = 15_000;

pub fn category_label(category: AppCategory) -> &'static str {
    match category {
        AppCategory::AudioVideo => "影音",
        AppCategory::Audio => "音频",
        AppCategory::Video => "视频",
        AppCategory::Development => "开发",
        AppCategory::Education => "教育",
        AppCategory::Game => "游戏",
        AppCategory::Graphics => "图形",
        AppCategory::Network => "网络",
        AppCategory::Office => "办公",
        AppCategory::Science => "科学",
        AppCategory::Settings => "设置",
        AppCategory::System => "系统",
        AppCategory::Utility => "实用工具",
        AppCategory::Uncategorized => "未分类",
    }
}

/// Visible Desktop Entry applications ordered by localized name.
pub fn visible_apps(launcher: &LauncherView) -> Vec<&AppEntry> {
    let mut apps: Vec<&AppEntry> = launcher.apps.iter().filter(|app| app.visible).collect();
    apps.sort_by(|a, b| {
        a.sort_key
            .to_lowercase()
            .cmp(&b.sort_key.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.app_id.cmp(&b.app_id))
    });
    apps
}

/// Application search matches localized name and keywords only. The query is
/// never executed or forwarded to Settings or Session.
pub fn search_apps<'a>(launcher: &'a LauncherView, query: &str) -> Vec<&'a AppEntry> {
    let needle = query.trim().to_lowercase();
    visible_apps(launcher)
        .into_iter()
        .filter(|app| {
            if needle.is_empty() {
                return true;
            }
            app.name.to_lowercase().contains(&needle)
                || app.sort_key.to_lowercase().contains(&needle)
                || app
                    .keywords
                    .iter()
                    .any(|keyword| keyword.to_lowercase().contains(&needle))
        })
        .collect()
}

/// Categories that actually contain a visible app, in Desktop Entry order.
pub fn available_categories(launcher: &LauncherView) -> Vec<AppCategory> {
    let apps = visible_apps(launcher);
    let mut categories: Vec<AppCategory> = AppCategory::STANDARD
        .iter()
        .copied()
        .filter(|category| {
            apps.iter()
                .any(|app| app.categories.iter().any(|item| item == category))
        })
        .collect();
    if apps.iter().any(|app| app.categories.is_empty()) {
        categories.push(AppCategory::Uncategorized);
    }
    categories
}

pub fn apps_in_category(launcher: &LauncherView, category: Option<AppCategory>) -> Vec<&AppEntry> {
    visible_apps(launcher)
        .into_iter()
        .filter(|app| match category {
            None => true,
            Some(AppCategory::Uncategorized) => app.categories.is_empty(),
            Some(wanted) => app.categories.contains(&wanted),
        })
        .collect()
}

pub fn pinned_apps(launcher: &LauncherView) -> Vec<&AppEntry> {
    launcher
        .pinned
        .iter()
        .filter_map(|id| {
            launcher
                .apps
                .iter()
                .find(|app| &app.app_id == id && app.visible)
        })
        .collect()
}

pub fn recent_apps(launcher: &LauncherView) -> Vec<&AppEntry> {
    let mut seen = Vec::new();
    let mut recent = Vec::new();
    for id in &launcher.recent {
        if seen.contains(id) {
            continue;
        }
        seen.push(id.clone());
        if let Some(app) = launcher
            .apps
            .iter()
            .find(|app| &app.app_id == id && app.visible)
        {
            recent.push(app);
        }
        if recent.len() == RECENT_LIMIT {
            break;
        }
    }
    recent
}

/// Whether the launcher may submit a launch for this app right now.
pub fn launch_availability(app: &AppEntry) -> Result<(), String> {
    if !app.visible {
        return Err("应用已隐藏，不能在本登录打开".into());
    }
    if !app.launchable {
        return Err(app
            .invalid_reason
            .clone()
            .unwrap_or_else(|| "应用已移除，无法在本登录打开".into()));
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsSearchResult<'a> {
    /// Settings published no subpanel catalogue for this login.
    Unavailable(&'a str),
    /// No subpanel matched the query.
    Empty,
    Matches(Vec<&'a SettingsSubpanel>),
}

/// Searches only the subpanels Settings published for this login. A missing
/// catalogue is distinct from an empty match.
pub fn search_settings<'a>(launcher: &'a LauncherView, query: &str) -> SettingsSearchResult<'a> {
    let Some(subpanels) = &launcher.settings_subpanels else {
        let reason = launcher
            .settings_entry_reason
            .as_deref()
            .unwrap_or("Settings 尚未发布可达的设置子面板");
        return SettingsSearchResult::Unavailable(reason);
    };
    if subpanels.is_empty() {
        return SettingsSearchResult::Empty;
    }
    let needle = query.trim().to_lowercase();
    let mut matches: Vec<&SettingsSubpanel> = subpanels
        .iter()
        .filter(|subpanel| {
            if needle.is_empty() {
                return true;
            }
            subpanel.title.to_lowercase().contains(&needle)
                || subpanel
                    .keywords
                    .iter()
                    .any(|keyword| keyword.to_lowercase().contains(&needle))
        })
        .collect();
    matches.sort_by(|a, b| a.title.cmp(&b.title));
    if matches.is_empty() {
        SettingsSearchResult::Empty
    } else {
        SettingsSearchResult::Matches(matches)
    }
}

pub fn settings_availability(subpanel: &SettingsSubpanel) -> Result<(), String> {
    if subpanel.available {
        Ok(())
    } else {
        Err(subpanel
            .invalid_reason
            .clone()
            .unwrap_or_else(|| "该设置子面板当前不可达".into()))
    }
}

/// Validates a desktop entry name before Files is asked to create it.
pub fn validate_desktop_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("名称不能为空".into());
    }
    if trimmed.chars().count() > 255 {
        return Err("名称过长".into());
    }
    if trimmed == "." || trimmed == ".." {
        return Err("名称无效".into());
    }
    if trimmed.contains('/') || trimmed.contains('\0') {
        return Err("名称不能包含斜杠或空字符".into());
    }
    Ok(trimmed.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchPhase {
    Submitted,
    ProcessStarted,
    /// Session confirmed a first window but its reference does not match the
    /// current focus, so the launcher stays open with a hint.
    FirstWindowConfirmed,
    FirstWindowFocused,
    Failed(String),
    UnconfirmedTimeout,
}

impl LaunchPhase {
    /// Taskbar label (C-84).
    pub fn label(&self) -> &str {
        match self {
            LaunchPhase::Submitted => "启动中",
            LaunchPhase::ProcessStarted => "已启动，未确认窗口",
            LaunchPhase::FirstWindowConfirmed => "首窗已出现",
            LaunchPhase::FirstWindowFocused => "首窗已获焦",
            LaunchPhase::Failed(reason) => {
                if reason.trim().is_empty() {
                    "无法在此会话启动"
                } else {
                    "启动失败"
                }
            }
            LaunchPhase::UnconfirmedTimeout => "启动结果未确认",
        }
    }

    /// Launcher hint for the third state (C-76).
    pub fn launcher_hint(&self) -> Option<&str> {
        match self {
            LaunchPhase::FirstWindowConfirmed => Some("首窗已出现，可从任务栏继续"),
            LaunchPhase::Failed(_) => Some("启动失败"),
            LaunchPhase::UnconfirmedTimeout => Some("启动结果未确认"),
            _ => None,
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self, LaunchPhase::Submitted | LaunchPhase::ProcessStarted)
    }

    pub fn failure_reason(&self) -> Option<&str> {
        match self {
            LaunchPhase::Failed(reason) if !reason.trim().is_empty() => Some(reason.as_str()),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchRecord {
    pub app_id: AppId,
    pub request_id: u64,
    pub phase: LaunchPhase,
    pub dispatched_ms: u64,
}

/// Tracks launch feedback per app for the current shell instance. It never
/// creates a window record and never retries on its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchTracker {
    records: HashMap<AppId, LaunchRecord>,
}

impl LaunchTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn get(&self, app_id: &AppId) -> Option<&LaunchRecord> {
        self.records.get(app_id)
    }

    pub fn phase(&self, app_id: &AppId) -> Option<&LaunchPhase> {
        self.records.get(app_id).map(|record| &record.phase)
    }

    /// Records a new launch request unless one is already unresolved.
    pub fn begin(&mut self, app_id: AppId, request_id: u64, now_ms: u64) -> bool {
        if let Some(existing) = self.records.get(&app_id) {
            if existing.phase.busy() {
                return false;
            }
        }
        self.records.insert(
            app_id.clone(),
            LaunchRecord {
                app_id,
                request_id,
                phase: LaunchPhase::Submitted,
                dispatched_ms: now_ms,
            },
        );
        true
    }

    fn matching_mut(&mut self, app_id: &AppId, request_id: u64) -> Option<&mut LaunchRecord> {
        self.records
            .get_mut(app_id)
            .filter(|record| record.request_id == request_id)
    }

    pub fn on_process_started(&mut self, app_id: &AppId, request_id: u64) -> bool {
        let Some(record) = self.matching_mut(app_id, request_id) else {
            return false;
        };
        if matches!(
            record.phase,
            LaunchPhase::Submitted | LaunchPhase::ProcessStarted
        ) {
            record.phase = LaunchPhase::ProcessStarted;
            true
        } else {
            false
        }
    }

    /// Applies a first-window confirmation. `reference_focused` is true only
    /// when Session's opaque first-window reference equals the current
    /// authoritative focus reference for this login and seat.
    pub fn on_first_window(
        &mut self,
        app_id: &AppId,
        request_id: u64,
        reference_focused: bool,
    ) -> bool {
        let Some(record) = self.matching_mut(app_id, request_id) else {
            return false;
        };
        if record.phase == LaunchPhase::FirstWindowFocused {
            return false;
        }
        record.phase = if reference_focused {
            LaunchPhase::FirstWindowFocused
        } else {
            LaunchPhase::FirstWindowConfirmed
        };
        true
    }

    pub fn on_failed(&mut self, app_id: &AppId, request_id: u64, reason: String) -> bool {
        let Some(record) = self.matching_mut(app_id, request_id) else {
            return false;
        };
        record.phase = LaunchPhase::Failed(reason);
        true
    }

    /// C-2 reported an unknown result: stop the busy indicator without
    /// declaring failure.
    pub fn on_unknown(&mut self, app_id: &AppId, request_id: u64) -> bool {
        let Some(record) = self.matching_mut(app_id, request_id) else {
            return false;
        };
        record.phase = LaunchPhase::UnconfirmedTimeout;
        true
    }

    /// Applies the 15-second presentation deadline. A launch with process
    /// evidence stays at "已启动，未确认窗口" instead of timing out.
    pub fn tick(&mut self, now_ms: u64) -> Vec<AppId> {
        let mut timed_out = Vec::new();
        for record in self.records.values_mut() {
            if record.phase == LaunchPhase::Submitted
                && now_ms.saturating_sub(record.dispatched_ms) >= LAUNCH_TIMEOUT_MS
            {
                record.phase = LaunchPhase::UnconfirmedTimeout;
                timed_out.push(record.app_id.clone());
            }
        }
        timed_out
    }

    /// Removes a pinned item's feedback after unpin (C-84).
    pub fn forget(&mut self, app_id: &AppId) {
        self.records.remove(app_id);
    }

    /// Discards all feedback on rebuild or output loss; no old receipt is
    /// applied afterwards.
    pub fn reset(&mut self) {
        self.records.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::HotkeyRegistration;

    fn app(id: &str, name: &str, categories: Vec<AppCategory>) -> AppEntry {
        AppEntry {
            app_id: AppId::from(id),
            name: name.into(),
            sort_key: name.into(),
            keywords: vec![id.into()],
            categories,
            icon_name: None,
            visible: true,
            launchable: true,
            invalid_reason: None,
        }
    }

    fn launcher() -> LauncherView {
        LauncherView {
            apps: vec![
                app(
                    "terminal",
                    "终端",
                    vec![AppCategory::System, AppCategory::Utility],
                ),
                app("files", "文件", vec![AppCategory::System]),
                app("browser", "浏览器", vec![AppCategory::Network]),
                app("notes", "笔记", vec![]),
                AppEntry {
                    visible: false,
                    ..app("hidden", "隐藏应用", vec![AppCategory::Utility])
                },
            ],
            pinned: vec![AppId::from("files"), AppId::from("terminal")],
            recent: vec![AppId::from("browser"), AppId::from("hidden")],
            settings_subpanels: Some(vec![
                SettingsSubpanel {
                    id: crate::ids::SettingsSubpanelId::from("display"),
                    title: "显示".into(),
                    keywords: vec!["亮度".into(), "分辨率".into()],
                    available: true,
                    invalid_reason: None,
                },
                SettingsSubpanel {
                    id: crate::ids::SettingsSubpanelId::from("sound"),
                    title: "声音".into(),
                    keywords: vec!["音量".into()],
                    available: false,
                    invalid_reason: Some("声音页尚未发布".into()),
                },
            ]),
            settings_entry_available: true,
            settings_entry_reason: None,
            hotkey: HotkeyRegistration::Registered,
            session_actions: Vec::new(),
        }
    }

    #[test]
    fn visible_apps_sort_by_localized_name_and_exclude_hidden() {
        let view = launcher();
        let names: Vec<&str> = visible_apps(&view)
            .iter()
            .map(|app| app.name.as_str())
            .collect();
        assert_eq!(names, vec!["文件", "浏览器", "笔记", "终端"]);
        assert!(!names.contains(&"隐藏应用"));
    }

    #[test]
    fn search_matches_name_and_keywords_only_and_never_hidden() {
        let view = launcher();
        let by_name = search_apps(&view, "终");
        assert_eq!(by_name.len(), 1);
        assert_eq!(by_name[0].app_id.as_str(), "terminal");

        let by_keyword = search_apps(&view, "BROW");
        assert_eq!(by_keyword.len(), 1);
        assert_eq!(by_keyword[0].app_id.as_str(), "browser");

        assert!(search_apps(&view, "隐藏").is_empty());
        assert!(search_apps(&view, "/usr/bin/ls").is_empty());
        assert_eq!(search_apps(&view, "   ").len(), 4);
    }

    #[test]
    fn categories_only_include_populated_standard_categories_and_uncategorized() {
        let view = launcher();
        let categories = available_categories(&view);
        assert!(categories.contains(&AppCategory::System));
        assert!(categories.contains(&AppCategory::Network));
        assert!(categories.contains(&AppCategory::Utility));
        assert!(categories.contains(&AppCategory::Uncategorized));
        assert!(!categories.contains(&AppCategory::Game));

        let uncategorized = apps_in_category(&view, Some(AppCategory::Uncategorized));
        assert_eq!(uncategorized.len(), 1);
        assert_eq!(uncategorized[0].name, "笔记");

        let all = apps_in_category(&view, None);
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn pinned_and_recent_respect_visibility_and_limits() {
        let view = launcher();
        let pinned: Vec<&str> = pinned_apps(&view)
            .iter()
            .map(|app| app.app_id.as_str())
            .collect();
        assert_eq!(pinned, vec!["files", "terminal"]);
        let recent: Vec<&str> = recent_apps(&view)
            .iter()
            .map(|app| app.app_id.as_str())
            .collect();
        assert_eq!(recent, vec!["browser"]);
    }

    #[test]
    fn settings_search_distinguishes_missing_catalogue_and_no_match() {
        let mut view = launcher();
        let matches = search_settings(&view, "亮度");
        let SettingsSearchResult::Matches(rows) = matches else {
            panic!("expected matches");
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "显示");
        assert!(settings_availability(rows[0]).is_ok());

        assert_eq!(
            search_settings(&view, "打印机"),
            SettingsSearchResult::Empty
        );

        let unavailable = search_settings(&view, "音量");
        let SettingsSearchResult::Matches(rows) = unavailable else {
            panic!("expected matches");
        };
        let sound = rows
            .iter()
            .find(|row| row.id.as_str() == "sound")
            .expect("sound row");
        assert!(settings_availability(sound).is_err());

        view.settings_subpanels = None;
        view.settings_entry_reason = Some("Settings 未响应".into());
        assert_eq!(
            search_settings(&view, "显示"),
            SettingsSearchResult::Unavailable("Settings 未响应")
        );
    }

    #[test]
    fn desktop_names_reject_paths_and_empty_values() {
        assert_eq!(validate_desktop_name(" 新文件 ").unwrap(), "新文件");
        assert!(validate_desktop_name("").is_err());
        assert!(validate_desktop_name("..").is_err());
        assert!(validate_desktop_name("a/b").is_err());
        assert!(validate_desktop_name("a\0b").is_err());
    }

    #[test]
    fn launch_feedback_follows_receipts_and_timeout_rules() {
        let mut tracker = LaunchTracker::new();
        let app = AppId::from("terminal");
        assert!(tracker.begin(app.clone(), 7, 1_000));
        // A second request while the first is unresolved is not dispatched.
        assert!(!tracker.begin(app.clone(), 8, 1_100));
        assert_eq!(tracker.phase(&app), Some(&LaunchPhase::Submitted));

        assert!(tracker.on_process_started(&app, 7));
        // Process evidence never times out into a failure.
        assert!(tracker.tick(100_000).is_empty());
        assert_eq!(tracker.phase(&app), Some(&LaunchPhase::ProcessStarted));

        // First window without a matching focus reference stays at L3c.
        assert!(tracker.on_first_window(&app, 7, false));
        assert_eq!(
            tracker.phase(&app),
            Some(&LaunchPhase::FirstWindowConfirmed)
        );
        assert_eq!(
            tracker.phase(&app).unwrap().launcher_hint(),
            Some("首窗已出现，可从任务栏继续")
        );
        assert!(tracker.on_first_window(&app, 7, true));
        assert_eq!(tracker.phase(&app), Some(&LaunchPhase::FirstWindowFocused));

        // Late receipts for an older request do not override the current one.
        assert!(!tracker.on_failed(&app, 6, "旧请求".into()));
        assert_eq!(tracker.phase(&app), Some(&LaunchPhase::FirstWindowFocused));

        // A new launch may start after the previous one is resolved.
        assert!(tracker.begin(app.clone(), 9, 200_000));
        assert!(tracker.tick(214_999).is_empty());
        assert_eq!(tracker.tick(215_000), vec![app.clone()]);
        assert_eq!(tracker.phase(&app), Some(&LaunchPhase::UnconfirmedTimeout));
    }

    #[test]
    fn failure_without_reason_uses_session_fallback_text() {
        let mut tracker = LaunchTracker::new();
        let app = AppId::from("broken");
        assert!(tracker.begin(app.clone(), 1, 0));
        assert!(tracker.on_failed(&app, 1, String::new()));
        let phase = tracker.phase(&app).unwrap();
        assert_eq!(phase.label(), "无法在此会话启动");
        assert_eq!(phase.failure_reason(), None);
        assert!(!phase.busy());
    }
}
