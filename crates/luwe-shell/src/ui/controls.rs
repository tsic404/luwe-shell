use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};

use gtk4::Widget;
use luwe_sdk_controls::{
    AccessibilityPreferences, Control, ControlModel, DisplayTokens, Switch, SwitchStateLabels,
    Theme, UserEvent, UserEventKind, View,
};
use luwe_shell_core::format;
use luwe_shell_core::ids::{AudioDeviceId, MediaPlayerId, OutputId};
use luwe_shell_core::model::{
    AppIdentity, AudioDirection, AudioScope, FormattingContext, PanelEdge, PanelScope,
    PanelThickness,
};

use crate::config::Scenario;
use crate::demo;
use crate::ui::AppState;

static NEXT_REVISION: AtomicI64 = AtomicI64::new(1);

#[derive(Clone, Debug)]
pub enum SdkKind {
    Retry,
    DndManual,
    BannerSwitch(AppIdentity),
    AudioRoute {
        direction: AudioDirection,
        scope: AudioScope,
    },
    Brightness {
        output: OutputId,
    },
    MediaSelect,
    PanelEdge,
    PanelThickness,
    PanelScope,
    PanelAutoHide,
}

pub struct SdkBinding {
    pub kind: SdkKind,
    pub view: View,
}

pub fn bind(
    bindings: &mut Vec<SdkBinding>,
    kind: SdkKind,
    model: ControlModel,
    theme: Theme,
    reduced_motion: bool,
) -> Option<Widget> {
    let revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
    match Control::bind(
        model,
        DisplayTokens { theme },
        AccessibilityPreferences { reduced_motion },
        revision,
    ) {
        Ok(view) => {
            let widget = view.widget().clone();
            bindings.push(SdkBinding { kind, view });
            Some(widget)
        }
        Err(error) => {
            eprintln!("luwe-shell: SDK control bind failed: {error}");
            None
        }
    }
}

pub fn bind_switch(
    bindings: &mut Vec<SdkBinding>,
    kind: SdkKind,
    model: Switch,
    theme: Theme,
    reduced_motion: bool,
    state_labels: Option<SwitchStateLabels>,
) -> Option<Widget> {
    let revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
    match Control::bind_switch(
        model,
        DisplayTokens { theme },
        AccessibilityPreferences { reduced_motion },
        revision,
        state_labels,
    ) {
        Ok(view) => {
            let widget = view.widget().clone();
            bindings.push(SdkBinding { kind, view });
            Some(widget)
        }
        Err(error) => {
            eprintln!("luwe-shell: SDK switch bind failed: {error}");
            None
        }
    }
}

pub(crate) fn switch_state_labels(
    formatting: Option<&FormattingContext>,
) -> Option<SwitchStateLabels> {
    let tag = formatting.map(format::primary_language).unwrap_or_default();
    let (on, off) = switch_state_pair(tag)?;
    Some(SwitchStateLabels {
        on: on.into(),
        off: off.into(),
    })
}

