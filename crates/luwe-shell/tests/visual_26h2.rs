use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::cairo::{Context, Format, ImageSurface};
use gtk4::prelude::*;
use luwe_shell_core::model::{DisplayPreferences, ThemeMode};

static GUI_LOCK: Mutex<()> = Mutex::new(());
static GTK_INIT: Once = Once::new();

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repository root")
}

fn display_available() -> bool {
    if std::env::var_os("DISPLAY").is_some() {
        return true;
    }
    if std::env::var_os("LUWE_SHELL_REQUIRE_DISPLAY").is_some() {
        panic!("a display is required for the 26H2 visual acceptance test");
    }
    eprintln!("skipping 26H2 visual acceptance test: no DISPLAY");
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

fn display_preferences(theme: ThemeMode) -> DisplayPreferences {
    DisplayPreferences {
        theme,
        reduce_transparency: false,
        blur_available: true,
    }
}

fn rule_body(css: &str, selector: &str) -> String {
    let needle = format!("{selector} {{");
    let start = css
        .rfind(&needle)
        .unwrap_or_else(|| panic!("stylesheet is missing rule {selector}"));
    let rest = &css[start + needle.len()..];
    let end = rest
        .find('}')
        .unwrap_or_else(|| panic!("unterminated stylesheet rule {selector}"));
    rest[..end].to_string()
}

fn assert_rule(css: &str, selector: &str, declarations: &[&str]) {
    let body = rule_body(css, selector);
    for declaration in declarations {
        assert!(
            body.contains(declaration),
            "{selector} must declare {declaration:?}, got:\n{body}"
        );
    }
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

    fn count_exact_below(&self, top: usize, expected: [u8; 3]) -> usize {
        self.pixels
            .iter()
            .skip(top * self.width)
            .filter(|&&pixel| pixel == expected)
            .count()
    }

    fn count_close_below(&self, top: usize, expected: [u8; 3], max_distance: u32) -> usize {
        self.pixels
            .iter()
            .skip(top * self.width)
            .filter(|&&pixel| {
                (0..3)
                    .map(|channel| {
                        (i32::from(pixel[channel]) - i32::from(expected[channel])).unsigned_abs()
                    })
                    .sum::<u32>()
                    <= max_distance
            })
            .count()
    }

    fn rows_equal_below(&self, other: &Self, top: usize) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.pixels[top * self.width..] == other.pixels[top * self.width..]
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut child = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn sha256sum");
    child
        .stdin
        .take()
        .expect("sha256sum stdin")
        .write_all(data)
        .expect("write sha256 input");
    let output = child.wait_with_output().expect("sha256sum output");
    assert!(
        output.status.success(),
        "sha256sum failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .expect("sha256sum digest")
        .to_string()
}

fn checkout_source_digest(root: &Path) -> String {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for relative in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/luwe-shell/Cargo.toml",
        "crates/luwe-shell/build.rs",
        "crates/luwe-shell-core/Cargo.toml",
    ] {
        let path = root.join(relative);
        if path.is_file() {
            files.push((relative.to_string(), path));
        }
    }
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else if path.is_file() {
                if let Ok(relative) = path.strip_prefix(base) {
                    out.push((relative.to_string_lossy().replace('\\', "/"), path));
                }
            }
        }
    }
    for directory in ["crates/luwe-shell/src", "crates/luwe-shell-core/src"] {
        let path = root.join(directory);
        if path.is_dir() {
            walk(root, &path, &mut files);
        }
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));
    let mut stream = Vec::new();
    for (relative, path) in files {
        stream.extend_from_slice(relative.as_bytes());
        stream.push(b'\n');
        stream.extend_from_slice(&std::fs::read(path).expect("read digest input"));
        stream.push(0);
    }
    sha256_hex(&stream)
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

// Fixed 26H2 values from tsic/lume-design luwe-shell/design/interaction-basis.md
// "三项目共用的页面样式 / 色彩与材质" (frozen 1a1e6770).
const LIGHT_TEXT: [u8; 3] = [0x1C, 0x20, 0x27];
const DARK_TEXT: [u8; 3] = [0xF6, 0xF7, 0xFA];
const LIGHT_ELEVATED: [u8; 3] = [0xFF, 0xFF, 0xFF];
const DARK_ELEVATED: [u8; 3] = [0x32, 0x37, 0x44];
const LIGHT_ACCENT: [u8; 3] = [0x0F, 0x6C, 0xBD];
const DARK_ACCENT: [u8; 3] = [0x78, 0xBF, 0xFF];
const LIGHT_ACTIVE: [u8; 3] = [0xE6, 0xF1, 0xFC];

fn assert_quick_settings_theme_faces(light_path: &Path, dark_path: &Path) {
    let light = load_rgb(light_path);
    let dark = load_rgb(dark_path);
    assert_eq!((light.width, light.height), (640, 480));
    assert_eq!((dark.width, dark.height), (640, 480));

    // Each rectangle is one frozen design face on the 640x480 quick-settings
    // surface: the 408px card's title row, its three 117px tiles (Wi-Fi active
    // in accent, Do-Not-Disturb and battery on elevated surfaces) and the
    // Do-Not-Disturb section below them. Text ink is matched with a bounded
    // colour distance so missing CJK glyph fallback still verifies the palette
    // role without pinning glyph shape; exact checks pin filled surfaces.
    let faces = [
        ("title row", (242, 55, 140, 30)),
        ("Wi-Fi tile", (241, 100, 117, 76)),
        ("Do-Not-Disturb tile", (365, 100, 117, 76)),
        ("battery tile", (489, 100, 117, 76)),
        ("Do-Not-Disturb section", (241, 210, 365, 176)),
    ];

    for (
        image,
        label,
        text,
        elevated,
        accent,
        wrong_text,
        wrong_elevated,
        wrong_accent,
        wrong_active,
    ) in [
        (
            &light,
            "light",
            LIGHT_TEXT,
            LIGHT_ELEVATED,
            LIGHT_ACCENT,
            DARK_TEXT,
            DARK_ELEVATED,
            DARK_ACCENT,
            [0x23, 0x3F, 0x57],
        ),
        (
            &dark,
            "dark",
            DARK_TEXT,
            DARK_ELEVATED,
            DARK_ACCENT,
            LIGHT_TEXT,
            LIGHT_ELEVATED,
            LIGHT_ACCENT,
            LIGHT_ACTIVE,
        ),
    ] {
        let title = faces[0].1;
        let wifi = faces[1].1;
        let dnd = faces[2].1;
        let battery = faces[3].1;
        let dnd_section = faces[4].1;

        assert!(
            image.count_close_in_region(title, text, 60) >= 30,
            "{label} title row must draw frozen body text {text:?} in its own face, got {}",
            image.count_close_in_region(title, text, 60)
        );
        assert_eq!(
            image.count_exact_in_region(title, wrong_text),
            0,
            "{label} title row used the other theme's text colour"
        );
        assert_eq!(
            image.count_close_in_region(title, accent, 100),
            0,
            "{label} title row took the accent role"
        );
        assert_eq!(
            image.count_close_in_region(title, wrong_accent, 100),
            0,
            "{label} title row took the other theme's accent role"
        );
        assert!(
            image.count_exact_in_region(wifi, accent) >= 6_000,
            "{label} Wi-Fi tile must use frozen accent {accent:?}, got {}",
            image.count_exact_in_region(wifi, accent)
        );
        assert!(
            image.count_close_in_region(wifi, accent, 100) >= 7_000,
            "{label} Wi-Fi tile must stay in the frozen accent family {accent:?}, got {}",
            image.count_close_in_region(wifi, accent, 100)
        );
        assert_eq!(
            image.count_exact_in_region(wifi, wrong_accent),
            0,
            "{label} Wi-Fi tile used the other theme's accent"
        );
        assert_eq!(
            image.count_exact_in_region(wifi, wrong_elevated),
            0,
            "{label} Wi-Fi tile used the other theme's elevated surface"
        );
        for (face_name, face) in [
            ("Do-Not-Disturb tile", dnd),
            ("battery tile", battery),
            ("Do-Not-Disturb section", dnd_section),
        ] {
            let minimum = if face_name == "Do-Not-Disturb section" {
                30_000
            } else {
                6_500
            };
            assert!(
                image.count_exact_in_region(face, elevated) >= minimum,
                "{label} {face_name} must paint elevated surface {elevated:?}, got {}",
                image.count_exact_in_region(face, elevated)
            );
            assert_eq!(
                image.count_exact_in_region(face, accent),
                0,
                "{label} {face_name} must not take the accent role"
            );
            assert_eq!(
                image.count_exact_in_region(face, wrong_accent),
                0,
                "{label} {face_name} must not take the other theme's accent"
            );
            assert_eq!(
                image.count_close_in_region(face, accent, 100),
                0,
                "{label} {face_name} must not take the accent role"
            );
            assert_eq!(
                image.count_close_in_region(face, wrong_accent, 100),
                0,
                "{label} {face_name} must not take the other theme's accent"
            );
            assert_eq!(
                image.count_exact_in_region(face, wrong_elevated),
                0,
                "{label} {face_name} must not take the other theme's elevated surface"
            );
        }
        assert!(
            image.count_close_in_region(dnd_section, text, 60) >= 50,
            "{label} Do-Not-Disturb section must draw its body text {text:?}"
        );
        assert!(
            image.count_close_in_region(dnd, text, 60) >= 25,
            "{label} Do-Not-Disturb tile must draw its body text {text:?}"
        );
        assert!(
            image.count_close_in_region(battery, text, 60) >= 25,
            "{label} battery tile must draw its body text {text:?}"
        );
        assert_eq!(
            image.count_exact_in_region(dnd_section, wrong_text),
            0,
            "{label} Do-Not-Disturb section used the other theme's text colour"
        );
        assert_eq!(
            image.count_exact_in_region(dnd, wrong_text),
            0,
            "{label} Do-Not-Disturb tile used the other theme's text colour"
        );
        assert_eq!(
            image.count_exact_in_region(battery, wrong_text),
            0,
            "{label} battery tile used the other theme's text colour"
        );

        let caption_bottom = 32;
        assert!(
            image.count_exact_below(caption_bottom, elevated) > 50_000,
            "{label} quick settings must paint its elevated surfaces below the caption"
        );
        assert!(
            image.count_close_below(caption_bottom, text, 60) > 400,
            "{label} quick settings must paint its body text below the caption"
        );
        assert!(
            image.count_exact_below(caption_bottom, wrong_elevated) < 1_000,
            "{label} quick settings kept the other theme's elevated surface"
        );
        assert_eq!(
            image.count_exact_below(caption_bottom, wrong_active),
            0,
            "{label} quick settings kept the other theme's active surface"
        );
    }
}

