#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Capture LUWE Shell 2.0 default-assembly screenshots.

Usage: scripts/capture-visual-shell2.sh [options] [output-dir]

Options:
  --head-sha <sha>   Full 40-hex SHA of the clean checkout to capture
                     (default: git rev-parse HEAD); must match HEAD
  --full             Capture the full matrix (core + extra theme faces)
  -h, --help         Show this help

The default core capture set renders the 2.0 surfaces affected by the frozen
default assembly: the settings editor and Playground (C-216/AC-207), the
quick-settings root cards including the 376×512 single-column and 384×512
two-column tiers and all-missing placeholder (C-213/AC-204), the launcher
home (AC-203), the notification center (AC-205), the narrow taskbar tier
(C-210), output disconnect/reconnect recovery (C-208/AC-208) and the
reduced-motion variant of the formal desktop. The default output directory is
docs/visual-shell2/shots. Without DISPLAY the script re-executes itself under
xvfb-run. Set LUWE_SHELL_BIN to reuse a prebuilt binary built from exactly
the same clean checkout; the strict gate rejects a binary whose build stamp
or source digest does not match the checkout.
EOF
}

output_dir="docs/visual-shell2/shots"
head_sha=""
full=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --head-sha)
      if [[ $# -lt 2 ]]; then
        echo "capture-visual-shell2: --head-sha requires a value" >&2
        exit 2
      fi
      head_sha="$2"
      shift 2
      ;;
    --full)
      full=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      echo "capture-visual-shell2: unknown option $1" >&2
      exit 2
      ;;
    *)
      output_dir="$1"
      shift
      ;;
  esac
done

project_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$project_root"

# CI containers run as a different uid than the checkout owner, and the
# checkout action's temporary safe.directory does not outlive its step.
git_safe() {
  git -c safe.directory="$project_root" "$@"
}

