use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicI64, Ordering};

use gtk4::Widget;
use luwe_sdk_controls::{
    AccessibilityPreferences, Control, ControlModel, DisplayTokens, Theme, UserEvent,
    UserEventKind, View,
};
use luwe_shell_core::ids::{AudioDeviceId, MediaPlayerId, OutputId};
use luwe_shell_core::model::{
    AppIdentity, AudioDirection, AudioScope, PanelEdge, PanelScope, PanelThickness,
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
            match parse_brightness_input(&value) {
                Ok(percent) => {
                    if let Err(reason) = app.controller.submit_brightness(percent) {
                        app.local_error = Some(reason);
                    } else {
                        app.local_error = None;
                    }
                }
                Err(reason) => app.local_error = Some(reason),
            }
            let _ = output;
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
    use luwe_shell_core::model::ThemeMode;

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
}
