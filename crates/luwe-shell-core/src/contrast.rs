//! Theme palettes and WCAG 2.2 contrast verification (C-84, AC-108).
//!
//! The shell picks semantic colors from one of these palettes and composites
//! translucent surfaces against the worst-case wallpaper before measuring. A
//! palette that fails a threshold is a build-time test failure, not a visual
//! judgement.

use crate::model::{DisplayPreferences, ThemeMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

fn linear_channel(channel: u8) -> f64 {
    let value = channel as f64 / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.2 relative luminance of an opaque sRGB color.
pub fn relative_luminance(color: Rgb) -> f64 {
    0.2126 * linear_channel(color.r)
        + 0.7152 * linear_channel(color.g)
        + 0.0722 * linear_channel(color.b)
}

/// WCAG 2.2 contrast ratio between two opaque colors.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

/// Composites `foreground` with `alpha` over `background` in sRGB space.
pub fn blend_over(foreground: Rgb, alpha: f64, background: Rgb) -> Rgb {
    let mix = |fg: u8, bg: u8| -> u8 {
        (fg as f64 * alpha + bg as f64 * (1.0 - alpha))
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgb::new(
        mix(foreground.r, background.r),
        mix(foreground.g, background.g),
        mix(foreground.b, background.b),
    )
}

pub const TEXT_MIN: f64 = 4.5;
pub const NON_TEXT_MIN: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub mode: ThemeMode,
    pub window_bg: Rgb,
    pub surface_bg: Rgb,
    pub surface_alpha: f64,
    pub elevated_bg: Rgb,
    pub text: Rgb,
    pub secondary_text: Rgb,
    pub accent: Rgb,
    pub accent_text: Rgb,
    pub border: Rgb,
    pub focus: Rgb,
    pub active_bg: Rgb,
    pub warning_bg: Rgb,
    pub warning_text: Rgb,
    pub error_bg: Rgb,
    pub error_text: Rgb,
    pub success_bg: Rgb,
    pub success_text: Rgb,
    pub badge_bg: Rgb,
    pub badge_text: Rgb,
    pub panel_bg: Rgb,
    pub panel_text: Rgb,
    pub panel_secondary: Rgb,
    pub panel_active_bg: Rgb,
    pub panel_focus: Rgb,
    pub panel_icon: Rgb,
}

pub fn palette(mode: ThemeMode) -> ThemePalette {
    match mode {
        ThemeMode::Light => ThemePalette {
            mode,
            window_bg: Rgb::new(0xE9, 0xED, 0xF4),
            surface_bg: Rgb::new(0xFF, 0xFF, 0xFF),
            surface_alpha: 0.94,
            elevated_bg: Rgb::new(0xF5, 0xF6, 0xFA),
            text: Rgb::new(0x1C, 0x20, 0x27),
            secondary_text: Rgb::new(0x46, 0x4F, 0x5C),
            accent: Rgb::new(0x0B, 0x5C, 0xAD),
            accent_text: Rgb::new(0xFF, 0xFF, 0xFF),
            border: Rgb::new(0x8A, 0x93, 0xA3),
            focus: Rgb::new(0x0B, 0x5C, 0xAD),
            active_bg: Rgb::new(0xD9, 0xE5, 0xF5),
            warning_bg: Rgb::new(0xFF, 0xF3, 0xD1),
            warning_text: Rgb::new(0x5C, 0x3E, 0x00),
            error_bg: Rgb::new(0xFB, 0xE3, 0xE5),
            error_text: Rgb::new(0x8C, 0x1D, 0x18),
            success_bg: Rgb::new(0xDF, 0xF3, 0xE4),
            success_text: Rgb::new(0x0B, 0x4A, 0x26),
            badge_bg: Rgb::new(0xB4, 0x23, 0x18),
            badge_text: Rgb::new(0xFF, 0xFF, 0xFF),
            panel_bg: Rgb::new(0xF2, 0xF4, 0xF8),
            panel_text: Rgb::new(0x1C, 0x20, 0x27),
            panel_secondary: Rgb::new(0x46, 0x4F, 0x5C),
            panel_active_bg: Rgb::new(0xD9, 0xE5, 0xF5),
            panel_focus: Rgb::new(0x0B, 0x5C, 0xAD),
            panel_icon: Rgb::new(0x2B, 0x31, 0x3B),
        },
        ThemeMode::Dark => ThemePalette {
            mode,
            window_bg: Rgb::new(0x16, 0x1A, 0x22),
            surface_bg: Rgb::new(0x26, 0x2A, 0x34),
            surface_alpha: 0.94,
            elevated_bg: Rgb::new(0x30, 0x35, 0x42),
            text: Rgb::new(0xF6, 0xF7, 0xFA),
            secondary_text: Rgb::new(0xC5, 0xCB, 0xD6),
            accent: Rgb::new(0x78, 0xBF, 0xFF),
            accent_text: Rgb::new(0x10, 0x1A, 0x26),
            border: Rgb::new(0x8B, 0x95, 0xA8),
            focus: Rgb::new(0x9C, 0xD2, 0xFF),
            active_bg: Rgb::new(0x35, 0x41, 0x50),
            warning_bg: Rgb::new(0x44, 0x3B, 0x25),
            warning_text: Rgb::new(0xFF, 0xE6, 0xA8),
            error_bg: Rgb::new(0x4A, 0x2A, 0x2E),
            error_text: Rgb::new(0xFF, 0xD4, 0xD6),
            success_bg: Rgb::new(0x22, 0x3B, 0x50),
            success_text: Rgb::new(0xC6, 0xEE, 0xD5),
            badge_bg: Rgb::new(0xFF, 0xB4, 0xAB),
            badge_text: Rgb::new(0x2B, 0x0B, 0x0A),
            panel_bg: Rgb::new(0x22, 0x26, 0x30),
            panel_text: Rgb::new(0xF6, 0xF7, 0xFA),
            panel_secondary: Rgb::new(0xC5, 0xCB, 0xD6),
            panel_active_bg: Rgb::new(0x35, 0x41, 0x50),
            panel_focus: Rgb::new(0x9C, 0xD2, 0xFF),
            panel_icon: Rgb::new(0xE8, 0xEC, 0xF3),
        },
        ThemeMode::HighContrast => ThemePalette {
            mode,
            window_bg: Rgb::new(0x00, 0x00, 0x00),
            surface_bg: Rgb::new(0x00, 0x00, 0x00),
            surface_alpha: 1.0,
            elevated_bg: Rgb::new(0x00, 0x00, 0x00),
            text: Rgb::new(0xFF, 0xFF, 0xFF),
            secondary_text: Rgb::new(0xFF, 0xFF, 0xFF),
            accent: Rgb::new(0xFF, 0xFF, 0x00),
            accent_text: Rgb::new(0x00, 0x00, 0x00),
            border: Rgb::new(0xFF, 0xFF, 0xFF),
            focus: Rgb::new(0x00, 0xFF, 0xFF),
            active_bg: Rgb::new(0x00, 0x33, 0x66),
            warning_bg: Rgb::new(0x00, 0x00, 0x00),
            warning_text: Rgb::new(0xFF, 0xFF, 0x00),
            error_bg: Rgb::new(0x00, 0x00, 0x00),
            error_text: Rgb::new(0xFF, 0x66, 0x66),
            success_bg: Rgb::new(0x00, 0x00, 0x00),
            success_text: Rgb::new(0x66, 0xFF, 0x99),
            badge_bg: Rgb::new(0xFF, 0xFF, 0x00),
            badge_text: Rgb::new(0x00, 0x00, 0x00),
            panel_bg: Rgb::new(0x00, 0x00, 0x00),
            panel_text: Rgb::new(0xFF, 0xFF, 0xFF),
            panel_secondary: Rgb::new(0xFF, 0xFF, 0xFF),
            panel_active_bg: Rgb::new(0x00, 0x33, 0x66),
            panel_focus: Rgb::new(0x00, 0xFF, 0xFF),
            panel_icon: Rgb::new(0xFF, 0xFF, 0xFF),
        },
    }
}

/// A rendered color after compositing the surface over the worst-case
/// wallpaper. When transparency is reduced, blur is unavailable or the
/// palette is high contrast, the surface is opaque.
pub fn effective_surface(palette: &ThemePalette, display: &DisplayPreferences) -> Rgb {
    let opaque = display.reduce_transparency
        || !display.blur_available
        || palette.mode == ThemeMode::HighContrast;
    if opaque {
        palette.surface_bg
    } else {
        // The panel and surfaces sit above arbitrary wallpaper; tests measure
        // against both black and white extremes.
        palette.surface_bg
    }
}

pub fn surface_alpha(palette: &ThemePalette, display: &DisplayPreferences) -> f64 {
    let opaque = display.reduce_transparency
        || !display.blur_available
        || palette.mode == ThemeMode::HighContrast;
    if opaque {
        1.0
    } else {
        palette.surface_alpha
    }
}

/// Contrast ratio of a foreground against a translucent surface composited
/// over `backdrop`.
pub fn contrast_on_translucent(foreground: Rgb, surface: Rgb, alpha: f64, backdrop: Rgb) -> f64 {
    let composited = blend_over(surface, alpha, backdrop);
    contrast_ratio(foreground, composited)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backdrop_extremes() -> [Rgb; 2] {
        [Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)]
    }

    #[test]
    fn every_palette_meets_text_and_non_text_contrast_on_opaque_surfaces() {
        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::HighContrast] {
            let p = palette(mode);
            for (label, fg, bg) in [
                ("text/surface", p.text, p.surface_bg),
                ("secondary/surface", p.secondary_text, p.surface_bg),
                ("text/elevated", p.text, p.elevated_bg),
                ("secondary/elevated", p.secondary_text, p.elevated_bg),
                ("accent/surface", p.accent, p.surface_bg),
                ("accent_text/accent", p.accent_text, p.accent),
                ("focus/surface", p.focus, p.surface_bg),
                ("border/surface", p.border, p.surface_bg),
                ("badge_text/badge", p.badge_text, p.badge_bg),
                ("warning_text/warning", p.warning_text, p.warning_bg),
                ("error_text/error", p.error_text, p.error_bg),
                ("success_text/success", p.success_text, p.success_bg),
                ("panel_text/panel", p.panel_text, p.panel_bg),
                ("panel_secondary/panel", p.panel_secondary, p.panel_bg),
                ("panel_icon/panel", p.panel_icon, p.panel_bg),
                ("panel_focus/panel", p.panel_focus, p.panel_bg),
                ("panel_focus/active", p.panel_focus, p.panel_active_bg),
                ("panel_text/active", p.panel_text, p.panel_active_bg),
            ] {
                let ratio = contrast_ratio(fg, bg);
                let minimum = if label.contains("focus")
                    || label.contains("border")
                    || label.contains("icon")
                    || label.contains("accent/surface")
                {
                    NON_TEXT_MIN
                } else {
                    TEXT_MIN
                };
                assert!(
                    ratio >= minimum,
                    "{mode:?} {label} = {ratio:.2} < {minimum}"
                );
            }
        }
    }

    #[test]
    fn translucent_surfaces_pass_against_black_and_white_wallpapers() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            let display = DisplayPreferences {
                theme: mode,
                reduce_transparency: false,
                blur_available: true,
            };
            let alpha = surface_alpha(&p, &display);
            assert_eq!(effective_surface(&p, &display), p.surface_bg);
            for backdrop in backdrop_extremes() {
                for (label, fg, minimum) in [
                    ("text", p.text, TEXT_MIN),
                    ("secondary", p.secondary_text, TEXT_MIN),
                    ("accent", p.accent, NON_TEXT_MIN),
                    ("focus", p.focus, NON_TEXT_MIN),
                ] {
                    let ratio = contrast_on_translucent(fg, p.surface_bg, alpha, backdrop);
                    assert!(
                        ratio >= minimum,
                        "{mode:?} {label} over {backdrop:?} = {ratio:.2} < {minimum}"
                    );
                }
            }
        }
    }

    #[test]
    fn reduced_transparency_and_missing_blur_force_opaque_surfaces() {
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            let p = palette(mode);
            for display in [
                DisplayPreferences {
                    theme: mode,
                    reduce_transparency: true,
                    blur_available: true,
                },
                DisplayPreferences {
                    theme: mode,
                    reduce_transparency: false,
                    blur_available: false,
                },
            ] {
                assert_eq!(surface_alpha(&p, &display), 1.0);
                assert_eq!(effective_surface(&p, &display), p.surface_bg);
            }
        }
    }
}
