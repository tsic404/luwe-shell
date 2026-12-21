# luwe-shell

`luwe-shell` is the desktop interface of the LUWE desktop. It provides the
panel, launcher, workspaces, task switching, notifications, and quick settings
for one graphical login.

## Where it sits

- Started by `luwe-session` once the login's display endpoint is ready. The
  shell runs independently of the session agent, so restarting the shell does
  not end the login.
- Reads window, focus, output, and workspace facts from Seatloom, and device
  facts from `luwe-services`. The clock and calendar use the login's formatting
  context from `luwe-settings`.
- Starts applications through `luwe-session`, opens `luwe-settings`, and asks
  `luwe-files` to show a location when the user opens the home or trash icon.
- Owns the expanded content and pending acknowledgements of the surfaces it
  shows. Window, focus, lock, and device facts are not written by the shell.

## Repository layout

- `crates/luwe-shell-core` — headless read models, controller state machines,
  panel/taskbar layout, notification and DND rules, launcher/calculator/settings
  logic, locale formatting and contrast-tested palettes. It does not link GTK.
- `crates/luwe-shell` — GTK 4 interface built on `luwe-sdk-controls`, demo
  snapshots for every surface, keyboard/focus handling, accessibility
  semantics, CLI, self-check and rendered screenshot capture.

## Build and test

The workspace needs Rust 1.88 or newer, GTK 4.20 or newer, a display and
`xdotool` for the GTK tests (the real-keyboard switch check sends actual
`Tab`/`Space` events).
CI installs `xdotool` in its `test` job and runs the following under a virtual
display:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a env LUWE_SHELL_REQUIRE_DISPLAY=1 cargo test --workspace
cargo run -q -p luwe-shell -- --self-check
```

`cargo test --workspace` automatically discovers the core state-machine tests
and the `luwe-shell` GTK acceptance tests. Without `LUWE_SHELL_REQUIRE_DISPLAY`
the GTK tests skip when no display is available; with it they fail instead. If
a display is available but `xdotool` is missing, the real-keyboard check fails
with an explicit error instead of skipping.

The 26H2 visual comparison screenshots have a dedicated entry point:

```sh
scripts/capture-visual-26h2.sh
scripts/capture-visual-26h2.sh --full --head-sha "$(git rev-parse HEAD)" <output-dir>
```

It renders the core comparison set into `docs/visual-26h2/shots` by default
(or the extended surface/viewport/theme matrix with `--full`) and writes the
scenario, viewport, theme and full head SHA into every caption bar. The
per-surface design-to-implementation record lives in
[`docs/visual-26h2/README.md`](docs/visual-26h2/README.md).

## Run and render scenarios

```sh
cargo run -q -p luwe-shell -- --list-scenarios
cargo run -q -p luwe-shell -- --scenario quick-settings
cargo run -q -p luwe-shell -- --scenario launcher-search --theme dark
cargo run -q -p luwe-shell -- --scenario ready --script open-launcher,search:终端 \
  --screenshot-dir target/shots --head-sha "$(git rev-parse HEAD)"
