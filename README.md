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

## Status

**Design only.** This repository contains no code, no build, no package, and no
release, so there is nothing to install or run yet. The authoritative behavior
is the design in the project design repository (`tsic/lume-design`, private;
ask a maintainer for access), under `luwe-shell/`:

- `01-scope.md` — position, goals, in-scope and out-of-scope work, forbidden
  behavior.
- `design/contracts.md` and `design/modules.md` — the external contracts and
  module responsibilities.
- `usage/scenarios.md` and `usage/prototype.md` — how the desktop, launcher,
  notifications, and workspaces are expected to behave.
- `verification/criteria.md` and `verification/uat.md` — the criteria and user
  acceptance steps that would settle whether it works.

## Contributing

There is no contribution guide, test suite, release process, or security
policy published yet; open an issue here for now. No license has been declared.
