use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use luwe_shell::config::Scenario;

static GUI_LOCK: Mutex<()> = Mutex::new(());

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
        "self-check: 40 scenarios ok"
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

    let _ = std::fs::remove_dir_all(&baseline_dir);
    let _ = std::fs::remove_dir_all(&launcher_dir);
    let _ = std::fs::remove_dir_all(&menu_dir);
}
