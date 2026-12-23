//! Shell 2.0 capture entry-point acceptance.
//!
//! Replaces the legacy 26H2 visual capture tests: the frozen reference is the
//! 2.0 default assembly (`modules.md` §4.1, C-210..C-217 and
//! `usage/prototype.md`), not the 26H2 prototype shots. The strict gate binds
//! the captured checkout, the binary build stamp and the event provenance to
//! separate sources so a mislabeled run is rejected instead of self-certifying.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, Once};
use std::time::{SystemTime, UNIX_EPOCH};

use gtk4::prelude::*;

static GUI_LOCK: Mutex<()> = Mutex::new(());
static GTK_INIT: Once = Once::new();

fn temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_nanos();
    std::env::temp_dir().join(format!(
        "luwe-shell2-{label}-{}-{nanos}",
        std::process::id()
    ))
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("resolve repository root")
}

fn repo_script() -> PathBuf {
    repo_root().join("scripts/capture-visual-shell2.sh")
}

fn display_available() -> bool {
    if std::env::var_os("DISPLAY").is_some() {
        return true;
    }
    if std::env::var_os("LUWE_SHELL_REQUIRE_DISPLAY").is_some() {
        panic!("a display is required for the Shell 2.0 visual acceptance test");
    }
    eprintln!("skipping Shell 2.0 visual acceptance test: no DISPLAY");
    false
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

fn init_gtk() {
    GTK_INIT.call_once(|| {
        gtk4::init().expect("GTK 4 must initialize under the virtual display");
    });
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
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
    for (relative, path) in &files {
        stream.extend_from_slice(relative.as_bytes());
        stream.push(b'\n');
        if let Ok(bytes) = std::fs::read(path) {
            stream.extend_from_slice(&bytes);
        }
        stream.push(0);
    }
    sha256_hex(&stream)
}

#[derive(Debug, PartialEq, Eq)]
enum HeadProvenance {
    Commit(String),
    Unavailable(String),
}

fn probe_head_with_env(root: &Path, envs: &[(&str, &str)]) -> HeadProvenance {
    let output = match Command::new("git")
        .current_dir(root)
        .env("LC_ALL", "C")
        .envs(envs.iter().copied())
        .arg("-c")
        .arg(format!("safe.directory={}", root.display()))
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
    let trimmed = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let normalized = trimmed.to_ascii_lowercase();
    if is_full_sha(&normalized) {
        HeadProvenance::Commit(normalized)
    } else {
        HeadProvenance::Unavailable(format!(
            "git rev-parse HEAD did not return a 40-character hexadecimal SHA: {trimmed:?}"
        ))
    }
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

#[allow(dead_code)]
#[derive(Debug)]
struct ResolvedHead {
    sha: String,
    via: &'static str,
    git_error: Option<String>,
}

fn resolve_checkout_head(root: &Path) -> Result<ResolvedHead, String> {
    match probe_head_with_env(root, &[]) {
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

/// The strict capture gate binds the binary to this checkout from two
/// independent sources: the build stamp recorded when the binary was
/// compiled, and the checkout head plus source digest re-read now. A dirty or
/// mismatched binary is rejected instead of pinning its own claim.
fn strict_capture_preconditions(
    root: &Path,
    build_sha: &str,
    source_digest: &str,
) -> Result<(String, String), String> {
    let head = resolve_checkout_head(root)?;
    if build_sha != head.sha {
        return Err(format!(
            "binary build SHA {build_sha:?} does not match verified checkout head {:?} (via {})",
            head.sha, head.via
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProvenanceInput {
    event_name: String,
    github_sha: String,
    github_ref: String,
    pr_head_sha: String,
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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ExpectedProvenance {
    event_name: String,
    github_sha: String,
    github_ref: String,
    pr_head_sha: String,
}

/// The event payload is recorded as its own provenance source: the checkout
/// head is never copied from the payload, and a payload that does not fit its
/// event shape is rejected.
fn expected_provenance(input: &ProvenanceInput, head: &str) -> Result<ExpectedProvenance, String> {
    if !is_full_sha(head) {
        return Err(format!("captured checkout head {head:?} is not a full SHA"));
    }
    match input.event_name.as_str() {
        "pull_request" => {
            if !is_full_sha(&input.pr_head_sha) {
                return Err(format!(
                    "pull_request capture requires the event PR head from pull_request.head.sha, got {:?}",
                    input.pr_head_sha
                ));
            }
            if is_full_sha(&input.github_sha) && input.github_sha.to_ascii_lowercase() != head {
                return Err(format!(
                    "pull_request GITHUB_SHA {:?} must equal checkout HEAD {head:?}",
                    input.github_sha
                ));
            }
            Ok(ExpectedProvenance {
                event_name: input.event_name.clone(),
                github_sha: input.github_sha.clone(),
                github_ref: input.github_ref.clone(),
                pr_head_sha: input.pr_head_sha.clone(),
            })
        }
        "push" => {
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
            })
        }
        "" => Ok(ExpectedProvenance {
            event_name: String::new(),
            github_sha: input.github_sha.clone(),
            github_ref: input.github_ref.clone(),
            pr_head_sha: input.pr_head_sha.clone(),
        }),
        other => Err(format!(
            "unsupported GitHub event {other:?} for strict capture provenance"
        )),
    }
}

struct CaptureManifest {
    fields: BTreeMap<String, String>,
    shots: Vec<String>,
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
        ("format", "luwe-shell-visual-shell2-v2".to_string()),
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

/// The affected 2.0 surfaces: the C-216 editor and Playground at their
/// recommended and narrow frames, the C-213 quick-settings root (normal
/// six-card, compact single-column, all-missing placeholder, dark face),
/// AC-203 launcher home, AC-205 notification center, C-208 output recovery,
/// the C-210 narrow taskbar tier and the reduced-motion variant of the
/// formal Ready desktop.
const CORE_SHOTS: &[(&str, u32, u32)] = &[
    ("1280x800/light/shell2-editor.png", 1280, 800),
    ("1120x720/light/shell2-playground.png", 1120, 720),
    ("1112x712/light/shell2-editor.png", 1112, 712),
    ("952x632/light/shell2-playground.png", 952, 632),
    ("640x480/light/quick-settings.png", 640, 480),
    ("640x480/dark/quick-settings.png", 640, 480),
    ("376x512/light/quick-settings.png", 376, 512),
    ("376x512/light/quick-settings-bottom.png", 376, 512),
    ("384x512/light/quick-settings.png", 384, 512),
    ("640x480/light/launcher-home.png", 640, 480),
    ("640x480/light/notifications.png", 640, 480),
    ("384x512/light/shell2-quick-missing.png", 384, 512),
    ("1280x800/light/shell2-output-recovery.png", 1280, 800),
    ("1280x800/dark/shell2-output-recovery.png", 1280, 800),
    ("488x480/light/taskbar-overflow.png", 488, 480),
    ("1280x800/light/ready.png", 1280, 800),
    ("1280x800/light/reduced-motion.png", 1280, 800),
];

struct RgbImage {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 3]>,
}

impl RgbImage {
    fn count_close(&self, expected: [u8; 3], max_distance: u32) -> usize {
        self.pixels
            .iter()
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

fn load_rgb(path: &Path) -> RgbImage {
    init_gtk();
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

// Fixed 2.0 theme tokens (theme.rs): the light and dark window backgrounds
// the quick-settings overlay renders on.
const LIGHT_WINDOW: [u8; 3] = [230, 237, 248];
const DARK_WINDOW: [u8; 3] = [21, 27, 41];

/// The dark quick-settings shot must re-theme the surface, and the reduced
/// motion variant must keep the Ready layout below the caption bar: the
/// transition tokens change, the rendered content does not.
fn assert_theme_and_motion_content(dir: &Path) {
    let light = load_rgb(&dir.join("640x480/light/quick-settings.png"));
    let dark = load_rgb(&dir.join("640x480/dark/quick-settings.png"));
    assert_ne!(
        light.pixels, dark.pixels,
        "dark quick settings must re-theme the rendered surface"
    );
    assert!(
        light.count_close(LIGHT_WINDOW, 24) > 20_000,
        "light quick settings must render the light window background"
    );
    assert!(
        dark.count_close(DARK_WINDOW, 24) > 20_000,
        "dark quick settings must render the dark window background"
    );

    let light_recovery = load_rgb(&dir.join("1280x800/light/shell2-output-recovery.png"));
    let dark_recovery = load_rgb(&dir.join("1280x800/dark/shell2-output-recovery.png"));
    assert_ne!(
        light_recovery.pixels, dark_recovery.pixels,
        "dark output recovery must re-theme the rendered surface"
    );

    let ready = load_rgb(&dir.join("1280x800/light/ready.png"));
    let reduced = load_rgb(&dir.join("1280x800/light/reduced-motion.png"));
    assert!(
        ready.rows_equal_below(&reduced, 32),
        "reduced-motion content below the caption must render identically to the formal desktop"
    );
}

fn is_card_white(pixel: [u8; 3]) -> bool {
    pixel
        .iter()
        .map(|&channel| (i32::from(channel) - 255).unsigned_abs())
        .sum::<u32>()
        <= 24
}

fn white_runs_vertical(
    image: &RgbImage,
    x: usize,
    top: usize,
    bottom: usize,
) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for y in top..bottom.min(image.height) {
        let white = is_card_white(image.pixels[y * image.width + x]);
        if white {
            if start.is_none() {
                start = Some(y);
            }
        } else if let Some(run_start) = start.take() {
            runs.push((run_start, y));
        }
    }
    if let Some(run_start) = start {
        runs.push((run_start, bottom.min(image.height)));
    }
    runs
}

fn white_runs_horizontal(
    image: &RgbImage,
    y: usize,
    left: usize,
    right: usize,
) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start = None;
    for x in left..right.min(image.width) {
        let white = is_card_white(image.pixels[y * image.width + x]);
        if white {
            if start.is_none() {
                start = Some(x);
            }
        } else if let Some(run_start) = start.take() {
            runs.push((run_start, x));
        }
    }
    if let Some(run_start) = start {
        runs.push((run_start, right.min(image.width)));
    }
    runs
}

/// AC-204/C-213: the same six-card root renders a single 240 px column at
/// 376×512 (four cards fully visible, the fifth clipped, the sixth reachable
/// after scrolling) and two 176 px columns at 384×512. The screenshot
/// caption occupies the top of the 512 px frame, so card runs are measured
/// below it rather than at the logical root origin.
fn assert_quick_root_narrow_content(dir: &Path) {
    let narrow = load_rgb(&dir.join("376x512/light/quick-settings.png"));
    assert_eq!((narrow.width, narrow.height), (376, 512));
    let columns = white_runs_horizontal(&narrow, 44, 0, narrow.width);
    assert_eq!(
        columns.len(),
        1,
        "376×512 must render the six-card root in a single column: {columns:?}"
    );
    let (left, right) = columns[0];
    assert!(
        (225..=245).contains(&(right - left)),
        "single-column card keeps its 240 px width, got {}",
        right - left
    );
    assert!(
        left >= 60 && right <= 316,
        "single-column card is centered inside the 352 px content area: {left}..{right}"
    );
    let rows = white_runs_vertical(&narrow, 300, 0, narrow.height);
    assert_eq!(
        rows.len(),
        5,
        "376×512 shows four full cards plus the clipped fifth card: {rows:?}"
    );
    assert!(
        (33..=40).contains(&rows[0].0),
        "content starts below the caption and 12 px padding: {rows:?}"
    );
    for row in &rows[..4] {
        assert!(
            (92..=98).contains(&(row.1 - row.0)),
            "single-column card height stays at 96 px: {row:?}"
        );
    }
    assert!(
        (497..=502).contains(&rows[4].1) && rows[4].1 - rows[4].0 < 90,
        "the fifth card is clipped by the scroll viewport: {rows:?}"
    );

    let bottom = load_rgb(&dir.join("376x512/light/quick-settings-bottom.png"));
    assert_eq!((bottom.width, bottom.height), (376, 512));
    let scrolled = white_runs_vertical(&bottom, 300, 0, bottom.height);
    assert_eq!(
        scrolled.len(),
        5,
        "scrolled 376×512 still shows five card rows: {scrolled:?}"
    );
    assert!(
        (32..=40).contains(&scrolled[0].0) && scrolled[0].1 - scrolled[0].0 < 80,
        "scrolling to the bottom clips the first card at the top: {scrolled:?}"
    );
    let capture = scrolled[4];
    assert!(
        (92..=98).contains(&(capture.1 - capture.0)),
        "the capture card is fully visible after scrolling to the bottom: {capture:?}"
    );
    assert!(
        (400..=410).contains(&capture.0) && (495..=502).contains(&capture.1),
        "the capture card ends inside the scroll viewport: {capture:?}"
    );

    let wide = load_rgb(&dir.join("384x512/light/quick-settings.png"));
    assert_eq!((wide.width, wide.height), (384, 512));
    let columns = white_runs_horizontal(&wide, 44, 0, wide.width);
    assert_eq!(
        columns.len(),
        2,
        "384×512 must use the two-column tier: {columns:?}"
    );
    for column in &columns {
        assert!(
            (165..=180).contains(&(column.1 - column.0)),
            "two-column cards keep their 176 px width: {column:?}"
        );
    }
    assert!(
        columns[1].0 - columns[0].1 >= 6,
        "two-column cards keep the 8 px gap: {columns:?}"
    );
    let rows = white_runs_vertical(&wide, 150, 0, wide.height);
    assert_eq!(
        rows.len(),
        3,
        "two columns produce three card rows: {rows:?}"
    );
    assert!(
        (33..=40).contains(&rows[0].0) && (495..=502).contains(&rows[2].1),
        "all three rows fit the viewport without scrolling: {rows:?}"
    );
    for row in &rows {
        assert!(
            (135..=160).contains(&(row.1 - row.0)),
            "two-column cards share the available row height: {row:?}"
        );
    }
}

#[test]
fn capture_entry_point_renders_the_shell2_core_matrix() {
    if !display_available() {
        return;
    }
    let _guard = GUI_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    init_gtk();
    let root = repo_root();
    let binary = env!("CARGO_BIN_EXE_luwe-shell");
    let build_sha = query_binary_flag(binary, "--build-sha");
    let binary_digest = query_binary_flag(binary, "--source-digest");
    let (head, digest) = strict_capture_preconditions(&root, &build_sha, &binary_digest)
        .unwrap_or_else(|error| panic!("strict Shell 2.0 capture gate failed: {error}"));
    eprintln!(
        "strict Shell 2.0 capture gate: strict=true checkout={head} binary={build_sha} source_digest={digest}"
    );

    let provenance_input = ProvenanceInput::from_env();
    let expected = expected_provenance(&provenance_input, &head)
        .unwrap_or_else(|error| panic!("strict Shell 2.0 capture provenance invalid: {error}"));

    // CI injects a persistent directory so the provenance upload has real
    // files; locally the capture stays in a private temp directory.
    let persistent_dir = std::env::var_os("LUWE_SHELL_CAPTURE_DIR").map(|value| {
        let path = PathBuf::from(value);
        if path.is_absolute() {
            path
        } else {
            root.join(path)
        }
    });
    let dir = persistent_dir.clone().unwrap_or_else(|| temp_dir("visual"));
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
            (*width, *height),
            "{relative} rendered at the wrong geometry"
        );
    }

    let manifest_text =
        std::fs::read_to_string(dir.join("capture-manifest.tsv")).expect("read capture manifest");
    let manifest = parse_capture_manifest(&manifest_text);
    let expected_shots: Vec<&str> = CORE_SHOTS
        .iter()
        .map(|(relative, _, _)| *relative)
        .collect();
    validate_capture_manifest(&manifest, &head, &digest, &expected_shots, &expected)
        .unwrap_or_else(|error| panic!("capture manifest invalid: {error}"));

    assert_theme_and_motion_content(&dir);
    assert_quick_root_narrow_content(&dir);

    if persistent_dir.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn shell2_scenarios_are_registered_in_the_acceptance_entry() {
    let output = Command::new(env!("CARGO_BIN_EXE_luwe-shell"))
        .arg("--list-scenarios")
        .output()
        .expect("list scenarios");
    let scenarios = String::from_utf8(output.stdout).expect("scenario list is UTF-8");
    for name in [
        "shell2-editor",
        "shell2-playground",
        "shell2-quick-missing",
        "shell2-output-recovery",
    ] {
        assert!(
            scenarios.lines().any(|line| line == name),
            "scenario {name} must be registered"
        );
    }
}
