use luwe_shell_core::contrast::{self, Rgb, ThemePalette};
use luwe_shell_core::model::{DisplayPreferences, ThemeMode};

pub fn rgb_css(color: Rgb) -> String {
    format!("rgb({},{},{})", color.r, color.g, color.b)
}

pub fn rgba_css(color: Rgb, alpha: f64) -> String {
    format!("rgba({},{},{},{:.2})", color.r, color.g, color.b, alpha)
}

/// Builds the stylesheet for the current palette and display preferences.
/// Every foreground/background pair comes from the contrast-tested palette.
pub fn stylesheet(display: &DisplayPreferences) -> String {
    let palette: ThemePalette = contrast::palette(display.theme);
    let surface = if display.reduce_transparency
        || !display.blur_available
        || display.theme == ThemeMode::HighContrast
    {
        rgb_css(palette.surface_bg)
    } else {
        rgba_css(palette.surface_bg, palette.surface_alpha)
    };
    let wallpaper = match display.theme {
        ThemeMode::Light => {
            "linear-gradient(135deg, #D7E4F6 0%, #F1E7DA 52%, #E4DDF4 100%)".to_string()
        }
        ThemeMode::Dark => {
            "linear-gradient(135deg, #15202D 0%, #1D2836 52%, #2A2438 100%)".to_string()
        }
        ThemeMode::HighContrast => "none".to_string(),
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
    let panel_icon = rgb_css(palette.panel_icon);
    let window_bg = rgb_css(palette.window_bg);
    let dialog_border = if display.theme == ThemeMode::HighContrast {
        format!("2px solid {border}")
    } else {
        format!("1px solid {border}")
    };
    let focus_width = if display.theme == ThemeMode::HighContrast {
        "3px"
    } else {
        "2px"
    };

    format!(
        r#"
window {{
  background-color: {window_bg};
  color: {text};
  font-family: "Noto Sans CJK SC", "Noto Sans", "DejaVu Sans", sans-serif;
  font-size: 13px;
}}
.shell-root {{
  background-color: {window_bg};
  color: {text};
}}
.desktop-bg {{
  background-image: {wallpaper};
  background-color: {window_bg};
}}
.desktop-solid {{
  background-image: none;
  background-color: {window_bg};
}}
.desktop-icon {{
  background-color: {surface};
  color: {text};
  border: 1px solid {border};
  border-radius: 10px;
  padding: 8px 10px;
  min-width: 92px;
}}
.desktop-icon:hover {{
  background-color: {active_bg};
}}
.desktop-icon:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
}}
.desktop-icon:disabled {{
  color: {secondary};
  border-color: {border};
}}
.panel {{
  background-color: {panel_bg};
  color: {panel_text};
}}
.panel-bottom {{
  border-top: 1px solid {border};
}}
.panel-top {{
  border-bottom: 1px solid {border};
}}
.panel-left {{
  border-right: 1px solid {border};
}}
.panel-right {{
  border-left: 1px solid {border};
}}
.panel-button {{
  background-color: transparent;
  background-image: none;
  color: {panel_text};
  border: 1px solid transparent;
  border-radius: 8px;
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
  border-color: {panel_focus};
}}
.panel-button-active {{
  background-color: {panel_active};
}}
.panel-secondary {{
  color: {panel_secondary};
  font-size: 11px;
}}
.panel-icon {{
  color: {panel_icon};
  font-size: 16px;
  font-weight: 700;
}}
.underline-active {{
  background-color: {panel_focus};
  min-height: 3px;
  min-width: 16px;
  border-radius: 2px;
}}
.underline-running {{
  background-color: {panel_icon};
  min-height: 2px;
  min-width: 8px;
  border-radius: 1px;
}}
.badge {{
  background-color: {badge_bg};
  color: {badge_text};
  border-radius: 8px;
  padding: 0px 4px;
  min-width: 14px;
  font-size: 10px;
  font-weight: 700;
}}
.card {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-radius: 12px;
  padding: 14px;
}}
.card-elevated {{
  background-color: {elevated};
  color: {text};
  border: 1px solid {border};
  border-radius: 10px;
  padding: 10px;
}}
.overlay-title {{
  font-size: 18px;
  font-weight: 700;
  color: {text};
}}
.section-title {{
  font-size: 14px;
  font-weight: 700;
  color: {text};
}}
.secondary {{
  color: {secondary};
}}
.accent {{
  color: {accent};
}}
.separator {{
  background-color: {border};
  min-height: 1px;
}}
.list-row {{
  background-color: transparent;
  color: {text};
  border: 1px solid transparent;
  border-radius: 8px;
  padding: 8px 10px;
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
}}
.list-row:disabled {{
  color: {secondary};
}}
.app-card {{
  background-color: {elevated};
  color: {text};
  border: 1px solid {border};
  border-radius: 10px;
  padding: 10px;
  min-width: 120px;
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
.nav-button {{
  background-color: transparent;
  background-image: none;
  color: {text};
  border: 1px solid {border};
  border-radius: 8px;
  padding: 6px 10px;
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
}}
.action-button {{
  background-color: {accent};
  background-image: none;
  color: {accent_text};
  border: 1px solid {accent};
  border-radius: 8px;
  padding: 7px 14px;
  box-shadow: none;
  text-shadow: none;
  font-weight: 600;
}}
.action-button:focus {{
  box-shadow: inset 0 0 0 {focus_width} {focus};
  border-color: {focus};
}}
.action-button:disabled {{
  background-color: {elevated};
  color: {secondary};
  border-color: {border};
}}
.plain-button {{
  background-color: {elevated};
  background-image: none;
  color: {text};
  border: 1px solid {border};
  border-radius: 8px;
  padding: 7px 12px;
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
  background-color: {elevated};
  color: {secondary};
  border-color: {border};
}}
.entry {{
  background-color: {elevated};
  color: {text};
  border: 1px solid {border};
  border-radius: 8px;
  padding: 8px 10px;
  min-height: 20px;
}}
.entry:focus {{
  border-color: {focus};
  box-shadow: inset 0 0 0 {focus_width} {focus};
}}
.warning {{
  background-color: {warning_bg};
  color: {warning_text};
  border-radius: 8px;
  padding: 8px 10px;
}}
.error {{
  background-color: {error_bg};
  color: {error_text};
  border-radius: 8px;
  padding: 8px 10px;
}}
.success {{
  background-color: {success_bg};
  color: {success_text};
  border-radius: 8px;
  padding: 8px 10px;
}}
.info {{
  background-color: {active_bg};
  color: {text};
  border-radius: 8px;
  padding: 8px 10px;
}}
.toast {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-radius: 10px;
  padding: 8px 14px;
  box-shadow: 0 2px 8px rgba(0,0,0,0.25);
}}
.banner {{
  background-color: {surface};
  color: {text};
  border: {dialog_border};
  border-left: 4px solid {accent};
  border-radius: 10px;
  padding: 10px 12px;
  box-shadow: 0 2px 8px rgba(0,0,0,0.25);
}}
.scrim {{
  background-color: rgba(0,0,0,0.35);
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
    fn stylesheet_uses_contrast_palette_for_each_theme() {
        let light = stylesheet(&DisplayPreferences::default());
        assert!(light.contains("font-family: \"Noto Sans CJK SC\""));
        assert!(light.contains("linear-gradient(135deg, #D7E4F6"));
        assert!(light.contains("background-color: rgba(255,255,255,0.94);"));
        assert!(light.contains("border: 1px solid rgb(138,147,163);"));
        assert!(light.contains("box-shadow: inset 0 0 0 2px"));

        let dark = stylesheet(&DisplayPreferences {
            theme: ThemeMode::Dark,
            ..DisplayPreferences::default()
        });
        assert!(dark.contains("linear-gradient(135deg, #15202D"));
        assert!(dark.contains("color: rgb(246,247,250);"));
        assert!(dark.contains("rgba(38,42,52,0.94)"));

        let high_contrast = stylesheet(&DisplayPreferences {
            theme: ThemeMode::HighContrast,
            ..DisplayPreferences::default()
        });
        assert!(high_contrast.contains(".desktop-bg {\n  background-image: none;"));
        assert!(high_contrast.contains("color: rgb(255,255,255);"));
        assert!(high_contrast.contains("border: 2px solid rgb(255,255,255);"));
        assert!(high_contrast.contains("box-shadow: inset 0 0 0 3px"));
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
            assert!(css.contains("background-color: rgb(255,255,255);"));
            assert!(!css.contains("rgba(255,255,255,0.94)"));
        }
    }
}