fn repo_script() -> PathBuf {
    repo_root().join("scripts/capture-visual-26h2.sh")
}

#[derive(Debug, PartialEq, Eq)]
enum HeadProvenance {
    Commit(String),
    Unavailable(String),
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_head_provenance(output: &str) -> HeadProvenance {
    let trimmed = output.trim();
    let normalized = trimmed.to_ascii_lowercase();
    if is_full_sha(&normalized) {
        HeadProvenance::Commit(normalized)
    } else {
        HeadProvenance::Unavailable(format!(
            "git rev-parse HEAD did not return a 40-character hexadecimal SHA: {trimmed:?}"
        ))
    }
}

fn probe_head_with_env(root: &Path, envs: &[(&str, &str)]) -> HeadProvenance {
    let output = match Command::new("git")
        .current_dir(root)
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            return HeadProvenance::Unavailable(format!("cannot run git rev-parse HEAD: {error}"));
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return HeadProvenance::Unavailable(if stderr.is_empty() {
            format!("git rev-parse HEAD exited with {}", output.status)
        } else {
            stderr
        });
    }
    parse_head_provenance(&String::from_utf8_lossy(&output.stdout))
}

fn checkout_head(root: &Path) -> HeadProvenance {
    probe_head_with_env(root, &[])
}

fn metadata_checkout_head(root: &Path) -> Option<String> {
    let dot_git = root.join(".git");
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else if dot_git.is_file() {
        let pointer = std::fs::read_to_string(&dot_git).ok()?;
        let rest = pointer.trim().strip_prefix("gitdir:")?.trim();
        let path = PathBuf::from(rest);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    } else {
        return None;
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if is_full_sha(head) {
        return Some(head.to_ascii_lowercase());
    }
    let reference = head.strip_prefix("ref: ")?.trim();
    if let Ok(value) = std::fs::read_to_string(git_dir.join(reference)) {
        let value = value.trim();
        if is_full_sha(value) {
            return Some(value.to_ascii_lowercase());
        }
    }
    let packed = std::fs::read_to_string(git_dir.join("packed-refs")).ok()?;
    for line in packed.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with('^') {
            continue;
        }
        let mut parts = line.split_whitespace();
        if let (Some(sha), Some(name)) = (parts.next(), parts.next()) {
            if name == reference && is_full_sha(sha) {
                return Some(sha.to_ascii_lowercase());
            }
        }
    }
    None
}

#[derive(Debug)]
struct ResolvedHead {
    sha: String,
    via: &'static str,
    git_error: Option<String>,
}

fn resolve_head_with_env(root: &Path, envs: &[(&str, &str)]) -> Result<ResolvedHead, String> {
    match probe_head_with_env(root, envs) {
        HeadProvenance::Commit(sha) => Ok(ResolvedHead {
            sha,
            via: "git rev-parse --verify HEAD",
            git_error: None,
        }),
        HeadProvenance::Unavailable(git_error) => match metadata_checkout_head(root) {
            Some(sha) => Ok(ResolvedHead {
                sha,
                via: ".git metadata fallback",
                git_error: Some(git_error),
            }),
            None => Err(format!(
                "git HEAD unavailable ({git_error}) and .git metadata fallback found no full commit SHA"
            )),
        },
    }
}

fn resolve_checkout_head(root: &Path) -> Result<ResolvedHead, String> {
    resolve_head_with_env(root, &[])
}

const CORE_SHOTS: [(&str, u32, u32); 19] = [
    ("1280x800/light/ready.png", 1280, 800),
    ("1280x800/light/desktop-menu.png", 1280, 800),
    ("1280x800/light/launcher-home.png", 1280, 800),
    ("1280x800/light/workspaces.png", 1280, 800),
    ("1280x800/light/notifications.png", 1280, 800),
    ("1280x800/light/banner-and-toast.png", 1280, 800),
    ("1280x800/light/quick-settings.png", 1280, 800),
    ("1280x800/light/panel-settings.png", 1280, 800),
    ("1280x800/light/session-menu.png", 1280, 800),
    ("1280x800/light/calendar.png", 1280, 800),
    ("1280x800/dark/quick-settings.png", 1280, 800),
    ("1280x800/high-contrast/ready.png", 1280, 800),
    ("1280x800/dark/reduced-transparency.png", 1280, 800),
    ("1280x800/light/reduced-motion.png", 1280, 800),
    ("640x480/light/ready.png", 640, 480),
    ("640x480/light/notifications.png", 640, 480),
    ("640x480/light/quick-settings.png", 640, 480),
    ("640x480/dark/quick-settings.png", 640, 480),
    ("488x480/light/taskbar-overflow.png", 488, 480),
];

fn strict_capture_preconditions(
    root: &Path,
    build_sha: &str,
    source_digest: &str,
) -> Result<(String, String), String> {
    let head = resolve_checkout_head(root)?;
    if build_sha != head.sha {
        return Err(format!(
            "binary build SHA {build_sha:?} does not match verified checkout head {:?}",
            head.sha
        ));
    }
    let expected_digest = checkout_source_digest(root);
    if source_digest != expected_digest {
        return Err(format!(
            "binary source digest {source_digest:?} does not match checkout source digest {expected_digest:?}"
        ));
    }
    Ok((head.sha, expected_digest))
}

