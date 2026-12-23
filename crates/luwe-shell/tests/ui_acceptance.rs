use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::prelude::*;
use luwe_shell::config::Scenario;

static GUI_LOCK: Mutex<()> = Mutex::new(());
static GTK_INIT: Once = Once::new();

const REPRESENTATIVE_SCENARIOS: [&str; 22] = [
    "ready",
    "dark",
    "high-contrast",
    "loading",
    "error",
    "empty",
    "partial",
    "recovery",
    "taskbar-overflow",
    "taskbar-shared",
    "launcher-home",
    "launcher-search",
    "launcher-all-apps",
    "workspaces",
    "window-switcher",
    "notifications",
    "notification-privacy",
    "banner-and-toast",
    "quick-settings",
    "panel-settings",
    "panel-settings-partial",
    "desktop-menu",
];

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_luwe-shell")
}

fn run(args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .env_remove("LUWE_SHELL_HEAD_SHA")
        .output()
        .expect("run luwe-shell binary")
}

fn display_available() -> bool {
    if std::env::var_os("DISPLAY").is_some() {
        return true;
    }
    if std::env::var_os("LUWE_SHELL_REQUIRE_DISPLAY").is_some() {
        panic!("a display is required for the luwe-shell rendering acceptance test");
    }
    eprintln!(
        "skipping luwe-shell rendering acceptance test: no DISPLAY (set LUWE_SHELL_REQUIRE_DISPLAY=1 to require one)"
    );
    false
}

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    std::env::temp_dir().join(format!("luwe-shell-{label}-{}-{nanos}", std::process::id()))
}

fn png_dimensions(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).expect("read rendered PNG");
    assert!(bytes.len() > 24, "PNG file is too small");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR", "PNG IHDR chunk");
    let width = u32::from_be_bytes(bytes[16..20].try_into().expect("width bytes"));
    let height = u32::from_be_bytes(bytes[20..24].try_into().expect("height bytes"));
    (width, height)
}

struct RgbImage {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 3]>,
}

impl RgbImage {
    fn count_exact_in_region(
        &self,
        region: (usize, usize, usize, usize),
        expected: [u8; 3],
    ) -> usize {
        let (x, y, width, height) = region;
        let mut count = 0;
        for row in y..(y + height).min(self.height) {
            for column in x..(x + width).min(self.width) {
                if self.pixels[row * self.width + column] == expected {
                    count += 1;
                }
            }
        }
        count
    }

    fn count_close_in_region(
        &self,
        region: (usize, usize, usize, usize),
        expected: [u8; 3],
        max_distance: u32,
    ) -> usize {
        let (x, y, width, height) = region;
        let mut count = 0;
        for row in y..(y + height).min(self.height) {
            for column in x..(x + width).min(self.width) {
                let pixel = self.pixels[row * self.width + column];
                let distance = (0..3)
                    .map(|channel| {
                        (i32::from(pixel[channel]) - i32::from(expected[channel])).unsigned_abs()
                    })
                    .sum::<u32>();
                if distance <= max_distance {
                    count += 1;
                }
            }
        }
        count
    }

    fn count_light_accent_ink_in_region(&self, region: (usize, usize, usize, usize)) -> usize {
        let (x, y, width, height) = region;
        let mut count = 0;
        for row in y..(y + height).min(self.height) {
            for column in x..(x + width).min(self.width) {
                let [red, green, blue] = self.pixels[row * self.width + column];
                let luma =
                    (2126 * u32::from(red) + 7152 * u32::from(green) + 722 * u32::from(blue))
                        / 10_000;
                if i32::from(blue) > i32::from(red) + 40 && blue > 120 && luma < 140 {
                    count += 1;
                }
            }
        }
        count
    }
}

fn load_rgb(path: &Path) -> RgbImage {
    GTK_INIT.call_once(|| {
        gtk4::init().expect("GTK display is required to decode rendered PNGs");
    });
    let texture = gtk4::gdk::Texture::from_filename(path)
        .unwrap_or_else(|error| panic!("decode {}: {error}", path.display()));
    let width = texture.width() as usize;
    let height = texture.height() as usize;
    let stride = width * 4;
    let mut data = vec![0u8; stride * height];
    texture.download(&mut data, stride);
    let pixels = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| [pixel[2], pixel[1], pixel[0]])
        .collect();
    RgbImage {
        width,
        height,
        pixels,
    }
}

