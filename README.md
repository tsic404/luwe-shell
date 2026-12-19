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

The workspace needs Rust 1.88 or newer, GTK 4 and a display for the GTK tests.
CI runs the following under a virtual display:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
xvfb-run -a env LUWE_SHELL_REQUIRE_DISPLAY=1 cargo test --workspace
cargo run -q -p luwe-shell -- --self-check
```

`cargo test --workspace` automatically discovers the core state-machine tests
and the `luwe-shell` GTK acceptance tests. Without `LUWE_SHELL_REQUIRE_DISPLAY`
the GTK tests skip when no display is available; with it they fail instead.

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
`--screenshot-dir <dir>`, `--head-sha <sha>`, `--no-caption`, `--script <steps>`
and `--self-check`. With `--screenshot-dir`, each run renders the final widget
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
`tsic/lume-design@0a9751a333a713cf2a57bf48f21cddc9768f66fd`, under `luwe-shell/`:

- `01-scope.md` — position, goals, in-scope and out-of-scope work, forbidden
  behavior.
- `design/contracts.md` and `design/modules.md` — the external contracts and
  module responsibilities.
- `usage/scenarios.md` and `usage/prototype.md` — how the desktop, launcher,
  notifications, and workspaces are expected to behave.
- `verification/criteria.md` and `verification/uat.md` — the criteria and user
  acceptance steps that would settle whether it works.

Shared controls follow `luwe-sdk/design/controls-1.1.md` and the pinned
implementation `tsic404/luwe-sdk@94ce67102f3f38a12a32e86ea3f7796190c003b8`
(`luwe-sdk-controls` and `luwe-sdk-locale`). Snapshot data in `demo.rs` is a
fixture for the read models; Seatloom, Session, Services, the portal and
Settings integration remains outside this repository.

## Status

The shell implements the desktop, panel/taskbar, launcher, workspaces and
window switching, notification center/banners, quick settings, shared-status
details and session/desktop menus. Each surface has loading, empty, error,
partial-failure and recovery snapshots, focus/keyboard navigation and
accessibility properties. Standard panel thickness (48 px) follows C-84; the
thin and wide thickness values are provisional until the design supplies them
(recorded under C-64/C-84). Full shared-control integration waits on TSI-5394
and backend wiring, so the current run is fixture-driven.

## Contributing

Open an issue for changes. No release process or security policy is published
yet; no license has been declared.