// Registered ISO 15924 script codes (lowercase). A registered script or a
// private-use script in the ISO 15924 private-use range is an explicit writing
// system; unregistered four-letter subtags and `x-` payloads do not declare a
// script.
const ISO_15924_SCRIPTS: &[&str] = &[
    "adlm", "afak", "aghb", "ahom", "arab", "aran", "armi", "armn", "avst", "bali", "bamu", "bass",
    "batk", "beng", "berf", "bhks", "blis", "bopo", "brah", "brai", "bugi", "buhd", "cakm", "cans",
    "cari", "cham", "cher", "chis", "chrs", "cirt", "copt", "cpmn", "cprt", "cyrl", "cyrs", "deva",
    "diak", "dogr", "dsrt", "dupl", "egyd", "egyh", "egyp", "elba", "elym", "ethi", "gara", "geok",
    "geor", "glag", "gong", "gonm", "goth", "gran", "grek", "gujr", "gukh", "guru", "hanb", "hang",
    "hani", "hano", "hans", "hant", "hatr", "hebr", "hira", "hluw", "hmng", "hmnp", "hntl", "hrkt",
    "hung", "inds", "ital", "jamo", "java", "jpan", "jurc", "kali", "kana", "kawi", "khar", "khmr",
    "khoj", "kitl", "kits", "knda", "kore", "kpel", "krai", "kthi", "lana", "laoo", "latf", "latg",
    "latn", "leke", "lepc", "limb", "lina", "linb", "lisu", "loma", "lyci", "lydi", "mahj", "maka",
    "mand", "mani", "marc", "maya", "medf", "mend", "merc", "mero", "mlym", "modi", "mong", "moon",
    "mroo", "mtei", "mult", "mymr", "nagm", "nand", "narb", "nbat", "newa", "nkdb", "nkgb", "nkoo",
    "nshu", "ogam", "olck", "onao", "orkh", "orya", "osge", "osma", "ougr", "palm", "pauc", "pcun",
    "pelm", "perm", "phag", "phli", "phlp", "phlv", "phnx", "piqd", "plrd", "prti", "psin", "qaaa",
    "qabx", "ranj", "rjng", "rohg", "roro", "runr", "samr", "sara", "sarb", "saur", "seal", "sgnw",
    "shaw", "shrd", "shui", "sidd", "sidt", "sind", "sinh", "sogd", "sogo", "sora", "soyo", "sund",
    "sunu", "sylo", "syrc", "syre", "syrj", "syrn", "tagb", "takr", "tale", "talu", "taml", "tang",
    "tavt", "tayo", "telu", "teng", "tfng", "tglg", "thaa", "thai", "tibt", "tirh", "tnsa", "todr",
    "tols", "toto", "tutg", "ugar", "vaii", "visp", "vith", "wara", "wcho", "wole", "xpeo", "xsux",
    "yezi", "yiii", "zanb", "zinh", "zmth", "zsye", "zsym", "zxxx", "zyyy", "zzzz",
];

fn is_private_use_script(part: &str) -> bool {
    ("qaaa"..="qabx").contains(&part)
}

fn switch_state_pair(tag: &str) -> Option<(&'static str, &'static str)> {
    let normalized = tag.to_ascii_lowercase();
    let mut subtags = normalized.split(['-', '_']).filter(|part| !part.is_empty());
    let language = subtags.next()?;
    let rest: Vec<&str> = subtags.collect();
    match language {
        "zh" => zh_switch_state_pair(&rest),
        "en" => Some(("On", "Off")),
        _ => None,
    }
}

fn zh_switch_state_pair(rest: &[&str]) -> Option<(&'static str, &'static str)> {
    // Subtag roles follow their position: an extlang can only occupy the first
    // slot after the language, and any one-letter singleton (`u`, `t`, `x`)
    // starts an extension payload whose subtags declare no script, region or
    // extlang.
    let mut explicit_hans = false;
    let mut restricted_region = false;
    for (index, &part) in rest.iter().enumerate() {
        if part.len() == 1 {
            break;
        }
        if index == 0 && part.len() == 3 && part.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        if part == "hans" {
            explicit_hans = true;
        } else if is_private_use_script(part) || ISO_15924_SCRIPTS.binary_search(&part).is_ok() {
            return None;
        } else if matches!(part, "tw" | "hk" | "mo") {
            restricted_region = true;
        }
    }
    if restricted_region && !explicit_hans {
        return None;
    }
    Some(("开", "关"))
}

pub fn sdk_theme(theme: luwe_shell_core::model::ThemeMode) -> Theme {
    match theme {
        luwe_shell_core::model::ThemeMode::Light => Theme::Light,
        luwe_shell_core::model::ThemeMode::Dark => Theme::Dark,
        luwe_shell_core::model::ThemeMode::HighContrast => Theme::HighContrast,
    }
}

pub fn poll(state: &Rc<RefCell<AppState>>) -> bool {
    let mut events = Vec::new();
    {
        let app = state.borrow();
        for binding in &app.sdk {
            while let Ok(event) = binding.view.user_events().try_recv() {
                events.push((binding.kind.clone(), event));
            }
        }
    }
    if events.is_empty() {
        return false;
    }
    {
        let mut app = state.borrow_mut();
        for (kind, event) in events {
            apply_event(&mut app, kind, event);
        }
    }
    true
}

