use luwe_shell_core::contrast::{self, Rgb, ThemePalette};
use luwe_shell_core::model::{DisplayPreferences, ThemeMode};

pub const OVERLAY_FADE_IN_MS: u64 = 160;
pub const OVERLAY_FADE_OUT_MS: u64 = 120;

pub fn rgb_css(color: Rgb) -> String {
    format!("rgb({},{},{})", color.r, color.g, color.b)
}

pub fn rgba_css(color: Rgb, alpha: f64) -> String {
    format!("rgba({},{},{},{:.2})", color.r, color.g, color.b, alpha)
}

/// Builds the 26H2 stylesheet for the current palette and display preferences.
/// Surface colors and radii come from the frozen design anchors; every
/// foreground/background pair is checked by `contrast.rs`.
pub fn stylesheet(display: &DisplayPreferences) -> String {
    let palette: ThemePalette = contrast::palette(display.theme);
    let high_contrast = display.theme == ThemeMode::HighContrast;
    let surface = if display.reduce_transparency
        || !display.blur_available
        || display.theme == ThemeMode::HighContrast
    {
        rgb_css(palette.surface_bg)
    } else {
        rgba_css(palette.surface_bg, palette.surface_alpha)
    };
    let text = rgb_css(palette.text);
    let secondary = rgb_css(palette.secondary_text);
    let accent = rgb_css(palette.accent);
    let accent_text = rgb_css(palette.accent_text);
    let border = rgb_css(palette.border);
    let focus = rgb_css(palette.focus);
    let active_bg = rgb_css(palette.active_bg);
    let elevated = rgb_css(palette.elevated_bg);
    let warning_bg = rgb_css(palette.warning_bg);
    let warning_text = rgb_css(palette.warning_text);
    let error_bg = rgb_css(palette.error_bg);
    let error_text = rgb_css(palette.error_text);
    let success_bg = rgb_css(palette.success_bg);
    let success_text = rgb_css(palette.success_text);
    let badge_bg = rgb_css(palette.badge_bg);
    let badge_text = rgb_css(palette.badge_text);
    let panel_bg = rgb_css(palette.panel_bg);
    let panel_text = rgb_css(palette.panel_text);
    let panel_secondary = rgb_css(palette.panel_secondary);
    let panel_active = rgb_css(palette.panel_active_bg);
    let panel_focus = rgb_css(palette.panel_focus);
    let window_bg = rgb_css(palette.window_bg);

    let desktop_text = match display.theme {
        ThemeMode::Light | ThemeMode::Dark => "#101E37".to_string(),
        ThemeMode::HighContrast => "#FFFFFF".to_string(),
    };
    let desktop_hover = match display.theme {
        ThemeMode::Light | ThemeMode::Dark => "rgba(255,255,255,0.30)".to_string(),
        ThemeMode::HighContrast => "rgb(0,51,102)".to_string(),
    };
    let task_bg = match display.theme {
        ThemeMode::Light => "transparent".to_string(),
        ThemeMode::Dark => elevated.clone(),
        ThemeMode::HighContrast => rgb_css(palette.window_bg),
    };
    let task_border = match display.theme {
        ThemeMode::Light => "transparent".to_string(),
        _ => border.clone(),
    };
    let task_active_bg = match display.theme {
        ThemeMode::Light => elevated.clone(),
        ThemeMode::Dark => elevated.clone(),
        ThemeMode::HighContrast => active_bg.clone(),
    };
    let radius_control = if high_contrast { "4px" } else { "5px" };
    let radius_button = if high_contrast { "2px" } else { "4px" };
    let radius_card = if high_contrast { "4px" } else { "8px" };
    let dialog_border = if high_contrast {
        format!("2px solid {border}")
    } else {
        format!("1px solid {border}")
    };
    let focus_width = if high_contrast { "3px" } else { "2px" };
    let shadow = if high_contrast {
        "none".to_string()
    } else {
        "0 1px 2px rgba(7,24,61,0.07), 0 2px 5px rgba(7,24,61,0.06), 0 4px 8px rgba(7,24,61,0.04), 0 6px 10px rgba(7,24,61,0.025)"
            .to_string()
    };
    let switch_off_bg = match display.theme {
        ThemeMode::Light => elevated.clone(),
        ThemeMode::Dark => panel_bg.clone(),
        ThemeMode::HighContrast => rgb_css(palette.window_bg),
    };
    let scrim = match display.theme {
        ThemeMode::Light => "rgba(7,24,61,0.08)".to_string(),
        ThemeMode::Dark => "rgba(0,0,0,0.28)".to_string(),
        ThemeMode::HighContrast => "transparent".to_string(),
    };

    format!(
        r#"
window {{
  background-color: {window_bg};
  color: {text};
  font-family: "Noto Sans CJK SC", "Noto Sans", "DejaVu Sans", sans-serif;
  font-size: 14px;
}}
.shell-root {{
  background-color: {window_bg};
  color: {text};
}}
.desktop-bg {{
  background-color: transparent;
}}
.desktop-solid {{
  background-color: {window_bg};
}}
.desktop-icon {{
  background-color: transparent;
  background-image: none;
  color: {desktop_text};
  border: 1px solid transparent;
  border-radius: {radius_card};
  padding: 6px 4px;
  min-width: 76px;
  box-shadow: none;
  text-shadow: none;
}}
.desktop-icon:hover {{
  background-color: {desktop_hover};
}}
.desktop-icon:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.desktop-icon:disabled {{
  color: {secondary};
}}
.desktop-icon-label {{
  color: {desktop_text};
  font-size: 14px;
  font-weight: 500;
  text-shadow: 0 1px 2px rgba(7,24,61,0.35);
}}
.desktop-menu-trigger {{
  background-color: transparent;
  background-image: none;
  color: {desktop_text};
  border: 1px solid transparent;
  border-radius: {radius_button};
  padding: 4px 8px;
  font-size: 12px;
  box-shadow: none;
  text-shadow: 0 1px 2px rgba(7,24,61,0.35);
}}
.desktop-menu-trigger:hover {{
  background-color: {desktop_hover};
}}
.desktop-menu-trigger:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.panel {{
  background-color: {panel_bg};
  color: {panel_text};
}}
.panel-bottom {{
  box-shadow: inset 0 1px 0 {border};
}}
.panel-top {{
  box-shadow: inset 0 -1px 0 {border};
}}
.panel-left {{
  box-shadow: inset -1px 0 0 {border};
}}
.panel-right {{
  box-shadow: inset 1px 0 0 {border};
}}
.panel-button {{
  background-color: transparent;
  background-image: none;
  color: {panel_text};
  border: none;
  border-radius: {radius_card};
  padding: 0;
  min-width: 0;
  min-height: 0;
  box-shadow: none;
  text-shadow: none;
}}
.panel-button:hover {{
  background-color: {panel_active};
}}
.panel-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {panel_focus};
}}
.panel-button-active {{
  background-color: {panel_active};
}}
.task-button {{
  background-color: {task_bg};
  box-shadow: inset 0 0 0 1px {task_border};
}}
.task-button:hover {{
  background-color: {panel_active};
}}
.task-button-active {{
  background-color: {task_active_bg};
  box-shadow: inset 0 0 0 1px {border};
}}
.workspace-capsule {{
  background-color: {active_bg};
  border: none;
  border-radius: 17px;
  box-shadow: inset 0 0 0 1px {border};
}}
.workspace-capsule:hover {{
  background-color: {active_bg};
}}
.panel-text {{
  font-size: 14px;
  font-weight: 400;
  color: {panel_text};
}}
.panel-secondary {{
  color: {panel_secondary};
  font-size: 11px;
}}
.panel-clock-time {{
  font-size: 13px;
  font-weight: 500;
  color: {panel_text};
}}
.panel-clock-date {{
  font-size: 12px;
  font-weight: 400;
  color: {panel_text};
}}
.workspace-name {{
  font-size: 14px;
  font-weight: 600;
  color: {accent};
}}
.panel-icon {{
  color: {panel_text};
  font-size: 16px;
  font-weight: 600;
}}
.underline-active {{
  background-color: {accent};
  min-height: 3px;
  min-width: 16px;
  border-radius: 2px;
}}
.underline-running {{
  background-color: {panel_secondary};
  min-height: 2px;
  min-width: 8px;
  border-radius: 1px;
}}
.ws-marker-pill {{
  background-color: {accent};
  min-height: 6px;
  min-width: 24px;
  border-radius: 3px;
}}
.ws-marker-dot {{
  background-color: {accent};
  min-height: 6px;
  min-width: 6px;
  border-radius: 3px;
}}
.badge {{
  background-color: {badge_bg};
  color: {badge_text};
  border-radius: 9px;
  padding: 0 3px;
  min-width: 16px;
  min-height: 16px;
  font-size: 11px;
  font-weight: 600;
}}
.card {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 18px 20px;
  box-shadow: {shadow};
}}
.card-elevated {{
  background-color: {elevated};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 9px 12px;
}}
.quick-overlay {{
  background-color: {window_bg};
  border: none;
  border-radius: 0;
  padding: 0;
  box-shadow: none;
}}
.quick-card {{
  background-color: {elevated};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 8px 10px;
  box-shadow: none;
}}
.quick-card-placeholder {{
  border-color: {warning_text};
}}
.quick-card-title {{
  font-size: 13px;
  color: {secondary};
}}
.quick-card-primary {{
  font-size: 16px;
  font-weight: 600;
  color: {text};
}}
.quick-card-status {{
  font-size: 12px;
  color: {secondary};
}}
.quick-card-secondary {{
  font-size: 12px;
  color: {secondary};
}}
.quick-card-reason {{
  font-size: 12px;
  color: {warning_text};
}}
.quick-card-action {{
  background-color: transparent;
  color: {accent};
  border: 1px solid {border};
  border-radius: 4px;
  padding: 0 5px;
  min-height: 16px;
  min-width: 0;
  font-size: 11px;
  font-weight: 500;
}}
.quick-card-action:hover {{
  background-color: {active_bg};
}}
.quick-card-action:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.quick-card-action:disabled {{
  color: {secondary};
  opacity: 0.7;
}}
.quick-trigger-placeholder {{
  border: 1px solid {warning_text};
}}
.quick-volume {{
  min-height: 4px;
  padding: 0;
  margin: 0;
}}
.quick-volume trough {{
  min-height: 4px;
  padding: 0;
  border: none;
  background-color: {border};
  border-radius: 2px;
}}
.quick-volume block {{
  min-height: 4px;
  border: none;
  background-color: {border};
  border-radius: 2px;
}}
.quick-volume block.filled {{
  background-color: {accent};
}}
.quick-all-missing {{
  background-color: {window_bg};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 12px;
}}
.editor-rail {{
  background-color: {surface};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 8px;
}}
.playground-canvas {{
  background-color: {window_bg};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 8px;
}}
.playground-output {{
  background-color: {surface};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 6px;
}}
.playground-sim-window {{
  background-color: {elevated};
  border: 1px solid {accent};
  border-radius: 4px;
  padding: 4px 6px;
}}
.playground-sim-taskbar {{
  background-color: {panel_bg};
  border: 1px solid {border};
  border-radius: 4px;
  padding: 2px 6px;
}}
.overlay-title {{
  font-size: 20px;
  font-weight: 600;
  color: {text};
}}
.overlay-title-large {{
  font-size: 24px;
  font-weight: 600;
  color: {text};
}}
.overlay-subtitle {{
  font-size: 14px;
  font-weight: 400;
  color: {secondary};
}}
.overlay-unread {{
  font-size: 13px;
  font-weight: 600;
  color: {accent};
}}
.section-title {{
  font-size: 16px;
  font-weight: 600;
  color: {text};
}}
.row-title {{
  font-size: 14px;
  font-weight: 500;
  color: {text};
}}
.row-meta {{
  font-size: 13px;
  font-weight: 400;
  color: {secondary};
}}
.secondary {{
  color: {secondary};
  font-size: 13px;
}}
.accent {{
  color: {accent};
}}
.separator {{
  background-color: {border};
  min-height: 1px;
}}
.list-row {{
  background-color: {elevated};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 9px 12px;
}}
.list-row:hover {{
  background-color: {active_bg};
}}
.list-row:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.list-row-selected {{
  background-color: {active_bg};
  border-color: {accent};
}}
.list-row:disabled {{
  color: {secondary};
}}
.app-card {{
  background-color: transparent;
  background-image: none;
  color: {text};
  border: 1px solid transparent;
  border-radius: 6px;
  padding: 6px 4px;
  min-width: 72px;
  box-shadow: none;
  text-shadow: none;
}}
.app-card:hover {{
  background-color: {active_bg};
}}
.app-card:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.app-card:disabled {{
  color: {secondary};
}}
.app-label {{
  font-size: 14px;
  font-weight: 400;
  color: {text};
}}
.pin-button {{
  background-color: {elevated};
  background-image: none;
  color: {text};
  border: {dialog_border};
  border-radius: {radius_button};
  padding: 4px 10px;
  font-size: 12px;
  box-shadow: none;
  text-shadow: none;
}}
.pin-button:hover {{
  background-color: {active_bg};
}}
.pin-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.pin-button:disabled {{
  color: {secondary};
}}
.recent-row {{
  background-color: transparent;
  background-image: none;
  color: {text};
  border: 1px solid transparent;
  border-radius: {radius_control};
  padding: 6px 10px;
  box-shadow: none;
  text-shadow: none;
}}
.recent-row:hover {{
  background-color: {active_bg};
}}
.recent-row:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.recent-row:disabled {{
  color: {secondary};
}}
.recent-name {{
  font-size: 15px;
  font-weight: 400;
  color: {text};
}}
.recent-meta {{
  font-size: 13px;
  color: {secondary};
}}
.menu-item {{
  background-color: transparent;
  background-image: none;
  color: {text};
  border: 1px solid transparent;
  border-radius: {radius_button};
  padding: 7px 10px;
  font-size: 14px;
  box-shadow: none;
  text-shadow: none;
}}
.menu-item:hover {{
  background-color: {active_bg};
}}
.menu-item:focus {{
  background-color: {active_bg};
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.menu-item:disabled {{
  color: {secondary};
}}
.menu-item-current {{
  background-color: {active_bg};
  border-color: {border};
}}
.menu-item-current:focus {{
  border-color: {focus};
}}
.menu-item-danger {{
  color: {error_text};
}}
.menu-item-label {{
  font-size: 14px;
  font-weight: 400;
  color: inherit;
}}
.workspace-card {{
  background-color: {elevated};
  background-image: none;
  color: {text};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 12px;
  box-shadow: none;
  text-shadow: none;
}}
.workspace-card:hover {{
  background-color: {elevated};
}}
.workspace-card:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.workspace-card:disabled {{
  color: {secondary};
}}
.workspace-card-selected {{
  border: 2px solid {focus};
}}
.workspace-name {{
  font-size: 17px;
  font-weight: 600;
  color: {text};
}}
.workspace-count {{
  font-size: 14px;
  font-weight: 400;
  color: {secondary};
}}
.workspace-state {{
  font-size: 14px;
  font-weight: 600;
  color: {accent};
}}
.workspace-bar {{
  background-color: {accent};
  min-height: 4px;
  min-width: 80px;
  border-radius: 2px;
}}
.workspace-thumb {{
  border-radius: 5px;
}}
.quick-tile {{
  background-color: {elevated};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 8px 10px;
  min-height: 54px;
}}
.quick-tile-active {{
  background-color: {accent};
  border-color: {accent};
  color: {accent_text};
}}
.quick-tile-active label {{
  color: {accent_text};
}}
.quick-tile-label {{
  font-size: 13px;
  font-weight: 400;
  color: {text};
}}
.notification-unread {{
  background-color: {active_bg};
}}
.nav-button {{
  background-color: {elevated};
  background-image: none;
  color: {text};
  border: {dialog_border};
  border-radius: {radius_button};
  padding: 6px 12px;
  box-shadow: none;
  text-shadow: none;
}}
.nav-button:hover {{
  background-color: {active_bg};
}}
.nav-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.nav-button-current {{
  background-color: {active_bg};
  border-color: {accent};
  color: {accent};
  font-weight: 600;
}}
.action-button {{
  background-color: {accent};
  background-image: none;
  color: {accent_text};
  border: 1px solid {accent};
  border-radius: {radius_button};
  padding: 6px 14px;
  box-shadow: none;
  text-shadow: none;
  font-weight: 600;
}}
.action-button:hover {{
  background-color: {accent};
}}
.action-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.action-button:disabled {{
  background-color: {switch_off_bg};
  color: {secondary};
  border-color: {border};
}}
.plain-button {{
  background-color: {elevated};
  background-image: none;
  color: {text};
  border: {dialog_border};
  border-radius: {radius_button};
  padding: 6px 12px;
  box-shadow: none;
  text-shadow: none;
}}
.plain-button:hover {{
  background-color: {active_bg};
}}
.plain-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.plain-button:disabled {{
  background-color: {switch_off_bg};
  color: {secondary};
  border-color: {border};
}}
.destructive-button {{
  color: {error_text};
}}
.entry {{
  background-color: {elevated};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_control};
  padding: 7px 10px;
  min-height: 20px;
  box-shadow: none;
}}
.entry:focus {{
  border-color: {accent};
  box-shadow: inset 0 0 0 1px {accent};
}}
.warning {{
  background-color: {warning_bg};
  color: {warning_text};
  border-radius: {radius_control};
  padding: 8px 12px;
}}
.error {{
  background-color: {error_bg};
  color: {error_text};
  border-radius: {radius_control};
  padding: 8px 12px;
}}
.success {{
  background-color: {success_bg};
  color: {success_text};
  border-radius: {radius_control};
  padding: 8px 12px;
}}
.info {{
  background-color: {active_bg};
  color: {text};
  border-radius: {radius_control};
  padding: 8px 12px;
}}
.toast {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 10px 14px;
  box-shadow: {shadow};
}}
.toast-text {{
  font-size: 15px;
  font-weight: 400;
  color: {text};
}}
.banner {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-radius: {radius_card};
  padding: 12px 14px;
  box-shadow: {shadow};
}}
.banner-title {{
  font-size: 15px;
  font-weight: 600;
  color: {text};
}}
.scrim {{
  background-color: {scrim};
}}
.caption-bar {{
  background-color: #111827;
  color: #F3F4F6;
  font-size: 11px;
  padding: 4px 8px;
}}
.caption-bar-compact {{
  font-size: 10px;
  padding: 4px 6px;
}}
.progress-dot {{
  color: {accent};
  font-weight: 700;
}}
.unread-dot {{
  background-color: {accent};
  min-width: 8px;
  min-height: 8px;
  border-radius: 4px;
}}
.read-marker {{
  color: {secondary};
  font-size: 11px;
}}
.unread-bar {{
  background-color: {accent};
  min-width: 3px;
  min-height: 18px;
  border-radius: 2px;
}}
.switch-track-off {{
  background-color: {switch_off_bg};
  border: 1px solid {secondary};
  border-radius: 10px;
}}
.switch-track-on {{
  background-color: {accent};
  border-radius: 10px;
}}
.switch-knob {{
  background-color: {text};
  border-radius: 7px;
}}
.switch-knob-on {{
  background-color: {accent_text};
  border-radius: 7px;
}}
.calendar-today {{
  background-color: {accent};
  color: {accent_text};
  border-radius: 16px;
  min-width: 32px;
  min-height: 32px;
  font-size: 14px;
  font-weight: 500;
}}
.calendar-title {{
  font-size: 18px;
  font-weight: 600;
  color: {text};
}}
.calendar-day {{
  font-size: 14px;
  font-weight: 500;
  color: {text};
}}
.calendar-weekday {{
  font-size: 14px;
  font-weight: 500;
  color: {secondary};
}}
.sound-slider-trough {{
  background-color: {secondary};
  border-radius: 2px;
  min-height: 4px;
}}
.sound-slider-fill {{
  background-color: {accent};
  border-radius: 2px;
  min-height: 4px;
}}
.reduced-motion * {{
  transition: none;
  animation: none;
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stylesheet_uses_26h2_palette_for_each_theme() {
        let light = stylesheet(&DisplayPreferences::default());
        assert!(light.contains("font-family: \"Noto Sans CJK SC\""));
        assert!(light.contains("background-color: rgba(239,242,249,0.96);"));
        assert!(light.contains("color: rgb(28,32,39);"));
        assert!(light.contains("border: 1px solid rgb(212,219,230);"));
        assert!(light.contains("background-color: rgb(15,108,189);"));
        assert!(light.contains("box-shadow: inset 0 0 0 2px"));

        let dark = stylesheet(&DisplayPreferences {
            theme: ThemeMode::Dark,
            ..DisplayPreferences::default()
        });
        assert!(dark.contains("background-color: rgba(32,36,49,0.96);"));
        assert!(dark.contains("color: rgb(246,247,250);"));
        assert!(dark.contains("background-color: rgb(120,191,255);"));

        let high_contrast = stylesheet(&DisplayPreferences {
            theme: ThemeMode::HighContrast,
            ..DisplayPreferences::default()
        });
        assert!(high_contrast.contains(".desktop-solid"));
        assert!(high_contrast.contains("color: rgb(255,255,255);"));
        assert!(high_contrast.contains("border: 2px solid rgb(255,255,255);"));
        assert!(high_contrast.contains("box-shadow: inset 0 0 0 3px"));
        assert!(high_contrast.contains("box-shadow: none;"));
    }

    #[test]
    fn stylesheet_opaque_surfaces_for_reduced_transparency_and_no_blur() {
        for display in [
            DisplayPreferences {
                reduce_transparency: true,
                ..DisplayPreferences::default()
            },
            DisplayPreferences {
                blur_available: false,
                ..DisplayPreferences::default()
            },
        ] {
            let css = stylesheet(&display);
            assert!(css.contains("background-color: rgb(239,242,249);"));
            assert!(!css.contains("rgba(239,242,249,0.96)"));
        }
    }
}