struct CaptureManifest {
    fields: BTreeMap<String, String>,
    shots: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProvenanceInput {
    event_name: String,
    github_sha: String,
    github_ref: String,
    pr_head_sha: String,
    explicit_merge_sha: String,
}

impl ProvenanceInput {
    fn from_env() -> Self {
        let read = |primary: &str, fallback: &str| {
            std::env::var(primary)
                .ok()
                .or_else(|| std::env::var(fallback).ok())
                .unwrap_or_default()
        };
        Self {
            event_name: read("LUWE_SHELL_GITHUB_EVENT_NAME", "GITHUB_EVENT_NAME"),
            github_sha: read("LUWE_SHELL_GITHUB_SHA", "GITHUB_SHA"),
            github_ref: read("LUWE_SHELL_GITHUB_REF", "GITHUB_REF"),
            pr_head_sha: std::env::var("LUWE_SHELL_PR_HEAD_SHA").unwrap_or_default(),
            explicit_merge_sha: std::env::var("LUWE_SHELL_GITHUB_MERGE_SHA").unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExpectedProvenance {
    event_name: String,
    github_sha: String,
    github_ref: String,
    pr_head_sha: String,
    merge_sha: String,
}

fn expected_provenance(input: &ProvenanceInput, head: &str) -> Result<ExpectedProvenance, String> {
    if !is_full_sha(head) {
        return Err(format!("captured checkout head {head:?} is not a full SHA"));
    }
    match input.event_name.as_str() {
        "pull_request" => {
            if !is_full_sha(&input.github_sha) {
                return Err(format!(
                    "pull_request capture requires a full synthetic merge GITHUB_SHA, got {:?}",
                    input.github_sha
                ));
            }
            if !is_full_sha(&input.pr_head_sha) {
                return Err(format!(
                    "pull_request capture requires the event PR head from pull_request.head.sha, got {:?}",
                    input.pr_head_sha
                ));
            }
            if input.github_sha.to_ascii_lowercase() != head {
                return Err(format!(
                    "pull_request GITHUB_SHA {:?} must equal checkout HEAD {head:?}",
                    input.github_sha
                ));
            }
            let merge_sha = if input.explicit_merge_sha.is_empty() {
                input.github_sha.clone()
            } else {
                if !is_full_sha(&input.explicit_merge_sha) {
                    return Err(format!(
                        "explicit merge SHA {:?} is not a full SHA",
                        input.explicit_merge_sha
                    ));
                }
                input.explicit_merge_sha.clone()
            };
            if merge_sha.to_ascii_lowercase() != head {
                return Err(format!(
                    "pull_request synthetic merge SHA {merge_sha:?} must equal checkout HEAD {head:?}"
                ));
            }
            Ok(ExpectedProvenance {
                event_name: input.event_name.clone(),
                github_sha: input.github_sha.clone(),
                github_ref: input.github_ref.clone(),
                pr_head_sha: input.pr_head_sha.clone(),
                merge_sha,
            })
        }
        "push" => {
            if !input.explicit_merge_sha.is_empty() {
                return Err("push capture must not label a synthetic merge SHA".to_string());
            }
            if !is_full_sha(&input.github_sha) {
                return Err(format!(
                    "push capture requires a full GITHUB_SHA, got {:?}",
                    input.github_sha
                ));
            }
            if input.github_sha.to_ascii_lowercase() != head {
                return Err(format!(
                    "push GITHUB_SHA {:?} must equal checkout HEAD {head:?}",
                    input.github_sha
                ));
            }
            if !input.pr_head_sha.is_empty() {
                return Err(format!(
                    "push capture must not carry a pull_request head SHA, got {:?}",
                    input.pr_head_sha
                ));
            }
            Ok(ExpectedProvenance {
                event_name: input.event_name.clone(),
                github_sha: input.github_sha.clone(),
                github_ref: input.github_ref.clone(),
                pr_head_sha: String::new(),
                merge_sha: String::new(),
            })
        }
        "" => {
            if !input.explicit_merge_sha.is_empty() && !is_full_sha(&input.explicit_merge_sha) {
                return Err(format!(
                    "explicit merge SHA {:?} is not a full SHA",
                    input.explicit_merge_sha
                ));
            }
            if !input.pr_head_sha.is_empty() && !is_full_sha(&input.pr_head_sha) {
                return Err(format!(
                    "PR head SHA {:?} is not a full SHA",
                    input.pr_head_sha
                ));
            }
            Ok(ExpectedProvenance {
                event_name: String::new(),
                github_sha: input.github_sha.clone(),
                github_ref: input.github_ref.clone(),
                pr_head_sha: input.pr_head_sha.clone(),
                merge_sha: input.explicit_merge_sha.clone(),
            })
        }
        other => Err(format!(
            "unsupported GitHub event {other:?} for strict capture provenance"
        )),
    }
}

fn parse_capture_manifest(text: &str) -> CaptureManifest {
    let mut fields = BTreeMap::new();
    let mut shots = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(2, '\t');
        let key = parts.next().unwrap_or("");
        let value = parts.next().unwrap_or("");
        if key.is_empty() {
            continue;
        }
        if key == "shot" {
            shots.push(value.to_string());
        } else {
            fields.insert(key.to_string(), value.to_string());
        }
    }
    CaptureManifest { fields, shots }
}

fn validate_capture_manifest(
    manifest: &CaptureManifest,
    head: &str,
    digest: &str,
    expected_shots: &[&str],
    provenance: &ExpectedProvenance,
) -> Result<(), String> {
    let required = [
        ("format", "luwe-shell-visual-26h2-v2".to_string()),
        ("strict", "1".to_string()),
        ("head_sha", head.to_string()),
        ("checkout_head", head.to_string()),
        ("binary_build_sha", head.to_string()),
        ("binary_source_digest", digest.to_string()),
        ("checkout_source_digest", digest.to_string()),
        ("worktree_status", "git-verified-clean".to_string()),
        ("github_event_name", provenance.event_name.clone()),
        ("github_sha", provenance.github_sha.clone()),
        ("github_ref", provenance.github_ref.clone()),
        ("merge_sha", provenance.merge_sha.clone()),
        ("pr_head_sha", provenance.pr_head_sha.clone()),
        ("screenshots", expected_shots.len().to_string()),
    ];
    for (key, expected) in required {
        match manifest.fields.get(key) {
            Some(actual) if actual == &expected => {}
            Some(actual) => {
                return Err(format!(
                    "capture manifest {key} was {actual:?}, expected {expected:?}"
                ));
            }
            None => return Err(format!("capture manifest is missing {key}")),
        }
    }
    let mut expected_sorted: Vec<&str> = expected_shots.to_vec();
    expected_sorted.sort_unstable();
    let mut actual_sorted: Vec<&str> = manifest.shots.iter().map(String::as_str).collect();
    actual_sorted.sort_unstable();
    if actual_sorted != expected_sorted {
        return Err(format!(
            "capture manifest shots were {actual_sorted:?}, expected {expected_sorted:?}"
        ));
    }
    Ok(())
}

fn local_provenance() -> ExpectedProvenance {
    ExpectedProvenance {
        event_name: String::new(),
        github_sha: String::new(),
        github_ref: String::new(),
        pr_head_sha: String::new(),
        merge_sha: String::new(),
    }
}

fn build_capture_manifest(
    head: &str,
    digest: &str,
    shots: &[&str],
    provenance: &ExpectedProvenance,
    overrides: &[(&str, &str)],
) -> String {
    let mut fields = BTreeMap::from([
        ("format", "luwe-shell-visual-26h2-v2".to_string()),
        ("strict", "1".to_string()),
        ("head_sha", head.to_string()),
        ("checkout_head", head.to_string()),
        ("binary_build_sha", head.to_string()),
        ("binary_source_digest", digest.to_string()),
        ("checkout_source_digest", digest.to_string()),
        ("worktree_status", "git-verified-clean".to_string()),
        ("github_event_name", provenance.event_name.clone()),
        ("github_sha", provenance.github_sha.clone()),
        ("github_ref", provenance.github_ref.clone()),
        ("merge_sha", provenance.merge_sha.clone()),
        ("pr_head_sha", provenance.pr_head_sha.clone()),
        ("screenshots", shots.len().to_string()),
    ]);
    for (key, value) in overrides {
        fields.insert(*key, (*value).to_string());
    }
    let mut text = String::new();
    for (key, value) in fields {
        text.push_str(&format!("{key}\t{value}\n"));
    }
    for shot in shots {
        text.push_str(&format!("shot\t{shot}\n"));
    }
    text
}

fn run_git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn init_history_repo(root: &Path) -> String {
    std::fs::create_dir_all(root).expect("create history repo");
    run_git(root, &["init", "-q"]);
    for (index, message) in ["first", "second"].iter().enumerate() {
        std::fs::write(root.join("history.txt"), format!("{index}\n")).expect("write history file");
        run_git(root, &["add", "history.txt"]);
        run_git(
            root,
            &[
                "-c",
                "user.name=LUWE Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-q",
                "--no-verify",
                "-m",
                message,
            ],
        );
    }
    run_git(root, &["rev-parse", "HEAD"])
}

fn query_binary_flag(binary: &str, flag: &str) -> String {
    let output = Command::new(binary)
        .arg(flag)
        .output()
        .unwrap_or_else(|error| panic!("query binary {flag}: {error}"));
    assert!(
        output.status.success(),
        "binary {flag} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn assert_direct_theme_probes(binary: &str, head_label: &str) {
    let direct = temp_dir("visual-direct");
    for theme in ["light", "dark"] {
        let theme_dir = direct.join(theme);
        let output = Command::new(binary)
            .args([
                "--scenario",
                "quick-settings",
                "--width",
                "640",
                "--height",
                "480",
                "--theme",
                theme,
                "--screenshot-dir",
                &theme_dir.to_string_lossy(),
                "--head-sha",
                head_label,
            ])
            .output()
            .expect("render direct theme probe");
        assert!(
            output.status.success(),
            "{theme} direct render failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert_quick_settings_theme_faces(
        &direct.join("light/quick-settings.png"),
        &direct.join("dark/quick-settings.png"),
    );
    let _ = std::fs::remove_dir_all(&direct);
}

fn init_script_repo() -> (PathBuf, String) {
    let repo = temp_dir("script-repo");
    std::fs::create_dir_all(repo.join("scripts/")).expect("create scripts dir");
    std::fs::copy(repo_script(), repo.join("scripts/capture-visual-26h2.sh"))
        .expect("copy capture script");
    for (relative, contents) in [
        ("Cargo.toml", "[workspace]\n"),
        ("Cargo.lock", "version = 4\n"),
        (
            "crates/luwe-shell/Cargo.toml",
            "[package]\nname = \"luwe-shell\"\n",
        ),
        ("crates/luwe-shell/build.rs", "fn main() {}\n"),
        (
            "crates/luwe-shell-core/Cargo.toml",
            "[package]\nname = \"luwe-shell-core\"\n",
        ),
        ("crates/luwe-shell/src/main.rs", "fn main() {}\n"),
        ("crates/luwe-shell-core/src/lib.rs", "pub fn anchor() {}\n"),
    ] {
        let path = repo.join(relative);
        std::fs::create_dir_all(path.parent().expect("fixture parent"))
            .expect("create fixture dir");
        std::fs::write(path, contents).expect("write fixture source");
    }
    for args in [
        &["init", "-q"][..],
        &["add", "."][..],
        &[
            "-c",
            "user.name=LUWE Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--no-verify",
            "-m",
            "init",
        ][..],
    ] {
        let output = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("run git in temp repo");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let head = {
        let output = Command::new("git")
            .current_dir(&repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .expect("read temp HEAD");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    };
    (repo, head)
}

const FAKE_BINARY: &str = r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--build-sha" ]]; then
  printf '%s\n' "${LUWE_TEST_BUILD_SHA:-}"
  exit 0
fi
if [[ "${1:-}" == "--source-digest" ]]; then
  printf '%s\n' "${LUWE_TEST_SOURCE_DIGEST:-}"
  exit 0
fi
printf '%s\n' "$*" >> "${LUWE_TEST_ARG_LOG:?}"
scenario=""
destination=""
args=("$@")
index=0
while (( index < ${#args[@]} )); do
  case "${args[$index]}" in
    --scenario)
      scenario="${args[$((index + 1))]}"
      index=$((index + 2))
      ;;
    --screenshot-dir)
      destination="${args[$((index + 1))]}"
      index=$((index + 2))
      ;;
    *)
      index=$((index + 1))
      ;;
  esac
done
case "${LUWE_TEST_FAKE_MODE:-record}" in
  fail)
    echo "intentional render failure" >&2
    exit 7
    ;;
  no-file)
    exit 0
    ;;
esac
mkdir -p "$destination"
printf 'fake png\n' > "$destination/$scenario.png"
"#;

fn write_fake_binary(root: &Path) -> PathBuf {
    let path = root.join("fake-luwe-shell");
    std::fs::write(&path, FAKE_BINARY).expect("write fake binary");
    let mut permissions = std::fs::metadata(&path)
        .expect("fake binary metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("mark fake binary executable");
    path
}

struct ScriptRun<'a> {
    repo: &'a Path,
    binary: &'a Path,
    log: &'a Path,
    build_sha: &'a str,
    source_digest: &'a str,
    mode: &'a str,
    merge_sha: Option<&'a str>,
    pr_head_sha: Option<&'a str>,
}

fn run_capture_script(run: &ScriptRun<'_>, args: &[&str]) -> Output {
    run_capture_script_with_env(run, args, &[])
}

fn run_capture_script_with_env(
    run: &ScriptRun<'_>,
    args: &[&str],
    extra_env: &[(&str, &str)],
) -> Output {
    let mut command = Command::new("bash");
    command
        .arg(run.repo.join("scripts/capture-visual-26h2.sh"))
        .args(args)
        .env("LUWE_SHELL_BIN", run.binary)
        .env("LUWE_TEST_ARG_LOG", run.log)
        .env("LUWE_TEST_BUILD_SHA", run.build_sha)
        .env("LUWE_TEST_SOURCE_DIGEST", run.source_digest)
        .env("LUWE_TEST_FAKE_MODE", run.mode)
        .env("LUWE_SHELL_CAPTURE_XVFB", "1")
        .env_remove("GITHUB_EVENT_NAME")
        .env_remove("GITHUB_SHA")
        .env_remove("GITHUB_REF")
        .env_remove("LUWE_SHELL_GITHUB_EVENT_NAME")
        .env_remove("LUWE_SHELL_GITHUB_SHA")
        .env_remove("LUWE_SHELL_GITHUB_REF")
        .env_remove("LUWE_SHELL_GITHUB_MERGE_SHA")
        .env_remove("LUWE_SHELL_PR_HEAD_SHA");
    if let Some(merge_sha) = run.merge_sha {
        command.env("LUWE_SHELL_GITHUB_MERGE_SHA", merge_sha);
    }
    if let Some(pr_head_sha) = run.pr_head_sha {
        command.env("LUWE_SHELL_PR_HEAD_SHA", pr_head_sha);
    }
    for (key, value) in extra_env {
        command.env(key, value);
    }
    command.output().expect("run capture script")
}

#[test]
fn stylesheet_carries_26h2_tokens_without_overriding_shared_controls() {
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::HighContrast] {
        let css = luwe_shell::theme::stylesheet(&display_preferences(mode));
        for class in [
            ".card",
            ".overlay-title",
            ".overlay-title-large",
            ".overlay-subtitle",
            ".overlay-unread",
            ".quick-tile",
            ".workspace-card",
            ".workspace-bar",
            ".calendar-today",
            ".banner",
            ".banner-title",
            ".toast",
            ".toast-text",
            ".unread-bar",
            ".pin-button",
        ] {
            assert!(
                !rule_body(&css, class).trim().is_empty(),
                "{mode:?} stylesheet is missing {class}"
            );
        }
        assert!(
            !css.contains(".luwe-"),
            "{mode:?} shell stylesheet must not override shared .luwe-* controls"
        );
    }

    let light = luwe_shell::theme::stylesheet(&display_preferences(ThemeMode::Light));
    assert_rule(
        &light,
        "window",
        &["background-color: rgb(230,237,248)", "color: rgb(28,32,39)"],
    );
    assert_rule(
        &light,
        ".card",
        &[
            "background-color: rgba(239,242,249,0.96)",
            "border: 1px solid rgb(212,219,230)",
            "border-radius: 8px",
        ],
    );
    assert_rule(
        &light,
        ".overlay-title",
        &[
            "font-size: 20px",
            "font-weight: 600",
            "color: rgb(28,32,39)",
        ],
    );
    assert_rule(
        &light,
        ".overlay-title-large",
        &[
            "font-size: 24px",
            "font-weight: 600",
            "color: rgb(28,32,39)",
        ],
    );
    for (selector, shadow) in [
        (
            ".panel-bottom",
            "box-shadow: inset 0 1px 0 rgb(212,219,230)",
        ),
        (".panel-top", "box-shadow: inset 0 -1px 0 rgb(212,219,230)"),
        (".panel-left", "box-shadow: inset -1px 0 0 rgb(212,219,230)"),
        (".panel-right", "box-shadow: inset 1px 0 0 rgb(212,219,230)"),
    ] {
        let body = rule_body(&light, selector);
        assert!(body.contains(shadow), "{selector} must inset its edge line");
        assert!(
            !body.contains("border-"),
            "{selector} must not add a border outside the panel thickness"
        );
    }
    assert_rule(
        &light,
        ".panel-button",
        &["border: none", "box-shadow: none"],
    );
    assert_rule(
        &light,
        ".panel-button:focus",
        &["box-shadow: inset 0 0 0 2px rgb(28,32,39)"],
    );
    assert!(
        !rule_body(&light, ".panel-button:focus").contains("border-color"),
        "panel focus must not add a layout-affecting border"
    );
    assert_rule(
        &light,
        ".workspace-capsule",
        &[
            "border: none",
            "border-radius: 17px",
            "box-shadow: inset 0 0 0 1px rgb(212,219,230)",
        ],
    );
    assert_rule(
        &light,
        ".reduced-motion *",
        &["transition: none", "animation: none"],
    );

    let dark = luwe_shell::theme::stylesheet(&display_preferences(ThemeMode::Dark));
    assert_rule(
        &dark,
        "window",
        &["background-color: rgb(21,27,41)", "color: rgb(246,247,250)"],
    );
    assert_rule(&dark, ".card", &["background-color: rgba(32,36,49,0.96)"]);

    let high_contrast =
        luwe_shell::theme::stylesheet(&display_preferences(ThemeMode::HighContrast));
    assert_rule(
        &high_contrast,
        ".card",
        &[
            "background-color: rgb(0,0,0)",
            "border: 2px solid rgb(255,255,255)",
            "border-radius: 4px",
            "box-shadow: none",
        ],
    );
    assert_rule(
        &high_contrast,
        ".action-button",
        &["background-color: rgb(255,255,0)", "color: rgb(0,0,0)"],
    );
    assert_rule(
        &high_contrast,
        ".panel-button:focus",
        &["box-shadow: inset 0 0 0 3px rgb(0,255,255)"],
    );

    let reduced = luwe_shell::theme::stylesheet(&DisplayPreferences {
        theme: ThemeMode::Dark,
        reduce_transparency: true,
        blur_available: true,
    });
    assert_rule(&reduced, ".card", &["background-color: rgb(32,36,49)"]);
    assert!(
        !rule_body(&reduced, ".card").contains("rgba(32,36,49"),
        "reduced transparency must render opaque card surfaces"
    );
}

#[test]
fn wallpaper_renders_theme_specific_pixels() {
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::HighContrast] {
        let mut surface = ImageSurface::create(Format::ARgb32, 120, 68).expect("cairo surface");
        {
            let context = Context::new(&surface).expect("cairo context");
            luwe_shell::wallpaper::draw_wallpaper(&context, mode, 120.0, 68.0);
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let data = surface.data().expect("cairo pixel data");
        let mut colors = HashSet::new();
        for row in 0..68usize {
            for column in 0..120usize {
                let offset = row * stride + column * 4;
                let pixel = u32::from_le_bytes(
                    data[offset..offset + 4]
                        .try_into()
                        .expect("four pixel bytes"),
                );
                colors.insert(pixel);
            }
        }
        match mode {
            ThemeMode::Light | ThemeMode::Dark => {
                assert!(
                    colors.len() > 16,
                    "{mode:?} wallpaper collapsed to a flat fill"
                );
            }
            ThemeMode::HighContrast => {
                assert_eq!(colors.len(), 1, "high-contrast wallpaper must be solid");
                assert_eq!(
                    colors
                        .iter()
                        .next()
                        .copied()
                        .map(|pixel| pixel & 0x00ff_ffff),
                    Some(0),
                    "high-contrast wallpaper must be black"
                );
            }
        }
    }
}

#[test]
fn capture_entry_point_renders_the_core_comparison_matrix() {
    if !display_available() {
        return;
    }
    let _guard = GUI_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let root = repo_root();
    let binary = env!("CARGO_BIN_EXE_luwe-shell");
    let build_sha = query_binary_flag(binary, "--build-sha");
    let binary_digest = query_binary_flag(binary, "--source-digest");
    let (head, digest) = strict_capture_preconditions(&root, &build_sha, &binary_digest)
        .unwrap_or_else(|error| panic!("strict 26H2 capture gate failed: {error}"));
    assert_eq!(
        digest,
        checkout_source_digest(&root),
        "strict gate must reuse the checkout source digest"
    );
    eprintln!(
        "strict 26H2 capture gate: strict=true checkout={head} binary={build_sha} source_digest={digest}"
    );

    let provenance_input = ProvenanceInput::from_env();
    let expected = expected_provenance(&provenance_input, &head)
        .unwrap_or_else(|error| panic!("strict 26H2 capture provenance invalid: {error}"));
    let persistent_dir = std::env::var_os("LUWE_SHELL_CAPTURE_DIR").map(|value| {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    });
    let dir = persistent_dir
        .clone()
        .unwrap_or_else(|| temp_dir("visual-26h2"));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear capture output directory");
    }

    let script = repo_script();
    assert!(script.is_file(), "capture script is missing");
    let mut command = Command::new("bash");
    command
        .arg(&script)
        .env("LUWE_SHELL_BIN", binary)
        .args(["--head-sha", &head])
        .arg(&dir)
        .env_remove("GITHUB_EVENT_NAME")
        .env_remove("GITHUB_SHA")
        .env_remove("GITHUB_REF")
        .env_remove("LUWE_SHELL_GITHUB_EVENT_NAME")
        .env_remove("LUWE_SHELL_GITHUB_SHA")
        .env_remove("LUWE_SHELL_GITHUB_REF")
        .env_remove("LUWE_SHELL_GITHUB_MERGE_SHA")
        .env_remove("LUWE_SHELL_PR_HEAD_SHA");
    if !provenance_input.event_name.is_empty() {
        command.env("LUWE_SHELL_GITHUB_EVENT_NAME", &provenance_input.event_name);
    }
    if !provenance_input.github_sha.is_empty() {
        command.env("LUWE_SHELL_GITHUB_SHA", &provenance_input.github_sha);
    }
    if !provenance_input.github_ref.is_empty() {
        command.env("LUWE_SHELL_GITHUB_REF", &provenance_input.github_ref);
    }
    if !provenance_input.explicit_merge_sha.is_empty() {
        command.env(
            "LUWE_SHELL_GITHUB_MERGE_SHA",
            &provenance_input.explicit_merge_sha,
        );
    }
    if !provenance_input.pr_head_sha.is_empty() {
        command.env("LUWE_SHELL_PR_HEAD_SHA", &provenance_input.pr_head_sha);
    }
    let output = command.output().expect("run capture script");
    assert!(
        output.status.success(),
        "capture script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let script_stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        script_stdout.contains("strict=true"),
        "capture script did not report strict provenance: {script_stdout}"
    );

    for (relative, width, height) in CORE_SHOTS {
        let png = dir.join(relative);
        assert!(png.is_file(), "capture script did not render {relative}");
        let size = std::fs::metadata(&png).expect("screenshot metadata").len();
        assert!(size > 2_000, "{relative} looks empty ({size} bytes)");
        assert_eq!(
            png_dimensions(&png),
            (width, height),
            "{relative} rendered at the wrong geometry"
        );
    }

    let manifest_path = dir.join("capture-manifest.tsv");
    let manifest_text = std::fs::read_to_string(&manifest_path).expect("read capture manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    validate_capture_manifest(&manifest, &head, &digest, &expected_shots, &expected)
        .unwrap_or_else(|error| panic!("capture manifest invalid: {error}"));
    assert_eq!(
        manifest.fields["checkout_head"], head,
        "capture manifest must record the actual checkout HEAD"
    );
    assert_eq!(
        manifest.fields["binary_build_sha"], head,
        "capture manifest binary stamp must equal the rendered checkout"
    );
    assert_eq!(manifest.fields["merge_sha"], expected.merge_sha);
    assert_eq!(manifest.fields["pr_head_sha"], provenance_input.pr_head_sha);
    match provenance_input.event_name.as_str() {
        "pull_request" => {
            assert_eq!(
                manifest.fields["merge_sha"], head,
                "pull_request checkout must be the synthetic merge commit"
            );
            assert_eq!(
                manifest.fields["pr_head_sha"], provenance_input.pr_head_sha,
                "the event PR head must be recorded independently from the checkout head"
            );
        }
        "push" => {
            assert!(
                manifest.fields["merge_sha"].is_empty(),
                "push builds must not label GITHUB_SHA as a synthetic merge"
            );
            assert_eq!(manifest.fields["pr_head_sha"], "");
        }
        _ => {}
    }
    eprintln!(
        "strict 26H2 capture matrix: strict=true event={} github_sha={} merge_sha={} pr_head_sha={} checkout={} binary={} source_digest={} shots={}",
        manifest.fields["github_event_name"],
        manifest.fields["github_sha"],
        manifest.fields["merge_sha"],
        manifest.fields["pr_head_sha"],
        manifest.fields["checkout_head"],
        manifest.fields["binary_build_sha"],
        manifest.fields["checkout_source_digest"],
        manifest.shots.len()
    );

    assert_quick_settings_theme_faces(
        &dir.join("640x480/light/quick-settings.png"),
        &dir.join("640x480/dark/quick-settings.png"),
    );

    let ready = load_rgb(&dir.join("1280x800/light/ready.png"));
    let reduced_motion = load_rgb(&dir.join("1280x800/light/reduced-motion.png"));
    assert!(
        reduced_motion.rows_equal_below(&ready, 32),
        "reduced-motion content below the caption must keep the same rendering as ready"
    );

    if persistent_dir.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn direct_theme_probes_render_light_and_dark_faces() {
    if !display_available() {
        return;
    }
    let _guard = GUI_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let binary = env!("CARGO_BIN_EXE_luwe-shell");
    let build_sha = query_binary_flag(binary, "--build-sha");
    let head_label = if is_full_sha(&build_sha) {
        build_sha.as_str()
    } else {
        "unknown"
    };
    assert_direct_theme_probes(binary, head_label);
}

#[test]
fn head_provenance_requires_a_full_commit_sha() {
    let valid = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        parse_head_provenance(&format!("{valid}\n")),
        HeadProvenance::Commit(valid.to_string())
    );
    assert_eq!(
        parse_head_provenance(&valid.to_ascii_uppercase()),
        HeadProvenance::Commit(valid.to_string())
    );
    for malformed in [
        String::new(),
        "unknown".to_string(),
        "abc123".to_string(),
        valid[..39].to_string(),
        format!("{valid}0"),
        "g".repeat(40),
    ] {
        match parse_head_provenance(&malformed) {
            HeadProvenance::Unavailable(reason) => {
                assert!(!reason.is_empty(), "malformed SHA must explain its failure");
            }
            HeadProvenance::Commit(parsed) => {
                panic!("malformed SHA {malformed:?} was accepted as {parsed}");
            }
        }
    }
}

#[test]
fn checkout_head_probe_handles_shallow_missing_and_untrusted_git() {
    let scratch = temp_dir("head-provenance");
    let source = scratch.join("source");
    let source_head = init_history_repo(&source);
    assert!(
        is_full_sha(&source_head),
        "source HEAD must be a full SHA, got {source_head:?}"
    );
    assert_eq!(
        checkout_head(&source),
        HeadProvenance::Commit(source_head.clone())
    );

    let shallow = scratch.join("shallow");
    let source_url = format!("file://{}", source.display());
    let shallow_arg = shallow.to_string_lossy().into_owned();
    run_git(
        &scratch,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            source_url.as_str(),
            shallow_arg.as_str(),
        ],
    );
    assert_eq!(
        run_git(&shallow, &["rev-list", "--count", "HEAD"]),
        "1",
        "shallow clone must contain only the tip commit"
    );
    assert!(
        shallow.join(".git/shallow").is_file(),
        "shallow clone must carry the shallow marker"
    );
    assert_eq!(
        checkout_head(&shallow),
        HeadProvenance::Commit(source_head.clone()),
        "a shallow clone still exposes a full checked-out commit SHA"
    );
    assert_eq!(
        resolve_checkout_head(&shallow)
            .expect("shallow clone must resolve strict head")
            .sha,
        source_head
    );

    let no_git = scratch.join("no-git");
    std::fs::create_dir_all(&no_git).expect("create non-git directory");
    match checkout_head(&no_git) {
        HeadProvenance::Unavailable(reason) => {
            assert!(
                reason.contains("not a git repository"),
                "missing .git must be reported as unavailable, got {reason:?}"
            );
        }
        HeadProvenance::Commit(head) => panic!("non-git directory reported {head}"),
    }
    let direct_error = resolve_checkout_head(&no_git).expect_err("missing .git must fail");
    assert!(
        direct_error.contains("metadata fallback") && direct_error.contains("no full commit SHA"),
        "missing .git must fail the strict gate explicitly, got {direct_error:?}"
    );

    match probe_head_with_env(&source, &[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")]) {
        HeadProvenance::Unavailable(reason) => {
            assert!(
                reason.contains("dubious ownership"),
                "different repository owner must be reported as unavailable, got {reason:?}"
            );
        }
        HeadProvenance::Commit(head) => {
            panic!("untrusted repository owner reported {head} instead of unavailable");
        }
    }
    let resolved = resolve_head_with_env(&source, &[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")])
        .expect("untrusted ownership must fall back to .git metadata");
    assert_eq!(resolved.sha, source_head);
    assert_eq!(resolved.via, ".git metadata fallback");
    assert!(
        resolved
            .git_error
            .as_deref()
            .is_some_and(|error| error.contains("dubious ownership")),
        "metadata fallback must retain the git refusal reason: {:?}",
        resolved.git_error
    );
    assert_eq!(
        metadata_checkout_head(&source),
        Some(source_head),
        "packed/loose .git metadata must expose the checked-out commit"
    );
    let untrusted_missing =
        resolve_head_with_env(&no_git, &[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")])
            .expect_err("missing .git must still fail under untrusted ownership");
    assert!(
        untrusted_missing.contains("HEAD unavailable"),
        "missing metadata must report unavailable HEAD, got {untrusted_missing:?}"
    );

    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn strict_capture_preconditions_reject_unavailable_head_stamp_and_digest() {
    let scratch = temp_dir("strict-preconditions");
    let repo = scratch.join("repo");
    let head = init_history_repo(&repo);
    let digest = checkout_source_digest(&repo);
    assert_eq!(
        strict_capture_preconditions(&repo, &head, &digest).expect("verified clean preconditions"),
        (head.clone(), digest.clone())
    );

    let wrong_build = "1".repeat(40);
    let error = strict_capture_preconditions(&repo, &wrong_build, &digest)
        .expect_err("wrong binary build SHA must fail");
    assert!(
        error.contains("binary build SHA"),
        "build SHA mismatch must name the stamp: {error}"
    );

    let wrong_digest = "f".repeat(64);
    let error = strict_capture_preconditions(&repo, &head, &wrong_digest)
        .expect_err("wrong binary source digest must fail");
    assert!(
        error.contains("binary source digest"),
        "source digest mismatch must name the digest: {error}"
    );

    let no_git = scratch.join("no-git");
    std::fs::create_dir_all(&no_git).expect("create non-git directory");
    let error = strict_capture_preconditions(&no_git, &head, &digest)
        .expect_err("unavailable checkout head must fail the strict gate");
    assert!(
        error.contains("HEAD unavailable") && error.contains("metadata fallback"),
        "strict gate must reject an unreadable checkout head: {error}"
    );

    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_manifest_validation_rejects_missing_or_mismatched_matrix() {
    let head = "a".repeat(40);
    let digest = "b".repeat(64);
    let provenance = local_provenance();
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    let build_manifest = |head: &str, digest: &str, shots: &[&str]| -> String {
        build_capture_manifest(head, digest, shots, &provenance, &[])
    };

    let valid = parse_capture_manifest(&build_manifest(&head, &digest, &expected_shots));
    validate_capture_manifest(&valid, &head, &digest, &expected_shots, &provenance)
        .expect("valid manifest");

    let missing_shot =
        parse_capture_manifest(&build_manifest(&head, &digest, &expected_shots[..18]));
    let error =
        validate_capture_manifest(&missing_shot, &head, &digest, &expected_shots, &provenance)
            .expect_err("undersized matrix must fail");
    assert!(
        error.contains("screenshots") || error.contains("shots"),
        "missing shots must be reported: {error}"
    );

    let wrong_head = "c".repeat(40);
    let mismatch = parse_capture_manifest(&build_manifest(&wrong_head, &digest, &expected_shots));
    let error = validate_capture_manifest(&mismatch, &head, &digest, &expected_shots, &provenance)
        .expect_err("mismatched head must fail");
    assert!(
        error.contains("head_sha") || error.contains("checkout_head"),
        "head mismatch must be reported: {error}"
    );

    let wrong_digest = "d".repeat(64);
    let digest_mismatch =
        parse_capture_manifest(&build_manifest(&head, &wrong_digest, &expected_shots));
    let error = validate_capture_manifest(
        &digest_mismatch,
        &head,
        &digest,
        &expected_shots,
        &provenance,
    )
    .expect_err("mismatched source digest must fail");
    assert!(
        error.contains("source_digest"),
        "digest mismatch must be reported: {error}"
    );

    let unverifiable_worktree = parse_capture_manifest(&build_capture_manifest(
        &head,
        &digest,
        &expected_shots,
        &provenance,
        &[("worktree_status", "git-unavailable-source-digest-verified")],
    ));
    let error = validate_capture_manifest(
        &unverifiable_worktree,
        &head,
        &digest,
        &expected_shots,
        &provenance,
    )
    .expect_err("unverifiable worktree must not satisfy the strict manifest");
    assert!(
        error.contains("worktree_status"),
        "unverifiable worktree must be reported: {error}"
    );
}

#[test]
fn capture_provenance_validates_event_head_merge_and_checkout_relations() {
    let merge = "5".repeat(40);
    let pr_head = "f".repeat(40);
    let pull_request = ProvenanceInput {
        event_name: "pull_request".to_string(),
        github_sha: merge.clone(),
        github_ref: "refs/pull/3/merge".to_string(),
        pr_head_sha: pr_head.clone(),
        explicit_merge_sha: String::new(),
    };
    let expected = expected_provenance(&pull_request, &merge).expect("valid pull_request");
    assert_eq!(expected.merge_sha, merge);
    assert_eq!(expected.pr_head_sha, pr_head);
    assert_ne!(
        expected.merge_sha, expected.pr_head_sha,
        "event PR head and synthetic merge must stay independent"
    );

    let mut reopened_pr = ProvenanceInput {
        pr_head_sha: String::new(),
        ..pull_request.clone()
    };
    let error = expected_provenance(&reopened_pr, &merge)
        .expect_err("pull_request without an event PR head must fail");
    assert!(
        error.contains("pull_request.head.sha"),
        "missing event PR head must be named: {error}"
    );
    reopened_pr.pr_head_sha = pr_head.clone();
    let error = expected_provenance(&reopened_pr, &pr_head)
        .expect_err("pull_request checkout must be the synthetic merge, not the PR head");
    assert!(
        error.contains("GITHUB_SHA") && error.contains("checkout HEAD"),
        "wrong checkout relation must be reported: {error}"
    );

    let digest = "b".repeat(64);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    let manifest = parse_capture_manifest(&build_capture_manifest(
        &merge,
        &digest,
        &expected_shots,
        &expected,
        &[],
    ));
    validate_capture_manifest(&manifest, &merge, &digest, &expected_shots, &expected)
        .expect("valid pull_request manifest");

    let folded_pr_head = parse_capture_manifest(&build_capture_manifest(
        &merge,
        &digest,
        &expected_shots,
        &expected,
        &[("pr_head_sha", &merge)],
    ));
    let error =
        validate_capture_manifest(&folded_pr_head, &merge, &digest, &expected_shots, &expected)
            .expect_err("self-supplied checkout head must not replace the event PR head");
    assert!(
        error.contains("pr_head_sha"),
        "mislabelled PR head must be reported: {error}"
    );
    let mislabelled_merge = parse_capture_manifest(&build_capture_manifest(
        &merge,
        &digest,
        &expected_shots,
        &expected,
        &[("merge_sha", &pr_head)],
    ));
    let error = validate_capture_manifest(
        &mislabelled_merge,
        &merge,
        &digest,
        &expected_shots,
        &expected,
    )
    .expect_err("event PR head must not be labelled as the merge SHA");
    assert!(
        error.contains("merge_sha"),
        "mislabelled merge SHA must be reported: {error}"
    );

    let push_head = "7".repeat(40);
    let push = ProvenanceInput {
        event_name: "push".to_string(),
        github_sha: push_head.clone(),
        github_ref: "refs/heads/multica/TSI-5405".to_string(),
        pr_head_sha: String::new(),
        explicit_merge_sha: String::new(),
    };
    let expected_push = expected_provenance(&push, &push_head).expect("valid push");
    assert_eq!(expected_push.github_sha, push_head);
    assert!(expected_push.merge_sha.is_empty());
    assert!(expected_push.pr_head_sha.is_empty());
    let push_manifest = parse_capture_manifest(&build_capture_manifest(
        &push_head,
        &digest,
        &expected_shots,
        &expected_push,
        &[],
    ));
    validate_capture_manifest(
        &push_manifest,
        &push_head,
        &digest,
        &expected_shots,
        &expected_push,
    )
    .expect("valid push manifest");

    let mislabelled_push = parse_capture_manifest(&build_capture_manifest(
        &push_head,
        &digest,
        &expected_shots,
        &expected_push,
        &[("merge_sha", &push_head)],
    ));
    let error = validate_capture_manifest(
        &mislabelled_push,
        &push_head,
        &digest,
        &expected_shots,
        &expected_push,
    )
    .expect_err("push GITHUB_SHA must not be recorded as a synthetic merge");
    assert!(
        error.contains("merge_sha"),
        "push merge mislabel must be reported: {error}"
    );
    let wrong_push_sha = ProvenanceInput {
        github_sha: pr_head.clone(),
        ..push.clone()
    };
    let error = expected_provenance(&wrong_push_sha, &push_head)
        .expect_err("push GITHUB_SHA must equal checkout HEAD");
    assert!(
        error.contains("must equal checkout HEAD"),
        "push checkout relation must be reported: {error}"
    );
}

#[test]
fn capture_script_rejects_unpinned_checkout_or_binary() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-provenance");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out").to_string_lossy().to_string();
    let run = |args: &[&str], build_sha: &str, source_digest: &str, mode: &str| {
        run_capture_script(
            &ScriptRun {
                repo: &repo,
                binary: &binary,
                log: &log,
                build_sha,
                source_digest,
                mode,
                merge_sha: None,
                pr_head_sha: None,
            },
            args,
        )
    };

    let valid = run(&["--head-sha", &head, &out], &head, &digest, "record");
    assert!(
        valid.status.success(),
        "matching build SHA and source digest must pass: {}",
        String::from_utf8_lossy(&valid.stderr)
    );

    let invalid = run(&["--head-sha", "abc", &out], &head, &digest, "record");
    assert!(!invalid.status.success());
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("40-character hexadecimal"),
        "short SHA was not rejected as malformed: {}",
        String::from_utf8_lossy(&invalid.stderr)
    );

    let other = "0".repeat(40);
    let mismatch = run(&["--head-sha", &other, &out], &head, &digest, "record");
    assert!(!mismatch.status.success());
    assert!(
        String::from_utf8_lossy(&mismatch.stderr).contains("does not match checkout HEAD"),
        "mismatched SHA was not rejected: {}",
        String::from_utf8_lossy(&mismatch.stderr)
    );

    let wrong_binary_sha = "1".repeat(40);
    let wrong_binary = run(
        &["--head-sha", &head, &out],
        &wrong_binary_sha,
        &digest,
        "record",
    );
    assert!(!wrong_binary.status.success());
    assert!(
        String::from_utf8_lossy(&wrong_binary.stderr).contains("binary build SHA"),
        "mismatched binary build SHA was not rejected: {}",
        String::from_utf8_lossy(&wrong_binary.stderr)
    );

    let wrong_digest = "f".repeat(64);
    let wrong_source = run(&["--head-sha", &head, &out], &head, &wrong_digest, "record");
    assert!(!wrong_source.status.success());
    assert!(
        String::from_utf8_lossy(&wrong_source.stderr).contains("binary source digest"),
        "mismatched binary source digest was not rejected: {}",
        String::from_utf8_lossy(&wrong_source.stderr)
    );

    std::fs::write(repo.join("dirty.txt"), b"uncommitted").expect("write dirty marker");
    let dirty = run(&["--head-sha", &head, &out], &head, &digest, "record");
    assert!(!dirty.status.success());
    assert!(
        String::from_utf8_lossy(&dirty.stderr).contains("checkout is dirty"),
        "dirty checkout was not rejected: {}",
        String::from_utf8_lossy(&dirty.stderr)
    );
    std::fs::remove_file(repo.join("dirty.txt")).expect("remove dirty marker");

    let untrusted = run_capture_script_with_env(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "record",
            merge_sha: None,
            pr_head_sha: None,
        },
        &["--head-sha", &head, &out],
        &[("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")],
    );
    assert!(
        untrusted.status.success(),
        "explicit git metadata must still verify a clean checkout under a foreign owner: {}",
        String::from_utf8_lossy(&untrusted.stderr)
    );
    let index = repo.join(".git/index");
    let index_backup = repo.join(".git/index.backup");
    std::fs::rename(&index, &index_backup).expect("set aside git index");
    std::fs::create_dir(&index).expect("replace git index with a directory");
    let unreadable = run(&["--head-sha", &head, &out], &head, &digest, "record");
    std::fs::remove_dir(&index).expect("remove invalid git index");
    std::fs::rename(&index_backup, &index).expect("restore git index");
    assert!(
        !unreadable.status.success(),
        "a git worktree whose status cannot be verified must fail strict capture"
    );
    assert!(
        String::from_utf8_lossy(&unreadable.stderr).contains("cannot verify a clean git worktree"),
        "unverifiable worktree was not rejected for the expected reason: {}",
        String::from_utf8_lossy(&unreadable.stderr)
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_fails_when_render_fails_or_produces_no_file() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-failures");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");

    let render_out = scratch.join("render-out").to_string_lossy().to_string();
    let failed = run_capture_script(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "fail",
            merge_sha: None,
            pr_head_sha: None,
        },
        &["--head-sha", &head, &render_out],
    );
    assert!(!failed.status.success());
    assert!(
        String::from_utf8_lossy(&failed.stderr).contains("luwe-shell failed for"),
        "renderer failure must fail the script: {}",
        String::from_utf8_lossy(&failed.stderr)
    );

    let missing_out = scratch.join("missing-out");
    let stale = missing_out.join("1280x800/light/ready.png");
    std::fs::create_dir_all(stale.parent().expect("stale parent")).expect("stale dir");
    std::fs::write(&stale, b"stale").expect("write stale screenshot");
    let missing_arg = missing_out.to_string_lossy().to_string();
    let missing = run_capture_script(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "no-file",
            merge_sha: None,
            pr_head_sha: None,
        },
        &["--head-sha", &head, &missing_arg],
    );
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("missing screenshot"),
        "missing PNG must fail the script: {}",
        String::from_utf8_lossy(&missing.stderr)
    );
    assert!(
        !stale.exists(),
        "stale screenshot must be removed before invoking the renderer"
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_passes_reduced_motion_only_to_the_reduced_motion_scenario() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-reduced-motion");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out");
    let out_arg = out.to_string_lossy().to_string();
    let output = run_capture_script(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "record",
            merge_sha: None,
            pr_head_sha: None,
        },
        &["--head-sha", &head, &out_arg],
    );
    assert!(
        output.status.success(),
        "core capture with fake renderer failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("captured 19 screenshots"),
        "unexpected capture summary: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let log_text = std::fs::read_to_string(&log).expect("read fake binary log");
    let lines: Vec<&str> = log_text.lines().collect();
    assert_eq!(
        lines.len(),
        19,
        "core set must invoke the renderer 19 times"
    );
    let reduced: Vec<&&str> = lines
        .iter()
        .filter(|line| line.contains("--scenario reduced-motion "))
        .collect();
    assert_eq!(reduced.len(), 1, "one reduced-motion capture expected");
    assert!(
        reduced[0].contains("--reduced-motion"),
        "reduced-motion capture must pass the real switch: {}",
        reduced[0]
    );
    for line in lines {
        if !line.contains("--scenario reduced-motion ") {
            assert!(
                !line.contains("--reduced-motion"),
                "only the reduced-motion scenario may enable the switch: {line}"
            );
        }
    }
    assert!(out.join("1280x800/light/reduced-motion.png").is_file());
    let manifest_text =
        std::fs::read_to_string(out.join("capture-manifest.tsv")).expect("read manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    validate_capture_manifest(
        &manifest,
        &head,
        &digest,
        &expected_shots,
        &local_provenance(),
    )
    .unwrap_or_else(|error| panic!("capture manifest invalid: {error}"));

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_manifest_keeps_merge_sha_separate_from_rendered_head() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-manifest");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out");
    let out_arg = out.to_string_lossy().to_string();
    let merge = "9".repeat(40);
    let output = run_capture_script(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "record",
            merge_sha: Some(&merge),
            pr_head_sha: Some(&head),
        },
        &["--head-sha", &head, &out_arg],
    );
    assert!(
        output.status.success(),
        "core capture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest_text =
        std::fs::read_to_string(out.join("capture-manifest.tsv")).expect("read manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    let input = ProvenanceInput {
        event_name: String::new(),
        github_sha: String::new(),
        github_ref: String::new(),
        pr_head_sha: head.clone(),
        explicit_merge_sha: merge.clone(),
    };
    let expected = expected_provenance(&input, &head).expect("explicit local provenance");
    validate_capture_manifest(&manifest, &head, &digest, &expected_shots, &expected)
        .unwrap_or_else(|error| panic!("capture manifest invalid: {error}"));
    assert_eq!(
        manifest.fields.get("merge_sha").map(String::as_str),
        Some(merge.as_str())
    );
    assert_eq!(
        manifest.fields.get("pr_head_sha").map(String::as_str),
        Some(head.as_str())
    );
    assert_eq!(
        manifest.fields.get("checkout_head").map(String::as_str),
        Some(head.as_str())
    );
    assert_eq!(
        manifest.fields.get("binary_build_sha").map(String::as_str),
        Some(head.as_str())
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_records_pull_request_head_separately_from_merge_and_checkout() {
    let (repo, merge) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-pull-request");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out");
    let out_arg = out.to_string_lossy().to_string();
    let pr_head = "1".repeat(40);
    let run = ScriptRun {
        repo: &repo,
        binary: &binary,
        log: &log,
        build_sha: &merge,
        source_digest: &digest,
        mode: "record",
        merge_sha: None,
        pr_head_sha: Some(&pr_head),
    };
    let output = run_capture_script_with_env(
        &run,
        &["--head-sha", &merge, &out_arg],
        &[
            ("LUWE_SHELL_GITHUB_EVENT_NAME", "pull_request"),
            ("LUWE_SHELL_GITHUB_SHA", &merge),
            ("LUWE_SHELL_GITHUB_REF", "refs/pull/3/merge"),
        ],
    );
    assert!(
        output.status.success(),
        "pull_request capture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest_text =
        std::fs::read_to_string(out.join("capture-manifest.tsv")).expect("read manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    let input = ProvenanceInput {
        event_name: "pull_request".to_string(),
        github_sha: merge.clone(),
        github_ref: "refs/pull/3/merge".to_string(),
        pr_head_sha: pr_head.clone(),
        explicit_merge_sha: String::new(),
    };
    let expected = expected_provenance(&input, &merge).expect("pull_request provenance");
    validate_capture_manifest(&manifest, &merge, &digest, &expected_shots, &expected)
        .unwrap_or_else(|error| panic!("pull_request manifest invalid: {error}"));
    assert_eq!(manifest.fields["github_event_name"], "pull_request");
    assert_eq!(manifest.fields["github_sha"], merge);
    assert_eq!(manifest.fields["merge_sha"], merge);
    assert_eq!(manifest.fields["checkout_head"], merge);
    assert_eq!(manifest.fields["binary_build_sha"], merge);
    assert_eq!(manifest.fields["pr_head_sha"], pr_head);
    assert_eq!(manifest.fields["github_ref"], "refs/pull/3/merge");
    assert_ne!(
        manifest.fields["pr_head_sha"], manifest.fields["checkout_head"],
        "the event PR head must remain independent from the checked-out synthetic merge"
    );

    let wrong_merge = "2".repeat(40);
    let mismatch = run_capture_script_with_env(
        &run,
        &["--head-sha", &merge, &out_arg],
        &[
            ("LUWE_SHELL_GITHUB_EVENT_NAME", "pull_request"),
            ("LUWE_SHELL_GITHUB_SHA", &wrong_merge),
        ],
    );
    assert!(
        !mismatch.status.success(),
        "pull_request GITHUB_SHA not matching the checkout must fail"
    );
    assert!(
        String::from_utf8_lossy(&mismatch.stderr).contains("does not match synthetic merge"),
        "wrong synthetic merge must be reported: {}",
        String::from_utf8_lossy(&mismatch.stderr)
    );

    let missing_pr_head = ScriptRun {
        pr_head_sha: None,
        ..run
    };
    let missing = run_capture_script_with_env(
        &missing_pr_head,
        &["--head-sha", &merge, &out_arg],
        &[
            ("LUWE_SHELL_GITHUB_EVENT_NAME", "pull_request"),
            ("LUWE_SHELL_GITHUB_SHA", &merge),
        ],
    );
    assert!(
        !missing.status.success(),
        "pull_request capture without the event PR head must fail"
    );
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("requires the event PR head SHA"),
        "missing event PR head must be reported: {}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_does_not_label_push_github_sha_as_merge() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-push");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out");
    let out_arg = out.to_string_lossy().to_string();
    let run = ScriptRun {
        repo: &repo,
        binary: &binary,
        log: &log,
        build_sha: &head,
        source_digest: &digest,
        mode: "record",
        merge_sha: None,
        pr_head_sha: None,
    };
    let output = run_capture_script_with_env(
        &run,
        &["--head-sha", &head, &out_arg],
        &[
            ("LUWE_SHELL_GITHUB_EVENT_NAME", "push"),
            ("LUWE_SHELL_GITHUB_SHA", &head),
            ("LUWE_SHELL_GITHUB_REF", "refs/heads/multica/TSI-5405"),
        ],
    );
    assert!(
        output.status.success(),
        "push capture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest_text =
        std::fs::read_to_string(out.join("capture-manifest.tsv")).expect("read manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    let input = ProvenanceInput {
        event_name: "push".to_string(),
        github_sha: head.clone(),
        github_ref: "refs/heads/multica/TSI-5405".to_string(),
        pr_head_sha: String::new(),
        explicit_merge_sha: String::new(),
    };
    let expected = expected_provenance(&input, &head).expect("push provenance");
    validate_capture_manifest(&manifest, &head, &digest, &expected_shots, &expected)
        .unwrap_or_else(|error| panic!("push manifest invalid: {error}"));
    assert_eq!(manifest.fields["github_event_name"], "push");
    assert_eq!(manifest.fields["github_sha"], head);
    assert_eq!(manifest.fields["checkout_head"], head);
    assert_eq!(manifest.fields["merge_sha"], "");
    assert_eq!(manifest.fields["pr_head_sha"], "");

    let other = "3".repeat(40);
    let mismatch = run_capture_script_with_env(
        &run,
        &["--head-sha", &head, &out_arg],
        &[
            ("LUWE_SHELL_GITHUB_EVENT_NAME", "push"),
            ("LUWE_SHELL_GITHUB_SHA", &other),
        ],
    );
    assert!(!mismatch.status.success());
    assert!(
        String::from_utf8_lossy(&mismatch.stderr).contains("does not match GITHUB_SHA"),
        "push GITHUB_SHA mismatch must be reported: {}",
        String::from_utf8_lossy(&mismatch.stderr)
    );

    let mislabelled = run_capture_script_with_env(
        &ScriptRun {
            pr_head_sha: None,
            merge_sha: Some(&head),
            ..run
        },
        &["--head-sha", &head, &out_arg],
        &[("LUWE_SHELL_GITHUB_EVENT_NAME", "push")],
    );
    assert!(!mislabelled.status.success());
    assert!(
        String::from_utf8_lossy(&mislabelled.stderr)
            .contains("must not label a synthetic merge SHA"),
        "push merge mislabel must be reported: {}",
        String::from_utf8_lossy(&mislabelled.stderr)
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn capture_script_full_matrix_matches_documented_count() {
    let (repo, head) = init_script_repo();
    let digest = checkout_source_digest(&repo);
    let scratch = temp_dir("script-full-count");
    std::fs::create_dir_all(&scratch).expect("create scratch dir");
    let binary = write_fake_binary(&scratch);
    let log = scratch.join("args.log");
    let out = scratch.join("out");
    let out_arg = out.to_string_lossy().to_string();
    let output = run_capture_script(
        &ScriptRun {
            repo: &repo,
            binary: &binary,
            log: &log,
            build_sha: &head,
            source_digest: &digest,
            mode: "record",
            merge_sha: None,
            pr_head_sha: None,
        },
        &["--full", "--head-sha", &head, &out_arg],
    );
    assert!(
        output.status.success(),
        "full capture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("captured 56 screenshots"),
        "unexpected full capture summary: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let log_text = std::fs::read_to_string(&log).expect("read fake binary log");
    let lines: Vec<&str> = log_text.lines().collect();
    assert_eq!(lines.len(), 56, "full matrix must capture 56 screenshots");
    let mut scenarios = HashSet::new();
    for line in &lines {
        let mut parts = line.split_whitespace();
        while let Some(part) = parts.next() {
            if part == "--scenario" {
                scenarios.insert(parts.next().expect("scenario value").to_string());
            }
        }
    }
    assert_eq!(scenarios.len(), 20, "full matrix must cover 20 scenarios");

    let help = Command::new("bash")
        .arg(repo.join("scripts/capture-visual-26h2.sh"))
        .arg("--help")
        .output()
        .expect("run capture help");
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(
        help_text.contains("56 screenshots, 20 scenarios"),
        "capture help must match the full matrix: {help_text}"
    );

    let _ = std::fs::remove_dir_all(&repo);
    let _ = std::fs::remove_dir_all(&scratch);
}