fn apply_event(app: &mut AppState, kind: SdkKind, event: UserEvent) {
    match (kind, event.kind) {
        (SdkKind::Retry, UserEventKind::Activated) => {
            let (theme, _) = demo::configure(&mut app.controller, Scenario::Ready);
            app.theme = theme;
            app.local_error = None;
        }
        (SdkKind::DndManual, UserEventKind::SwitchRequested { desired }) => {
            app.controller.set_dnd_manual(desired);
        }
        (SdkKind::BannerSwitch(identity), UserEventKind::SwitchRequested { desired }) => {
            app.controller.set_banner_enabled(&identity, desired);
        }
        (SdkKind::AudioRoute { direction, scope }, UserEventKind::SelectionRequested { value }) => {
            let device = audio_device_from_selection(&value).to_string();
            app.controller.audio_state_mut().preselect(
                direction,
                scope,
                Some(AudioDeviceId::from(device)),
            );
        }
        (SdkKind::Brightness { output }, UserEventKind::FieldEditRequested { value }) => {
            if app.assembly.is_some()
                && crate::ui::shell2::current_trigger_binding(app)
                    .is_none_or(|binding| binding.output_id != output.as_str())
            {
                app.local_error = Some("亮度投影不属于当前输出".into());
                return;
            }
            match parse_brightness_input(&value) {
                Ok(percent) => {
                    if let Err(reason) = app.controller.submit_brightness(&output, percent) {
                        app.local_error = Some(reason);
                    } else {
                        app.local_error = None;
                    }
                }
                Err(reason) => app.local_error = Some(reason),
            }
        }
        (SdkKind::MediaSelect, UserEventKind::SelectionRequested { value }) => {
            app.controller
                .media_state_mut()
                .select(Some(MediaPlayerId::from(value)));
        }
        (SdkKind::PanelEdge, UserEventKind::SelectionRequested { value }) => {
            let edge = match value.as_str() {
                "top" => PanelEdge::Top,
                "left" => PanelEdge::Left,
                "right" => PanelEdge::Right,
                _ => PanelEdge::Bottom,
            };
            let mut prefs = app.controller.panel_preview().clone();
            prefs.edge = edge;
            app.controller.preview_panel_preferences(prefs);
        }
        (SdkKind::PanelThickness, UserEventKind::SelectionRequested { value }) => {
            let thickness = match value.as_str() {
                "thin" => PanelThickness::Thin,
                "wide" => PanelThickness::Wide,
                _ => PanelThickness::Standard,
            };
            let mut prefs = app.controller.panel_preview().clone();
            prefs.thickness = thickness;
            app.controller.preview_panel_preferences(prefs);
        }
        (SdkKind::PanelScope, UserEventKind::SelectionRequested { value }) => {
            let scope = if value == "follow-primary" {
                PanelScope::FollowPrimary
            } else {
                PanelScope::PerScreen
            };
            let mut prefs = app.controller.panel_preview().clone();
            prefs.scope = scope;
            app.controller.preview_panel_preferences(prefs);
        }
        (SdkKind::PanelAutoHide, UserEventKind::SwitchRequested { desired }) => {
            let mut prefs = app.controller.panel_preview().clone();
            prefs.auto_hide = desired;
            app.controller.preview_panel_preferences(prefs);
        }
        _ => {}
    }
}

pub(crate) fn audio_device_from_selection(value: &str) -> &str {
    value.splitn(3, '\u{1f}').nth(2).unwrap_or(value)
}