// Fixed 26H2 values from tsic/lume-design interaction-basis.md.
const LIGHT_TEXT: [u8; 3] = [0x1C, 0x20, 0x27];
const LIGHT_ELEVATED: [u8; 3] = [0xFF, 0xFF, 0xFF];
const LIGHT_ACTIVE: [u8; 3] = [0xE6, 0xF1, 0xFC];
const LIGHT_ACCENT: [u8; 3] = [0x0F, 0x6C, 0xBD];
const LIGHT_BORDER: [u8; 3] = [0xD4, 0xDB, 0xE6];

fn launcher_search_target_failure(image: &RgbImage) -> Result<(), String> {
    if (image.width, image.height) != (1280, 800) {
        return Err(format!(
            "launcher target expects 1280x800, got {}x{}",
            image.width, image.height
        ));
    }
    let search_entry = image.count_exact_in_region((336, 330, 610, 38), LIGHT_ELEVATED);
    if search_entry < 10_000 {
        return Err(format!(
            "launcher search entry is missing its elevated surface: {search_entry} white pixels"
        ));
    }
    let header_text = image.count_close_in_region((334, 386, 200, 32), LIGHT_TEXT, 120);
    if header_text < 10 {
        return Err(format!(
            "launcher result heading is missing frozen body text {LIGHT_TEXT:?}: {header_text} ink pixels"
        ));
    }
    let header_accent = image.count_light_accent_ink_in_region((334, 386, 200, 32));
    if header_accent > 0 {
        return Err(format!(
            "launcher result heading took the accent role: {header_accent} accent ink pixels"
        ));
    }
    let result_white = image.count_exact_in_region((334, 425, 200, 120), LIGHT_ELEVATED);
    if result_white < 500 {
        return Err(format!(
            "launcher search result card is missing its elevated surface: {result_white} white pixels"
        ));
    }
    let result_border = image.count_exact_in_region((334, 425, 200, 120), LIGHT_BORDER);
    if result_border < 100 {
        return Err(format!(
            "launcher search result card is missing its border: {result_border} border pixels"
        ));
    }
    Ok(())
}

fn desktop_menu_target_failure(image: &RgbImage) -> Result<(), String> {
    if (image.width, image.height) != (1280, 800) {
        return Err(format!(
            "desktop menu target expects 1280x800, got {}x{}",
            image.width, image.height
        ));
    }
    let title_text = image.count_close_in_region((30, 54, 160, 44), LIGHT_TEXT, 120);
    if title_text < 10 {
        return Err(format!(
            "desktop menu title is missing frozen body text {LIGHT_TEXT:?}: {title_text} ink pixels"
        ));
    }
    let title_accent = image.count_light_accent_ink_in_region((30, 54, 160, 44));
    if title_accent > 0 {
        return Err(format!(
            "desktop menu title took the accent role: {title_accent} accent ink pixels"
        ));
    }
    let active = image.count_exact_in_region((18, 278, 292, 44), LIGHT_ACTIVE);
    if active < 5_000 {
        return Err(format!(
            "desktop menu active row is missing its active surface: {active} active pixels"
        ));
    }
    let accent = image.count_light_accent_ink_in_region((18, 278, 292, 44));
    if accent < 5 {
        return Err(format!(
            "desktop menu active row is missing its frozen accent ink {LIGHT_ACCENT:?}: {accent} accent pixels"
        ));
    }
    let border = image.count_exact_in_region((18, 278, 292, 44), LIGHT_BORDER);
    if border < 200 {
        return Err(format!(
            "desktop menu row is missing its border: {border} border pixels"
        ));
    }
    let row_text = image.count_close_in_region((18, 278, 292, 44), LIGHT_TEXT, 120);
    if row_text < 10 {
        return Err(format!(
            "desktop menu active row is missing frozen body text {LIGHT_TEXT:?}: {row_text} ink pixels"
        ));
    }
    Ok(())
}

#[test]
fn self_check_entry_point_reports_every_scenario() {
    let output = run(&["--self-check"]);
    assert!(
        output.status.success(),
        "self-check failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "self-check: 44 scenarios ok"
    );
}

#[test]
fn list_scenarios_entry_point_is_complete_and_rejects_unknown_names() {
    let output = run(&["--list-scenarios"]);
    assert!(
        output.status.success(),
        "list-scenarios failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let names: Vec<&str> = stdout.lines().collect();
    assert_eq!(names.len(), Scenario::ALL.len());
    let unique: HashSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len());
    for required in [
        "ready",
        "loading",
        "error",
        "launcher-home",
        "workspaces",
        "notifications",
        "quick-settings",
        "desktop-menu",
        "panel-settings",
    ] {
        assert!(names.contains(&required), "missing scenario: {required}");
    }
    for name in &names {
        assert_eq!(Scenario::parse(name).map(Scenario::name), Some(*name));
    }

    let invalid = run(&["--scenario", "definitely-not-a-scenario"]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("unknown scenario"));
}