```

Supported flags: `--scenario <name>`, `--list-scenarios`, `--width`,
`--height`, `--theme light|dark|high-contrast`, `--reduced-motion`,
`--language <tag>`, `--screenshot-dir <dir>`, `--head-sha <sha>`, `--no-caption`,
`--script <steps>` and `--self-check`. `--language` sets the host UI language
used for formatting and shared switch state text; it does not read the system
or process locale. With `--screenshot-dir`, each run renders the final widget
tree to `<dir>/<scenario>.png` and includes the scenario, viewport, theme and
full head SHA in the caption bar. `--script` accepts comma-separated steps:
`open-launcher`, `open-notifications`, `open-quick`, `open-workspaces`,
`open-calendar`, `open-panel-settings`, `open-desktop-menu`, `open-session-menu`,
`open-task-overflow`, `dnd-on`, `dnd-off`, `esc`, `search:<text>`,
`calc:<expr>`, `focus:<name>` and `click:<name>`.

## Design intent

- Keep every surface tied to the login and seat that produced it: the shell does
  not fill in another seat's windows or titles, and it removes a surface when
  its output or permission is gone.
- Treat finding applications and finding windows as separate entries: the
  launcher searches visible desktop entries and never executes the search text,
  while the taskbar lists only windows confirmed present.
- Keep one notification record across the center, banners, and the bell. A
  dismissed banner does not change the read state, and an action returns only
  to the application that sent it.
- Reserve top-level toasts for immediate feedback of the user's own action, not
  for confirmations or errors that need handling.

## What it will not do

- Authenticate the user, decide lock and unlock, or make the final window
  decision; Seatloom and the system own those.
- Take over trusted input, the lock screen, or a confirmation with an ordinary
  surface, or deliver a notification whose sender cannot be verified.
- Provide a standalone dock, live window thumbnails, third-party tray icons, or
  cloud calendars in the first version.

## Design anchor and dependencies

The frozen design for this implementation is
`tsic/lume-design@ada429da8a06a365fb6637b11dbe649d56a5c035`, under `luwe-shell/`:

- `01-scope.md` — position, goals, in-scope and out-of-scope work, forbidden
  behavior.
- `design/contracts.md` and `design/modules.md` — the external contracts and
  module responsibilities.
- `usage/scenarios.md` and `usage/prototype.md` — how the desktop, launcher,
  notifications, and workspaces are expected to behave.
- `verification/criteria.md` and `verification/uat.md` — the criteria and user
  acceptance steps that would settle whether it works.

The C-64 panel thicknesses and preview geometry are unchanged in the current
anchor (frozen in `tsic/lume-design@1a1e67700887f65878547c9050a820b4c635c40c`):
thin 44, standard 48 (from C-84) and wide 64 logical pixels, including the
border, with preview strips scaled by `s × t` from the represented output.

Shared controls follow `luwe-sdk/design/controls-1.1.md` and the pinned
implementation `tsic404/luwe-sdk@94ce67102f3f38a12a32e86ea3f7796190c003b8`
(`luwe-sdk-controls` and `luwe-sdk-locale`). Snapshot data in `demo.rs` is a
fixture for the read models; Seatloom, Session, Services, the portal and
Settings integration remains outside this repository.

`luwe-sdk-controls` and `luwe-sdk-locale` are pinned to
`5dc3e3f41f100e2b8874b2e9d2e42346691e088a`, which provides the shared switch
state-label entry points; the shell supplies the host-language pair directly.

## Status

The shell implements the desktop, panel/taskbar, launcher, workspaces and
window switching, notification center/banners, quick settings, shared-status
details and session/desktop menus. Each surface has loading, empty, error,
partial-failure and recovery snapshots, focus/keyboard navigation and
accessibility properties. The 19-shot core comparison matrix follows the
frozen 26H2 visual design (`tsic/lume-design@ada429da8a06a365fb6637b11dbe649d56a5c035`)
for the tested viewports, themes and font conditions recorded in
[`docs/visual-26h2/README.md`](docs/visual-26h2/README.md).

Panel thicknesses follow C-64: thin 44, standard 48 (from C-84) and wide 64
logical pixels, including the border; the panel-settings preview scales the
candidate strip with its schematic screen box. Shared controls stay on the
pinned `luwe-sdk` crate and are not overridden inside the shell; the
notification Do-Not-Disturb control uses the shared 40×20 switch track with
host-supplied Chinese (`开`/`关`) or English (`On`/`Off`) state text. Full
shared-control integration also waits on TSI-5394 and backend wiring, so the
current run is fixture-driven.

## Shell 2.0 architecture

The [LUWE Shell 2.0 design](docs/architecture-2.0/README.md) describes the
proposed extension model, layout and window policies, and configuration
recovery. The GTK 4 implementation above follows the 26H2 design anchor.

## Contributing

Open an issue for changes. No release process or security policy is published
yet; no license has been declared.