pub(crate) fn parse_brightness_input(value: &str) -> Result<u8, String> {
    value
        .trim()
        .trim_end_matches('%')
        .parse::<u8>()
        .map_err(|_| format!("亮度需要 0-100 的数字：{value}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use luwe_shell_core::model::{DateStyle, ThemeMode, TimeStyle};

    fn formatting(language: Option<&str>) -> FormattingContext {
        FormattingContext {
            language_preferences: language.into_iter().map(str::to_string).collect(),
            region: "CN".into(),
            time_zone: "Asia/Shanghai".into(),
            hour_cycle: "h23".into(),
            locale_data_version: None,
            tzdb_version: None,
            date_style: DateStyle::Short,
            time_style: TimeStyle::Short,
        }
    }

    #[test]
    fn sdk_theme_maps_shell_themes() {
        assert_eq!(sdk_theme(ThemeMode::Light), Theme::Light);
        assert_eq!(sdk_theme(ThemeMode::Dark), Theme::Dark);
        assert_eq!(sdk_theme(ThemeMode::HighContrast), Theme::HighContrast);
    }

    #[test]
    fn audio_selection_encodes_unique_routes_and_recovers_device() {
        let encoded = crate::ui::overlays::audio_option_value(
            AudioDirection::Input,
            AudioScope::Shared,
            &AudioDeviceId::from("usb-mic"),
        );
        assert_eq!(encoded, "input\u{1f}shared\u{1f}usb-mic");
        assert_eq!(audio_device_from_selection(&encoded), "usb-mic");
        assert_eq!(audio_device_from_selection("plain-device"), "plain-device");
        assert_eq!(audio_device_from_selection(""), "");

        let original = audio_device_from_selection("output\u{1f}login\u{1f}device\u{1f}rest");
        assert_eq!(original, "device\u{1f}rest");
    }

    #[test]
    fn brightness_input_accepts_percentages_and_rejects_text() {
        assert_eq!(parse_brightness_input(" 42% "), Ok(42));
        assert_eq!(parse_brightness_input("100"), Ok(100));
        assert_eq!(parse_brightness_input("0%"), Ok(0));
        assert!(parse_brightness_input("-1").is_err());
        assert!(parse_brightness_input("10 0").is_err());
        assert!(parse_brightness_input("abc").is_err());
        assert!(parse_brightness_input("256").is_err());
        let error = parse_brightness_input("text").expect_err("invalid brightness");
        assert!(error.contains("亮度需要 0-100 的数字"));
    }

    #[test]
    fn switch_state_labels_follow_host_language_without_catalog() {
        assert_eq!(
            switch_state_labels(Some(&formatting(Some("zh-Hans-TW")))),
            Some(SwitchStateLabels {
                on: "开".into(),
                off: "关".into(),
            }),
            "explicit Hans must keep the Simplified pair despite a TW region"
        );
        assert_eq!(
            switch_state_labels(Some(&formatting(Some("zh-Hans-x-latn")))),
            Some(SwitchStateLabels {
                on: "开".into(),
                off: "关".into(),
            }),
            "a private-use payload after x- is not a script declaration"
        );
        assert_eq!(
            switch_state_labels(Some(&formatting(Some("zh-u-ca-roc")))),
            Some(SwitchStateLabels {
                on: "开".into(),
                off: "关".into(),
            }),
            "an extension payload after u- must not count as an extlang or script"
        );
        assert_eq!(
            switch_state_labels(Some(&formatting(Some("zh-yue")))),
            switch_state_labels(Some(&formatting(Some("yue")))),
            "the unsupported zh-yue extlang must fall back like yue"
        );
        for tag in [
            "zha",
            "zha-CN",
            "enm",
            "enm-GB",
            "zh-Hant",
            "zh-Hant-TW",
            "zh-Latn",
            "zh-Latn-CN",
            "zh-Bopo",
            "zh-yue-Hant-HK",
            "zh-Qaab",
            "zh-TW",
            "zh-HK",
            "zh-MO",
            "fr-FR",
            "de-DE",
            "zh-yue",
            "yue",
            "zh-yue-Hant",
        ] {
            assert_eq!(
                switch_state_labels(Some(&formatting(Some(tag)))),
                None,
                "{tag} must not receive direct switch labels"
            );
        }
        for tag in [
            "zh-Hans-CN",
            "zh-Hans",
            "zh-Hans-TW",
            "zh-Hans-x-latn",
            "zh-u-ca-roc",
            "ZH-CN",
            "zh",
            "zh-SG",
        ] {
            assert_eq!(
                switch_state_labels(Some(&formatting(Some(tag)))),
                Some(SwitchStateLabels {
                    on: "开".into(),
                    off: "关".into(),
                }),
                "Chinese host language {tag} must supply the direct pair"
            );
        }
        for tag in ["en-US", "en", "EN-GB"] {
            assert_eq!(
                switch_state_labels(Some(&formatting(Some(tag)))),
                Some(SwitchStateLabels {
                    on: "On".into(),
                    off: "Off".into(),
                }),
                "English host language {tag} must supply the direct pair"
            );
        }
        assert_eq!(
            switch_state_labels(Some(&formatting(None))),
            Some(SwitchStateLabels {
                on: "开".into(),
                off: "关".into(),
            }),
            "the existing language path defaults empty preferences to zh-Hans"
        );
        assert_eq!(switch_state_labels(None), None);
    }
}