#[test]
fn representative_scenarios_render_screenshots_at_default_geometry() {
    if !display_available() {
        return;
    }
    let _guard = GUI_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let selected: Vec<String> = if std::env::var_os("LUWE_SHELL_FULL_SCENARIOS").is_some() {
        Scenario::ALL
            .iter()
            .map(|scenario| scenario.name().to_string())
            .collect()
    } else {
        REPRESENTATIVE_SCENARIOS
            .iter()
            .map(|name| (*name).to_string())
            .collect()
    };

    for name in selected {
        let scenario = Scenario::parse(&name).expect("known scenario name");
        let dir = temp_dir(&format!("shots-{name}"));
        let dir_arg = dir.to_string_lossy().to_string();
        let output = run(&[
            "--scenario",
            &name,
            "--screenshot-dir",
            &dir_arg,
            "--head-sha",
            "0123456789abcdef0123456789abcdef01234567",
        ]);
        assert!(
            output.status.success(),
            "{name} failed to render: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("screenshot:"),
            "{name} did not report a screenshot"
        );
        let png = dir.join(format!("{name}.png"));
        let (width, height) = png_dimensions(&png);
        let (expected_width, expected_height) = scenario.default_size();
        assert_eq!(
            (width, height),
            (expected_width as u32, expected_height as u32),
            "{name} rendered at the wrong geometry"
        );
        let size = std::fs::metadata(&png).expect("screenshot metadata").len();
        assert!(size > 2_000, "{name} screenshot looks empty ({size} bytes)");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn scripted_interactions_change_the_rendered_candidate() {
    if !display_available() {
        return;
    }
    let _guard = GUI_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let baseline_dir = temp_dir("script-baseline");
    let launcher_dir = temp_dir("script-launcher");
    let menu_dir = temp_dir("script-menu");

    let baseline = run(&[
        "--scenario",
        "ready",
        "--screenshot-dir",
        &baseline_dir.to_string_lossy(),
        "--head-sha",
        "acceptance-head",
    ]);
    assert!(
        baseline.status.success(),
        "baseline render failed: {}",
        String::from_utf8_lossy(&baseline.stderr)
    );

    let launcher = run(&[
        "--scenario",
        "ready",
        "--script",
        "open-launcher,search:终端",
        "--screenshot-dir",
        &launcher_dir.to_string_lossy(),
        "--head-sha",
        "acceptance-head",
    ]);
    assert!(
        launcher.status.success(),
        "scripted launcher interaction failed: {}",
        String::from_utf8_lossy(&launcher.stderr)
    );

    let menu = run(&[
        "--scenario",
        "ready",
        "--script",
        "click:desktop-menu",
        "--screenshot-dir",
        &menu_dir.to_string_lossy(),
        "--head-sha",
        "acceptance-head",
    ]);
    assert!(
        menu.status.success(),
        "scripted desktop menu click failed: {}",
        String::from_utf8_lossy(&menu.stderr)
    );

    let baseline_png = std::fs::read(baseline_dir.join("ready.png")).expect("baseline screenshot");
    let launcher_png = std::fs::read(launcher_dir.join("ready.png")).expect("launcher screenshot");
    let menu_png = std::fs::read(menu_dir.join("ready.png")).expect("menu screenshot");
    assert_ne!(
        baseline_png, launcher_png,
        "launcher search script must change the rendered candidate"
    );
    assert_ne!(
        baseline_png, menu_png,
        "desktop menu click script must change the rendered candidate"
    );
    assert_ne!(
        launcher_png, menu_png,
        "distinct interactions must render distinct surfaces"
    );

    let baseline_image = load_rgb(&baseline_dir.join("ready.png"));
    let launcher_image = load_rgb(&launcher_dir.join("ready.png"));
    let menu_image = load_rgb(&menu_dir.join("ready.png"));
    launcher_search_target_failure(&launcher_image)
        .unwrap_or_else(|error| panic!("launcher search target failed: {error}"));
    desktop_menu_target_failure(&menu_image)
        .unwrap_or_else(|error| panic!("desktop menu target failed: {error}"));

    let baseline_launcher = launcher_search_target_failure(&baseline_image)
        .expect_err("baseline must not satisfy the launcher search target");
    let menu_for_launcher = launcher_search_target_failure(&menu_image)
        .expect_err("desktop menu must not satisfy the launcher search target");
    let baseline_menu = desktop_menu_target_failure(&baseline_image)
        .expect_err("baseline must not satisfy the desktop menu target");
    let launcher_for_menu = desktop_menu_target_failure(&launcher_image)
        .expect_err("launcher must not satisfy the desktop menu target");
    eprintln!(
        "wrong-target counterexamples: baseline/launcher={baseline_launcher}; menu/launcher={menu_for_launcher}; baseline/menu={baseline_menu}; launcher/menu={launcher_for_menu}"
    );

    let _ = std::fs::remove_dir_all(&baseline_dir);
    let _ = std::fs::remove_dir_all(&launcher_dir);
    let _ = std::fs::remove_dir_all(&menu_dir);
}

#[test]
fn pure_panel_geometry_helpers_match_frozen_thickness_and_preview_scale() {
    use luwe_shell_core::model::{PanelEdge, PanelThickness, Rect, Size};
    use luwe_shell_core::panel::{panel_rect, preview_strip_rect, thickness_px};

    assert_eq!(thickness_px(PanelThickness::Thin), 44.0);
    assert_eq!(thickness_px(PanelThickness::Standard), 48.0);
    assert_eq!(thickness_px(PanelThickness::Wide), 64.0);

    let output = Size::new(1280.0, 800.0);
    for (edge, thickness, expected) in [
        (
            PanelEdge::Bottom,
            PanelThickness::Thin,
            Rect::new(0.0, 756.0, 1280.0, 44.0),
        ),
        (
            PanelEdge::Bottom,
            PanelThickness::Standard,
            Rect::new(0.0, 752.0, 1280.0, 48.0),
        ),
        (
            PanelEdge::Bottom,
            PanelThickness::Wide,
            Rect::new(0.0, 736.0, 1280.0, 64.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Thin,
            Rect::new(0.0, 0.0, 1280.0, 44.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Standard,
            Rect::new(0.0, 0.0, 1280.0, 48.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Wide,
            Rect::new(0.0, 0.0, 1280.0, 64.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Thin,
            Rect::new(0.0, 0.0, 44.0, 800.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Standard,
            Rect::new(0.0, 0.0, 48.0, 800.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Wide,
            Rect::new(0.0, 0.0, 64.0, 800.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Thin,
            Rect::new(1236.0, 0.0, 44.0, 800.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Standard,
            Rect::new(1232.0, 0.0, 48.0, 800.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Wide,
            Rect::new(1216.0, 0.0, 64.0, 800.0),
        ),
    ] {
        assert_eq!(
            panel_rect(output, edge, thickness_px(thickness)),
            expected,
            "panel_rect {edge:?}/{thickness:?}"
        );
    }

    let preview = Size::new(320.0, 200.0);
    for (edge, thickness, expected) in [
        (
            PanelEdge::Bottom,
            PanelThickness::Thin,
            Rect::new(0.0, 189.0, 320.0, 11.0),
        ),
        (
            PanelEdge::Bottom,
            PanelThickness::Standard,
            Rect::new(0.0, 188.0, 320.0, 12.0),
        ),
        (
            PanelEdge::Bottom,
            PanelThickness::Wide,
            Rect::new(0.0, 184.0, 320.0, 16.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Thin,
            Rect::new(0.0, 0.0, 320.0, 11.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Standard,
            Rect::new(0.0, 0.0, 320.0, 12.0),
        ),
        (
            PanelEdge::Top,
            PanelThickness::Wide,
            Rect::new(0.0, 0.0, 320.0, 16.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Thin,
            Rect::new(0.0, 0.0, 11.0, 200.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Standard,
            Rect::new(0.0, 0.0, 12.0, 200.0),
        ),
        (
            PanelEdge::Left,
            PanelThickness::Wide,
            Rect::new(0.0, 0.0, 16.0, 200.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Thin,
            Rect::new(309.0, 0.0, 11.0, 200.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Standard,
            Rect::new(308.0, 0.0, 12.0, 200.0),
        ),
        (
            PanelEdge::Right,
            PanelThickness::Wide,
            Rect::new(304.0, 0.0, 16.0, 200.0),
        ),
    ] {
        assert_eq!(
            preview_strip_rect(output, preview, edge, thickness),
            expected,
            "preview_strip_rect {edge:?}/{thickness:?}"
        );
    }

    let compact = Size::new(640.0, 480.0);
    let compact_preview = Size::new(160.0, 120.0);
    assert_eq!(
        preview_strip_rect(
            compact,
            compact_preview,
            PanelEdge::Bottom,
            PanelThickness::Standard
        ),
        Rect::new(0.0, 108.0, 160.0, 12.0)
    );
}
