#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Capture luwe-shell 26H2 visual comparison screenshots.

Usage: scripts/capture-visual-26h2.sh [options] [output-dir]

Options:
  --head-sha <sha>   Full 40-hex SHA of the clean checkout to capture
                     (default: git rev-parse HEAD); must match HEAD
  --full             Capture the full matrix (56 screenshots, 20 scenarios)
  -h, --help         Show this help

The default core capture set renders 19 screenshots across 13 scenarios.
The default output directory is docs/visual-26h2/shots. Without DISPLAY the
script re-executes itself under xvfb-run. Set LUWE_SHELL_BIN to reuse a
prebuilt binary built from exactly the same clean checkout.
EOF
}

output_dir="docs/visual-26h2/shots"
head_sha=""
full=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --head-sha)
      if [[ $# -lt 2 ]]; then
        echo "capture-visual-26h2: --head-sha requires a value" >&2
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
      echo "capture-visual-26h2: unknown option $1" >&2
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
  if current="$(git rev-parse HEAD 2>/dev/null)"; then
    printf '%s' "$current"
    return 0
  fi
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
  [[ -n "$git_dir" && -f "$git_dir/HEAD" ]] || return 1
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

source_digest() {
  {
    for path in \
      Cargo.toml \
      Cargo.lock \
      crates/luwe-shell/Cargo.toml \
      crates/luwe-shell/build.rs \
      crates/luwe-shell-core/Cargo.toml; do
      if [[ -f "$path" ]]; then
        printf '%s\n' "$path"
      fi
    done
    for dir in crates/luwe-shell/src crates/luwe-shell-core/src; do
      if [[ -d "$dir" ]]; then
        find "$dir" -type f
      fi
    done
  } | LC_ALL=C sort | while IFS= read -r file; do
    printf '%s\n' "$file"
    cat "$file"
    printf '\0'
  done | sha256sum | cut -d' ' -f1
}

checkout_head="$(resolve_checkout_head || true)"
if [[ -z "$checkout_head" ]]; then
  echo "capture-visual-26h2: cannot read checkout HEAD from git or .git metadata" >&2
  exit 2
fi
if [[ -z "$head_sha" ]]; then
  head_sha="$checkout_head"
fi
head_sha="$(printf '%s' "$head_sha" | tr 'A-F' 'a-f')"
if [[ ! "$head_sha" =~ ^[0-9a-f]{40}$ ]]; then
  echo "capture-visual-26h2: --head-sha must be a full 40-character hexadecimal SHA" >&2
  exit 2
fi
if [[ "$checkout_head" != "$head_sha" ]]; then
  echo "capture-visual-26h2: --head-sha $head_sha does not match checkout HEAD $checkout_head" >&2
  exit 2
fi
if ! git_dir="$(resolve_git_dir)"; then
  echo "capture-visual-26h2: cannot locate git metadata; strict capture requires a git-verifiable checkout" >&2
  exit 2
fi
if ! status_output="$(git --git-dir="$git_dir" --work-tree="$project_root" status --porcelain --untracked-files=all 2>/dev/null)"; then
  echo "capture-visual-26h2: cannot verify a clean git worktree; strict capture requires a git-verifiable checkout" >&2
  exit 2
fi
if [[ -n "$status_output" ]]; then
  echo "capture-visual-26h2: checkout is dirty; commit or clean changes before capturing" >&2
  exit 2
fi
worktree_status="git-verified-clean"

event_name="${LUWE_SHELL_GITHUB_EVENT_NAME:-${GITHUB_EVENT_NAME:-}}"
github_sha="${LUWE_SHELL_GITHUB_SHA:-${GITHUB_SHA:-}}"
github_ref="${LUWE_SHELL_GITHUB_REF:-${GITHUB_REF:-}}"
pr_head_sha="${LUWE_SHELL_PR_HEAD_SHA:-}"
explicit_merge_sha="${LUWE_SHELL_GITHUB_MERGE_SHA:-}"
for field in github_sha pr_head_sha explicit_merge_sha; do
  value="${!field}"
  if [[ -n "$value" && ! "$value" =~ ^[0-9a-fA-F]{40}$ ]]; then
    echo "capture-visual-26h2: $field must be a full 40-character hexadecimal SHA" >&2
    exit 2
  fi
done
case "$event_name" in
  pull_request)
    if [[ ! "$github_sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
      echo "capture-visual-26h2: pull_request capture requires a full synthetic merge GITHUB_SHA" >&2
      exit 2
    fi
    if [[ "$checkout_head" != "${github_sha,,}" ]]; then
      echo "capture-visual-26h2: pull_request checkout HEAD $checkout_head does not match synthetic merge ${github_sha,,}" >&2
      exit 2
    fi
    if [[ ! "$pr_head_sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
      echo "capture-visual-26h2: pull_request capture requires the event PR head SHA (pull_request.head.sha)" >&2
      exit 2
    fi
    if [[ -n "$explicit_merge_sha" && "${explicit_merge_sha,,}" != "$checkout_head" ]]; then
      echo "capture-visual-26h2: explicit merge SHA $explicit_merge_sha does not match pull_request checkout HEAD $checkout_head" >&2
      exit 2
    fi
    merge_sha="${explicit_merge_sha:-$github_sha}"
    ;;
  push)
    if [[ -n "$explicit_merge_sha" ]]; then
      echo "capture-visual-26h2: push capture must not label a synthetic merge SHA" >&2
      exit 2
    fi
    if [[ -n "$github_sha" && "${github_sha,,}" != "$checkout_head" ]]; then
      echo "capture-visual-26h2: push checkout HEAD $checkout_head does not match GITHUB_SHA ${github_sha,,}" >&2
      exit 2
    fi
    if [[ -n "$pr_head_sha" ]]; then
      echo "capture-visual-26h2: push capture must not carry a pull_request head SHA" >&2
      exit 2
    fi
    merge_sha=""
    ;;
  *)
    merge_sha="$explicit_merge_sha"
    ;;
esac
current_digest="$(source_digest)"
if [[ ! "$current_digest" =~ ^[0-9a-f]{64}$ ]]; then
  echo "capture-visual-26h2: cannot compute checkout source digest" >&2
  exit 2
fi

if [[ -z "${DISPLAY:-}" && "${LUWE_SHELL_CAPTURE_XVFB:-0}" != "1" ]]; then
  if command -v xvfb-run >/dev/null 2>&1; then
    reexec=(--head-sha "$head_sha")
    if [[ "$full" -eq 1 ]]; then
      reexec+=(--full)
    fi
    exec xvfb-run -a -s "-screen 0 1600x1200x24" \
      env LUWE_SHELL_CAPTURE_XVFB=1 "$0" "${reexec[@]}" "$output_dir"
  fi
  echo "capture-visual-26h2: DISPLAY is unset and xvfb-run is unavailable" >&2
  exit 1
fi

binary="${LUWE_SHELL_BIN:-$project_root/target/debug/luwe-shell}"
explicit_binary=0
if [[ -n "${LUWE_SHELL_BIN:-}" ]]; then
  explicit_binary=1
fi

verify_binary() {
  local candidate="$1"
  local observed_sha=""
  local observed_digest=""
  verify_failure=""
  if [[ ! -x "$candidate" ]]; then
    verify_failure="binary is missing or not executable: $candidate"
    return 1
  fi
  if ! observed_sha="$("$candidate" --build-sha 2>/dev/null)"; then
    verify_failure="binary does not report --build-sha: $candidate"
    return 1
  fi
  if [[ "$observed_sha" != "$head_sha" ]]; then
    verify_failure="binary build SHA '$observed_sha' does not match checkout head '$head_sha'"
    return 1
  fi
  if ! observed_digest="$("$candidate" --source-digest 2>/dev/null)"; then
    verify_failure="binary does not report --source-digest: $candidate"
    return 1
  fi
  if [[ "$observed_digest" != "$current_digest" ]]; then
    verify_failure="binary source digest '$observed_digest' does not match checkout source digest '$current_digest'"
    return 1
  fi
  return 0
}

if ! verify_binary "$binary"; then
  if [[ "$explicit_binary" -eq 1 ]]; then
    echo "capture-visual-26h2: LUWE_SHELL_BIN rejected: $verify_failure" >&2
    exit 1
  fi
  cargo build -q -p luwe-shell
  if ! verify_binary "$binary"; then
    touch "$project_root/crates/luwe-shell/build.rs"
    cargo build -q -p luwe-shell
  fi
  if ! verify_binary "$binary"; then
    echo "capture-visual-26h2: built binary rejected: $verify_failure" >&2
    exit 1
  fi
fi
binary_build_sha="$("$binary" --build-sha)"
binary_source_digest="$("$binary" --source-digest)"
echo "capture-visual-26h2: provenance strict=true checkout=$checkout_head binary-build-sha=$binary_build_sha source-digest=$binary_source_digest worktree=$worktree_status"

captured=0
manifest_entries=()

capture() {
  local scenario="$1"
  local width="$2"
  local height="$3"
  local theme="$4"
  local destination="$output_dir/${width}x${height}/${theme}"
  local rendered="$destination/$scenario.png"
  mkdir -p "$destination"
  rm -f "$rendered"
  local extra=()
  if [[ "$scenario" == "reduced-motion" ]]; then
    extra+=(--reduced-motion)
  fi
  if ! "$binary" \
      --scenario "$scenario" \
      --width "$width" \
      --height "$height" \
      --theme "$theme" \
      --screenshot-dir "$destination" \
      --head-sha "$head_sha" \
      "${extra[@]}" >/dev/null; then
    echo "capture-visual-26h2: luwe-shell failed for $scenario ${width}x${height} $theme" >&2
    exit 1
  fi
  if [[ ! -s "$rendered" ]]; then
    echo "capture-visual-26h2: missing screenshot $rendered" >&2
    exit 1
  fi
  captured=$((captured + 1))
  manifest_entries+=("${width}x${height}/${theme}/${scenario}.png")
}

capture_core() {
  capture ready 1280 800 light
  capture desktop-menu 1280 800 light
  capture launcher-home 1280 800 light
  capture workspaces 1280 800 light
  capture notifications 1280 800 light
  capture banner-and-toast 1280 800 light
  capture quick-settings 1280 800 light
  capture panel-settings 1280 800 light
  capture session-menu 1280 800 light
  capture calendar 1280 800 light
  capture quick-settings 1280 800 dark
  capture ready 1280 800 high-contrast
  capture reduced-transparency 1280 800 dark
  capture reduced-motion 1280 800 light
  capture ready 640 480 light
  capture notifications 640 480 light
  capture quick-settings 640 480 light
  capture quick-settings 640 480 dark
  capture taskbar-overflow 488 480 light
}

capture_full() {
  local scenario
  local theme

  local light_wide=(
    ready desktop-menu launcher-home launcher-all-apps workspaces notifications
    banner-and-toast quick-settings panel-settings session-menu calendar
    audio-devices sharing-details notification-privacy window-switcher empty-trash
  )
  for scenario in "${light_wide[@]}"; do
    capture "$scenario" 1280 800 light
  done

  local light_compact=(
    ready desktop-menu launcher-home workspaces notifications quick-settings
    panel-settings calendar
  )
  for scenario in "${light_compact[@]}"; do
    capture "$scenario" 640 480 light
  done

  local light_narrow=(ready taskbar-overflow taskbar-shared quick-settings notifications workspaces)
  for scenario in "${light_narrow[@]}"; do
    capture "$scenario" 488 480 light
  done

  local themed_wide=(
    ready desktop-menu launcher-home workspaces notifications quick-settings
    panel-settings calendar banner-and-toast
  )
  for theme in dark high-contrast; do
    for scenario in "${themed_wide[@]}"; do
      capture "$scenario" 1280 800 "$theme"
    done
  done

  local themed_compact=(ready notifications quick-settings)
  for theme in dark high-contrast; do
    for scenario in "${themed_compact[@]}"; do
      capture "$scenario" 640 480 "$theme"
    done
  done

  capture reduced-transparency 1280 800 dark
  capture reduced-motion 1280 800 light
}

if [[ "$full" -eq 1 ]]; then
  capture_full
else
  capture_core
fi

manifest="$output_dir/capture-manifest.tsv"
manifest_tmp="$manifest.tmp.$$"
{
  printf 'format\tluwe-shell-visual-26h2-v2\n'
  printf 'strict\t1\n'
  printf 'head_sha\t%s\n' "$head_sha"
  printf 'checkout_head\t%s\n' "$checkout_head"
  printf 'binary_build_sha\t%s\n' "$binary_build_sha"
  printf 'binary_source_digest\t%s\n' "$binary_source_digest"
  printf 'checkout_source_digest\t%s\n' "$current_digest"
  printf 'worktree_status\t%s\n' "$worktree_status"
  printf 'github_event_name\t%s\n' "$event_name"
  printf 'github_sha\t%s\n' "$github_sha"
  printf 'github_ref\t%s\n' "$github_ref"
  printf 'merge_sha\t%s\n' "$merge_sha"
  printf 'pr_head_sha\t%s\n' "$pr_head_sha"
  printf 'screenshots\t%d\n' "$captured"
  for entry in "${manifest_entries[@]}"; do
    printf 'shot\t%s\n' "$entry"
  done
} > "$manifest_tmp"
mv "$manifest_tmp" "$manifest"

echo "captured $captured screenshots in $output_dir for $head_sha"