resolve_git_dir() {
  local git_dir=""
  if [[ -d .git ]]; then
    git_dir=".git"
  elif [[ -f .git ]]; then
    local pointer
    pointer="$(tr -d '\r\n' < .git)"
    if [[ "$pointer" == gitdir:* ]]; then
      git_dir="${pointer#gitdir:}"
      git_dir="${git_dir# }"
      [[ "$git_dir" = /* ]] || git_dir="$PWD/$git_dir"
    fi
  fi
  [[ -n "$git_dir" && -d "$git_dir" ]] || return 1
  printf '%s' "$git_dir"
}

resolve_checkout_head() {
  local current=""
  if current="$(git_safe rev-parse --verify HEAD 2>/dev/null)"; then
    printf '%s' "$current"
    return 0
  fi
  local git_dir=""
  git_dir="$(resolve_git_dir)" || return 1
  [[ -f "$git_dir/HEAD" ]] || return 1
  local head
  head="$(tr -d '\r\n' < "$git_dir/HEAD")"
  if [[ "$head" =~ ^[0-9a-fA-F]{40}$ ]]; then
    printf '%s' "${head,,}"
    return 0
  fi
  if [[ "$head" == ref:\ * ]]; then
    local ref="${head#ref: }"
    ref="${ref% }"
    if [[ -f "$git_dir/$ref" ]]; then
      local sha
      sha="$(tr -d '\r\n' < "$git_dir/$ref")"
      if [[ "$sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
        printf '%s' "${sha,,}"
        return 0
      fi
    fi
    if [[ -f "$git_dir/packed-refs" ]]; then
      local sha
      sha="$(awk -v r="$ref" '!/^#/ && !/^\^\^/ && !/^\^/ && $2==r {print $1; exit}' "$git_dir/packed-refs")"
      if [[ "$sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
        printf '%s' "${sha,,}"
        return 0
      fi
    fi
  fi
  return 1
}

# Provenance comes from two independent sources: the verified git
# checkout, and the event payload the workflow injects (recorded as its own
# field, never copied into the checkout head). The binary must re-report the
# same checkout head and source digest or the capture is rejected.
event_name="${LUWE_SHELL_GITHUB_EVENT_NAME:-${GITHUB_EVENT_NAME:-}}"
github_sha="${LUWE_SHELL_GITHUB_SHA:-${GITHUB_SHA:-}}"
github_ref="${LUWE_SHELL_GITHUB_REF:-${GITHUB_REF:-}}"
pr_head_sha="${LUWE_SHELL_PR_HEAD_SHA:-}"

checkout_head="$(resolve_checkout_head || true)"
if [[ -z "$checkout_head" ]]; then
  echo "capture-visual-shell2: cannot read checkout HEAD from git or .git metadata" >&2
  exit 2
fi
checkout_head="$(printf '%s' "$checkout_head" | tr 'A-F' 'a-f')"
if [[ ! "$checkout_head" =~ ^[0-9a-f]{40}$ ]]; then
  echo "capture-visual-shell2: checkout HEAD $checkout_head is not a full SHA" >&2
  exit 2
fi

if ! git_dir="$(resolve_git_dir)"; then
  echo "capture-visual-shell2: cannot locate git metadata; strict capture requires a git-verifiable checkout" >&2
  exit 2
fi
if ! status_output="$(git_safe --git-dir="$git_dir" --work-tree="$project_root" status --porcelain --untracked-files=all 2>/dev/null)"; then
  echo "capture-visual-shell2: cannot verify a clean git worktree; strict capture requires a git-verifiable checkout" >&2
  exit 2
fi
if [[ -n "$status_output" ]]; then
  echo "capture-visual-shell2: checkout is dirty; commit or clean changes before capturing" >&2
  exit 2
fi
worktree_status="git-verified-clean"

if [[ -z "$head_sha" ]]; then
  head_sha="$checkout_head"
fi
head_sha="$(printf '%s' "$head_sha" | tr 'A-F' 'a-f')"
if [[ ! "$head_sha" =~ ^[0-9a-f]{40}$ ]]; then
  echo "capture-visual-shell2: --head-sha must be a full 40-character hexadecimal SHA" >&2
  exit 2
fi
if [[ "$checkout_head" != "$head_sha" ]]; then
  echo "capture-visual-shell2: --head-sha $head_sha does not match checkout HEAD $checkout_head" >&2
  exit 2
fi

source_digest() {
  # Byte-exact reimplementation of build.rs source_inputs: relative path,
  # newline, file bytes, NUL — sha256 over the concatenated stream. Python is
  # required because shell command substitution strips NUL bytes.
  python3 - <<'PY'
import hashlib, os

files = []
for relative in [
    "Cargo.toml",
    "Cargo.lock",
    "crates/luwe-shell/Cargo.toml",
    "crates/luwe-shell/build.rs",
    "crates/luwe-shell-core/Cargo.toml",
]:
    if os.path.isfile(relative):
        files.append(relative)
for directory in ["crates/luwe-shell/src", "crates/luwe-shell-core/src"]:
    if os.path.isdir(directory):
        for base, _, names in os.walk(directory):
            for name in names:
                files.append(os.path.join(base, name))
files.sort()
stream = bytearray()
for relative in files:
    stream += relative.replace(os.sep, "/").encode()
    stream += b"\n"
    with open(relative, "rb") as handle:
        stream += handle.read()
    stream += b"\0"
print(hashlib.sha256(bytes(stream)).hexdigest())
PY
}

checkout_digest="$(source_digest)"

case "$event_name" in
  pull_request)
    if [[ ! "$pr_head_sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
      echo "capture-visual-shell2: pull_request capture requires the event PR head" >&2
      exit 2
    fi
    if [[ -n "$github_sha" && "${github_sha,,}" != "$checkout_head" ]]; then
      echo "capture-visual-shell2: pull_request GITHUB_SHA $github_sha must equal checkout HEAD $checkout_head" >&2
      exit 2
    fi
    ;;
  push)
    if [[ -n "$pr_head_sha" ]]; then
      echo "capture-visual-shell2: push capture must not carry a PR head SHA" >&2
      exit 2
    fi
    if [[ -n "$github_sha" && "${github_sha,,}" != "$checkout_head" ]]; then
      echo "capture-visual-shell2: push GITHUB_SHA $github_sha must equal checkout HEAD $checkout_head" >&2
      exit 2
    fi
    ;;
  "") ;;
  *)
    echo "capture-visual-shell2: unsupported GitHub event $event_name" >&2
    exit 2
    ;;
esac

if [[ -z "${DISPLAY:-}" && "${LUWE_SHELL_CAPTURE_XVFB:-0}" != "1" ]]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    reexec=(--head-sha "$head_sha")
    if [[ "$full" -eq 1 ]]; then
      reexec+=(--full)
    fi
    exec xvfb-run -a -s "-screen 0 1920x1200x24" \
      env LUWE_SHELL_CAPTURE_XVFB=1 "$0" "${reexec[@]}" "$output_dir"
  fi
  echo "capture-visual-shell2: DISPLAY is unset and xvfb-run is unavailable" >&2
  exit 1
fi

binary="${LUWE_SHELL_BIN:-$project_root/target/debug/luwe-shell}"
if [[ ! -x "$binary" ]]; then
  echo "capture-visual-shell2: build luwe-shell first (cargo build -p luwe-shell)" >&2
  exit 1
fi

binary_build_sha="$("$binary" --build-sha)"
binary_source_digest="$("$binary" --source-digest)"
if [[ "$binary_build_sha" != "$checkout_head" ]]; then
  echo "capture-visual-shell2: binary build SHA $binary_build_sha does not match checkout HEAD $checkout_head" >&2
  exit 2
fi
if [[ "$binary_source_digest" != "$checkout_digest" ]]; then
  echo "capture-visual-shell2: binary source digest does not match the checkout source digest" >&2
  exit 2
fi

captured=0
manifest_entries=()

capture() {
  local scenario="$1"
  local width="$2"
  local height="$3"
  local theme="$4"
  shift 4
  local name="$scenario"
  if [[ "${1:-}" == "--as" ]]; then
    if [[ $# -lt 2 ]]; then
      echo "capture-visual-shell2: --as requires an output name" >&2
      exit 2
    fi
    name="$2"
    shift 2
  fi
  local destination="$output_dir/${width}x${height}/${theme}"
  local produced="$destination/$scenario.png"
  local rendered="$destination/$name.png"
  mkdir -p "$destination"
  rm -f "$rendered"
  if [[ "$produced" != "$rendered" ]]; then
    rm -f "$produced"
  fi
  if ! "$binary" \
      --scenario "$scenario" \
      --width "$width" \
      --height "$height" \
      --theme "$theme" \
      --screenshot-dir "$destination" \
      --head-sha "$head_sha" "$@" >/dev/null; then
    echo "capture-visual-shell2: luwe-shell failed for $scenario ${width}x${height} $theme" >&2
    exit 1
  fi
  if [[ "$produced" != "$rendered" ]]; then
    mv "$produced" "$rendered"
  fi
  if [[ ! -s "$rendered" ]]; then
    echo "capture-visual-shell2: missing screenshot $rendered" >&2
    exit 1
  fi
  captured=$((captured + 1))
  manifest_entries+=("${width}x${height}/${theme}/${name}.png")
}

capture_core() {
  # C-216 / AC-207 editor and Playground at their recommended frames.
  capture shell2-editor 1280 800 light
  capture shell2-playground 1120 720 light
  # C-216 narrow tiers: icon-rail navigation and stacked panes.
  capture shell2-editor 1112 712 light
  capture shell2-playground 952 632 light
  # C-213 / AC-204 six-card root at the compact frame, light and dark.
  capture quick-settings 640 480 light
  capture quick-settings 640 480 dark
  # C-213 / AC-204 normal six-card root at 376×512 (single column, scrolled to
  # the capture card) and at 384×512 (two columns).
  capture ready 376 512 light --as quick-settings --script open-quick
  capture ready 376 512 light --as quick-settings-bottom --script open-quick,scroll-quick-bottom
  capture ready 384 512 light --as quick-settings --script open-quick
  # AC-203 launcher home and AC-205 notification center.
  capture launcher-home 640 480 light
  capture notifications 640 480 light
  # C-213 / AC-204 all-missing placeholder.
  capture shell2-quick-missing 384 512 light
  # C-208 / AC-208 disconnect and reconnect.
  capture shell2-output-recovery 1280 800 light
  capture shell2-output-recovery 1280 800 dark
  # C-210 narrow taskbar tier.
  capture taskbar-overflow 488 480 light
  # Reduced motion on the formal Ready desktop.
  capture ready 1280 800 light
  capture reduced-motion 1280 800 light --reduced-motion
}

capture_full() {
  capture_core
  capture shell2-editor 1280 800 dark
  capture shell2-editor 1280 800 high-contrast
  capture shell2-playground 1120 720 dark
  capture shell2-quick-missing 1280 800 dark
}

if [[ "$full" -eq 1 ]]; then
  capture_full
else
  capture_core
fi

manifest="$output_dir/capture-manifest.tsv"
manifest_tmp="$manifest.tmp.$$"
{
  printf 'format\tluwe-shell-visual-shell2-v2\n'
  printf 'strict\t1\n'
  printf 'head_sha\t%s\n' "$head_sha"
  printf 'checkout_head\t%s\n' "$checkout_head"
  printf 'binary_build_sha\t%s\n' "$binary_build_sha"
  printf 'binary_source_digest\t%s\n' "$binary_source_digest"
  printf 'checkout_source_digest\t%s\n' "$checkout_digest"
  printf 'worktree_status\t%s\n' "$worktree_status"
  printf 'github_event_name\t%s\n' "$event_name"
  printf 'github_sha\t%s\n' "$github_sha"
  printf 'github_ref\t%s\n' "$github_ref"
  printf 'pr_head_sha\t%s\n' "$pr_head_sha"
  printf 'screenshots\t%d\n' "$captured"
  for entry in "${manifest_entries[@]}"; do
    printf 'shot\t%s\n' "$entry"
  done
} > "$manifest_tmp"
mv "$manifest_tmp" "$manifest"

echo "strict=true head=$head_sha captured=$captured screenshots in $output_dir"
