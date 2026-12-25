# 8. Session and UI

Re-designed 2026-12-24 after rulings 1.24-1.29.

## Scope

Login, the TTY session (tmux, status line, launcher entry), the desktop session (greetd, sway, foot,
notifications, clipboard, screenshots, window control), look and accessibility, browser, keybindings.
Left to others: view language and launcher view content (7), approval broker and agent sandbox (6),
services, users, networking, audio daemons (3), boxes (5), installer UI (11).

## Binding inputs

- 1.4: "Solo TTY + tmux" (v0). Questionnaire: graphics "sway + foot + grim" in a desktop variant; browser
  "Chromium native only"; "English UI, i18n-ready"; "User + ask for root"; "LUKS2 by default".
- Superseded by ruling 1.25/X11: D4's "session `PRODUCT_ID`, window 0 agent, window 1 shell"
  described a boot-time tmux session built around the agent-as-shell design. New binding
  input below (X21.8/X21.9) replaces it; D7 (views are the UI) is unaffected.
- D7: views are the UI; the browser is the only graphical program besides the session itself.
- X21.8: login is with **bash** on the TTY (core-hw/core-vm) or **greetd + sway** on desktop.
  tmux is available but not started at boot; `rang session` starts the tmux layout (windows
  `agent` and `sh`) **on demand**. There is no boot-time session.
- X21.9/T08.8: the old "Agent-shell session on core-vm" task (boot-time tmux, 2 windows) is
  retired and replaced by `rang session` plus a plain login, per below.
- Ruling 1.26: bash is the login shell on every variant (area 3 D03.4); the agent is a
  program the user starts from that shell or via `rang session`/`rang agent start`, not the
  shell itself (ruling 1.25).

## Decisions

### D08.1 Login: greetd in both variants, autologin after LUKS, bash not tmux as the TTY target (X21.8)
- Superseded in part by ruling 1.24/1.25/X21.8: on the installed system there is no `/data`
  partition to test for (root itself is the one encrypted LUKS2 volume, area 4 X21.2) and the
  TTY `initial_session` is no longer a tmux session (D08.2, below, is itself superseded): it
  is a plain bash login shell. The mechanism (greetd, autologin tied to "this boot's root was
  unlocked by passphrase") is otherwise unchanged.
- Decision: greetd (625 KiB) on vt1 in core-hw, core-vm and desktop. `initial_session` starts
  `/bin/bash -l` (TTY variants) or `session-sway` (desktop) as `DEFAULT_USER` when the root
  was unlocked in this boot with a LUKS2 passphrase (the passphrase is the proof of presence;
  superseded reasoning: the old check was "`/data` was unlocked", now it is simply "this is
  an encrypted root and we got this far", since root and `/data` are the same volume). After
  logout or lock, `tuigreet` (2.0 MiB) asks for the account password. If the root is not
  encrypted, autologin is off and `tuigreet` is shown at boot. PAM stack includes
  `pam_elogind` (D03.3).
- `rang session` (D08.2) is the user's own choice to make from that bash shell, not something
  greetd starts; a user who wants the tmux layout on every login puts `rang session` in their
  own `~/.bashrc` (documented, not shipped as the default, X21.8/X21.9).
- Why: one login mechanism for TTY and desktop; no second password at every boot on a LUKS laptop;
  the account password still guards the lock screen and `doas`; a plain shell on first login
  is less surprising than a tmux layout nobody asked to start (X21.8's explicit "no boot-time
  session").
- The serial console used by the test harness stays a root autologin only when the kernel cmdline has
  `os.test=1` (closes F4; area 2 carries the flag, now on the installed-system's cmdline too, X21.3).
- Rejected: getty autologin (no PAM session, no `XDG_RUNTIME_DIR` through elogind); always-ask login (friction
  after LUKS); `agetty` + `login` (no greetd `initial_session`); keeping tmux as the boot-time
  `initial_session` (X21.9 explicitly retires this, T08.8).
- Evidence: `apk info -s` greetd 625 KiB, tuigreet 2023 KiB; combined greetd+tuigreet root delta +1.16 MB xz (size job).
  Behaviour NOT verified here: T08.1.
- Q08.1 (below) asks the user to confirm autologin.

### D08.2 TTY session: `rang session` tmux layout on demand, and the status line (superseded trigger, X21.8/X21.9)
- Superseded by ruling 1.25/X21.8/X21.9: the old `session-tty` script that greetd started at
  every boot is retired (D08.1). The tmux layout itself is unchanged in shape but is now
  started **on demand** by the command `rang session` (any time, from the plain bash login
  shell or from an existing shell), not automatically at login.
- `rang session` runs `tmux new-session -A -s PRODUCT_ID`. Windows: 0 `agent` (starts `rang
  agent start`, area 6), 1 `sh` (another bash shell). Further windows on demand. Prefix
  `C-Space`. Without prefix: `M-1`..`M-9` select window, `M-Enter` new shell window, `M-a`
  agent, `M-s` shell, `M-Space` launcher popup, `M-?` key help popup. Running `rang session`
  again while the session exists attaches to it (`-A`), so it is also the "get back to my
  layout" command.
- Launcher: `tmux display-popup -E -w 80% -h 80% 'vw run /usr/share/PRODUCT_ID/views/launcher.view'` (area 7 owns the
  file; user copies under `~/.config/PRODUCT_ID/views` shadow it, superseded path, was
  `/data/views`). If the view binary fails, the popup falls back to a plain shell.
- Status line (`status-interval 5`, right side `#(os-status)`):
  `agent:<id|off>  net:<wifi SSID 72%|eth|portal|off>  bat:<87%+|23%->  <HH:MM>`.
  `os-status` is a shell script (no polling of NM): it reads `/run/os/agent.state` (area 6 writes it; any
  registered agent id, e.g. `claude`, `smith`, or `off`, not a closed enum) and `/run/os/net.state` (written by `os-netstate`, below) and
  `/sys/class/power_supply/BAT*/{capacity,status}`. Turns the field red under 15 % battery or `off` network.
- `os-netstate` (OpenRC service, `supervise-daemon`): `nmcli monitor` piped to a writer that rewrites
  `/run/os/net.state` on each event (event-driven; no per-5-second `nmcli` spawn). A dispatcher script
  is not used because Alpine does not ship a dbus-activated NM dispatcher unit (not verified; T08.2).
- tmux options: `mouse on`, `set-clipboard on` (OSC 52 copy to foot or the terminal), `escape-time 10`,
  `history-limit 50000`, `default-terminal tmux-256color`.
- Console font: `os-locale` sets Terminus `ter-v28n` on framebuffers 2000 px wide or more (D03.7).
- Rejected: screen/zellij (tmux is in the base, D4); a custom TUI shell (views cover it).

### D08.3 Desktop session: greetd, sway, per-user services
- `session-sway` (script in the overlay) does, in order: export `XDG_SESSION_TYPE=wayland`,
  `XDG_CURRENT_DESKTOP=sway`, `XDG_SESSION_DESKTOP=sway`; require `XDG_RUNTIME_DIR` from elogind (abort with a message
  otherwise); start `dbus-daemon --session --address=unix:path=$XDG_RUNTIME_DIR/bus --nofork --nopidfile`
  and export `DBUS_SESSION_BUS_ADDRESS` to that fixed address (boxes and portals find it without negotiation);
  start `os-session-audio` (D03.10); `exec sway --unsupported-gpu` is NOT used; `exec sway`.
- Vendor config `/usr/share/PRODUCT_ID/sway/config`; `/etc/sway/config` is a one-line `include`; the user's
  `~/.config/sway/config` (on `/home`, the installed root) includes the vendor file and overrides. Output scale is
  chosen by `os-display` from the panel's physical size: scale = clamp(round(dpi/96 x 4)/4, 1, 2.5)
  (sway supports fractional scale); the user can pin it.
- Input defaults: libinput touchpad `tap enabled`, `natural_scroll enabled`, `dwt enabled`;
  keymap from the installer (`xkb_layout`); `repeat_delay 300`, `repeat_rate 40`.
- Idle: `swayidle` locks with `swaylock` after 10 min, DPMS off after 15, never suspend automatically on AC
  (the user opts in). Lock uses the account password (PAM).
- Xwayland: not installed (1.7 MiB, not needed by Chromium Wayland); boxes that need X use their own.
- Evidence: sizes `apk info -s`: sway 496 KiB, foot 479, grim 38, slurp 38, wl-clipboard 77, mako 112, swaylock 64, swayidle 30.
  The whole graphics set is dominated by Mesa (D03.11). Behaviour NOT verified: T08.3.
- Rejected: seatd + profile snippet (D03.3); `dbus-run-session` (random socket path breaks boxes); a display manager other than greetd.

### D08.4 Terminal, notifications, clipboard
- Terminal: foot (479 KiB; server mode `foot --server` started by the session so new windows open in ~ms). `foot-terminfo`
  in the core. Default font DejaVu Sans Mono 11 (D08.7).
- Notifications: mako, speaking the standard `org.freedesktop.Notifications` on the session bus, so Chromium
  and boxed apps work unmodified. Agent and OS messages use `notify-send`. Views can show the history via
  `makoctl history` (area 7 may wrap it). Rejected: notifications as views (boxed and browser apps could not use them).
- Clipboard: `wl-clipboard` (`wl-copy`, `wl-paste`). The agent may write the clipboard (with a notification);
  it may read it only with a grant (D08.5), because clipboards hold passwords.
- TTY: tmux buffer plus OSC 52 to the terminal.

### D08.5 Screenshots and window control: agent permissions (reference area 6)
- Wayland has no per-client isolation inside one uid: any process with `WAYLAND_DISPLAY` can run `grim`
  or `swaymsg`. The capability is the socket. Decision: the agent sandbox (area 6) does not receive
  `WAYLAND_DISPLAY`, `SWAYSOCK`, the session bus or `/dev/dri`. The agent uses helpers that run outside
  the sandbox in the user's session and are reached through the broker of area 6 (X13: the helpers call `rang priv`; VT 12 stays reserved for it):

| Operation | Helper | Default | Grant |
|---|---|---|---|
| Screenshot of one window or region | `rang shot --window <id> / --region` (grim + slurp) | ask each time | per session for the same window |
| Screenshot of whole output | `rang shot --output` | ask each time, notification shows thumbnail | never persistent |
| Read window tree and titles | `rang win list` (`swaymsg -t get_tree`, titles redacted unless granted) | ask once per session | session |
| Focus or move its own agent window | `rang win agent ...` | allowed | n/a |
| Launch an application | `rang open <desktop-id>` | allowed for apps already in the launcher; ask otherwise | session |
| Close, move or resize other windows | `rang win act ...` | ask each time | none |
| Read clipboard | `rang clip read` | ask each time | none |
| Write clipboard | `rang clip write` | allowed, notification | n/a |
| Synthesize keyboard or mouse input | not provided (no `wtype`, `ydotool`) | denied | none |

- Every helper logs the request to syslog `user.notice` and shows a mako notification. Images are
  written to `/home/<user>/Pictures/Screenshots/` (superseded path, was `/data/home/<user>/...`) (agent captures to `.../agent/`, deleted after 7 days).
- Honest limit: outside the sandbox the same-uid human session is unprotected; this is a convention plus
  the sandbox boundary, not isolation between desktop apps.
- Rejected: sway `permit/reject` per-program policy (dropped from sway 1.0 upstream; estimate, to be
  checked in T08.5); granting the agent `SWAYSOCK` with a command filter (the IPC socket is all or nothing).
- The broker protocol, prompt UI and grant storage are area 6.

### D08.6 Portals and boxed GUI apps
- Boxed GUI apps (area 5) need from the host session: `XDG_RUNTIME_DIR` (elogind, D03.3), a session bus at the
  fixed path (D08.3), PipeWire with `pipewire-pulse` (D03.10), `/dev/dri` through groups (D03.4), and portals.
- Decision: install `xdg-desktop-portal` (1.2 MiB) and `xdg-desktop-portal-wlr` (86 KiB) in the desktop variant,
  `portals.conf` sets `default=wlr` for ScreenCast and Screenshot. Chromium screen sharing then works through
  PipeWire. Opening links from boxes goes through distrobox's host `xdg-open` shim to the host Chromium; the
  portal OpenURI is the second path. FileChooser is not provided in v1 (apps use their built-in chooser);
  `xdg-desktop-portal-gtk` is optional because it pulls GTK.
- The portal ScreenCast/Screenshot are user-session services: the agent sandbox cannot reach them (D08.5).
- Weight: the `xdg-desktop-portal` set pulls 93 packages in a simulated install on alpine:3.25 (many shared with
  the sway set); exact delta is T08.4. Whether portals are in v1.0 or v1.1 is not decided by evidence, see Q08.2.
- Rejected: seat-only sessions without portals (screen sharing and links in boxes broken).

### D08.7 Look and accessibility (minimal)
- Fonts: DejaVu (`font-dejavu`, 9.99 MiB) for UI and monospace, Terminus for the console (2.2 MiB). Emoji font
  optional, stored under /home. `fontconfig` rules map `monospace` to DejaVu Sans Mono.
- Theme: one dark palette `os-dark` and one light `os-light`, defined once in `/usr/share/PRODUCT_ID/theme/palette`
  and generated into foot, sway (`client.*`), mako, swaylock and tmux by `rang theme`. Dark background `#14161b`,
  foreground `#d8dee9` (contrast about 13:1, estimate from the luminance formula; T08.6 checks all pairs at 7:1 or better).
  Accent `#6fb1ff`, warning `#f2c94c`, error `#ff6b6b`; none of the status colours is the only signal (text
  labels accompany colour).
- Accessibility v1: keyboard-only operation for everything in the table below; font and UI scale
  (`rang ui scale <1.0-2.5>` sets sway output scale and foot font size); high-contrast variant of the palette
  (`rang theme contrast`); 32 px cursor option; no flashing animations (sway has none). Screen readers
  (`brltty`, `espeakup`) are not in v1.0 (Q08.3).
- i18n-ready: all OS strings in `os` tools go through one catalogue directory `/usr/share/PRODUCT_ID/i18n/<lang>.po`
  (gettext, English only in v1); keymap and locale picked at install. T08.9 builds the catalogue
  skeleton and a CI lint that fails when a user-facing string in `rang`, `ao`, `vw` or the installer
  text bypasses it, so "i18n-ready" stays an evidence-backed claim rather than an unverified one.

### D08.8 Browser: Chromium native, a plain `core` install (superseded mechanism, ruling 1.24/X21.6)
- Superseded: "installed on /data [via the apps-sysroot big-apps mechanism], never in the
  pack" described the old design. New decision: `chromium` (322 MiB installed, `apk info -s`;
  root delta xz 263 MB, size job) is a plain `core` route `apk add` into the installed root
  (area 5 D05.1/D05.2; X21.6), exactly like any other package — there is neither a pack nor a
  separate sysroot left to choose between. Started by `rang open chromium` with
  `--ozone-platform=wayland --enable-features=UseOzonePlatform` from `~/.config/chromium-flags.conf`; profile in
  `~/.config/chromium` under `/home`, on the one encrypted root (superseded: "on `/data`" as a
  separate partition). Default for `xdg-open` of `http(s)` and `.html` (`xdg-settings` set at first run).
- TTY variant: no graphical browser; `links` (text) for captive portals and quick reads.
- GPU acceleration relies on Mesa and `/dev/dri` (D03.11); falls back to software if missing.
- Rejected: Chrome in a box (ruling supersedes D6/7.3); Firefox (not in the ruling).

### D08.9 Keybinding table
Modifier `Mod` = Super. TTY keys use tmux (no prefix needed) as in D08.2.

| Action | Desktop (sway) | TTY (tmux) |
|---|---|---|
| Terminal | `Mod+Return` (foot) | `M-Enter` |
| Agent window (scratchpad, toggle) | `Mod+Space` | `M-a` |
| Launcher (view in a floating foot) | `Mod+d` | `M-Space` |
| Shell | `Mod+Shift+Return` (floating foot) | `M-s` |
| Close window | `Mod+Shift+q` | `C-Space x` |
| Focus | `Mod+h/j/k/l`, arrows | `C-Space h/j/k/l` |
| Move window | `Mod+Shift+h/j/k/l` | `C-Space H/J/K/L` |
| Workspace / window select | `Mod+1`..`9`; move `Mod+Shift+1`..`9` | `M-1`..`M-9` |
| Split horizontal / vertical | `Mod+b` / `Mod+v` | `C-Space \|` / `C-Space -` |
| Layout stacking / tabbed / toggle split | `Mod+s` / `Mod+w` / `Mod+e` | n/a |
| Fullscreen / floating toggle | `Mod+f` / `Mod+Shift+space` | `C-Space z` (zoom) |
| Scratchpad show / send | `Mod+minus` / `Mod+Shift+minus` | n/a |
| Resize mode | `Mod+r` then `h/j/k/l`, `Esc` | `C-Space` + arrows |
| Lock | `Mod+Ctrl+l` | `C-Space L` (`vlock`-free: `loginctl lock-session`) |
| Reload / exit confirm | `Mod+Shift+c` / `Mod+Shift+e` | n/a |
| Screenshot region to file + clipboard | `Print` / `Mod+Shift+s` (user keys, not the agent) | n/a |
| Screenshot window / output | `Alt+Print` / `Shift+Print` | n/a |
| Dismiss / restore notification | `Mod+n` / `Mod+Shift+n` | n/a |
| Volume, mute, mic mute | `XF86Audio*` -> `wpctl` | n/a |
| Brightness, keyboard backlight | `XF86MonBrightness*`, `XF86KbdBrightness*` -> `brightnessctl` | `rang brightness` |
| Key help | `Mod+F1` (view) | `M-?` |
Rule: no binding uses `Mod+Ctrl+Alt` combinations; every binding is in `/usr/share/PRODUCT_ID/sway/config` with a
comment, and `rang keys` prints the table from that file (so the help view and docs cannot drift).

## Interfaces

- To 3: greetd + elogind + PAM (D03.3), dbus session path, audio start (D03.10), fonts and console font (D03.7),
  `/run/os/net.state` writer (`os-netstate`).
- To 5: boxed GUI needs listed in D08.6; Chromium installed through the big-apps mechanism.
- To 6: `/run/os/agent.state` (agent writes: `claude|local|off`); helpers and defaults of D08.5;
  agent sandbox must not inherit `WAYLAND_DISPLAY`, `SWAYSOCK`, `DBUS_SESSION_BUS_ADDRESS`.
- To 7: launcher view path and `rang keys`/`makoctl history` as view sources; the launcher opens in a popup or floating foot.
- To 9: lock screen and agent capture policy feed the threat model.
- To 10: screenshot test of a headless sway (`WLR_BACKENDS=headless`) is a T-task.
- To 11: the installer sets keymap, timezone, user and autologin mode.

## Risks

- R08.1: autologin after LUKS is read as "no login" by users on shared machines (low, medium). Mitigation: Q08.1, off when the root is unencrypted (superseded: was "/data").
- R08.2: wlroots/sway on Arrow Lake graphics misbehaves (medium, high on desktop). Mitigation: T08.3 on hardware; TTY variant works without it.
- R08.3: Mesa weight (+59 MB xz) makes the desktop pack large (certain, medium). Mitigation: D03.11, T03.6.
- R08.4: Wayland offers no isolation between same-uid apps (certain, medium). Mitigation: sandbox boundary (D08.5), honesty in docs.
- R08.5: no screen reader at v1.0 (certain, medium for blind developers). Mitigation: Q08.3; TTY keyboard-only operation.
- R08.6: tmux prefix `C-Space` collides with an editor binding (low, low). Mitigation: configurable in `~/.tmux.conf.local` (superseded path, was `/data/home/.tmux.conf.local`). <!-- privacy-check: allow: tmux dotfile suffix, not a hostname -->

## Open questions

- Q08.1: Decided 2026-12-24 (ruling 1.23): (a) yes, autologin when the root is encrypted (superseded: was "`/data`"), else no.
- Q08.2: Decided 2026-12-24 (ruling 1.23): (a) v1.0 if T08.4 shows the delta under 15 MB xz; otherwise (b) v1.1.
- Q08.3: Decided 2026-12-24 (ruling 1.23): (a) none for v1.0; (b) TTY only (`espeakup`) as a v1.1 milestone; say so on the website.

## Tasks

### T08.1 greetd login with autologin (done-check rewritten: bash, not tmux, is the TTY target, X21.8)
Depends: T03.9. Done-check: boot on an installed system with an encrypted root (area 4, X21.2)
unlocked by passphrase lands in a plain `bash -l` shell (superseded: was "the tmux session")
without a password prompt; `rang session` from that shell starts the tmux layout; logout shows
tuigreet; with the root unencrypted tuigreet shows at boot; `os.test=1` absent
means no root autologin on ttyS0 (`test/run.sh` fails without the flag). Out of scope: lock screen.

### T08.2 Status line and `os-netstate`
Depends: T03.9. Done-check: `test/run.sh 'cat /run/os/net.state'` prints `eth0 up`; killing the link prints `off` within 2 s;
`os-status` prints the three fields; CPU use of `os-netstate` under 0.5 % over 60 s. Out of scope: Wi-Fi hardware.

### T08.3 Desktop variant boots to sway
Depends: T03.6, area 2. Done-check: headless QEMU (`virtio-gpu`), session reaches sway, `swaymsg -t get_version` works,
`foot` window opens, `grim /tmp/s.png` writes a non-empty PNG. Out of scope: real GPU.

### T08.4 Portals and boxed apps
Depends: T08.3, area 5 boxes. Done-check: a box app opens a link in the host Chromium; `pw-cli ls Node` lists the PipeWire
nodes; size delta of the portal set recorded. Out of scope: Flatpak.

### T08.5 Agent window and screenshot helpers
Depends: area 6 broker, T08.3, T03.10 (dispatcher skeleton). Done-check: from the sandbox `grim` and `swaymsg` fail (no socket); `rang shot --window` prompts the human and
returns a PNG only after a yes; every call appears in syslog; `rang net login --json`, `rang clip read --json`, `rang clip write --json`,
`rang win list --json`, `rang win act --json` and `rang win agent --json` each exit 0 with the documented fields (`test/run.sh` where possible).
Out of scope: the broker itself.

### T08.6 Theme and contrast
Depends: T03.10 (dispatcher skeleton). Done-check: script computes WCAG contrast for every fg/bg pair of `os-dark`, `os-light`, high-contrast and
exits non-zero under 7:1 for text pairs; `rang theme --json`, `rang theme contrast --json` and `rang ui scale 1.5 --json` each exit 0 with the
documented fields (`test/run.sh` where possible). Out of scope: icon themes.

### T08.7 Keybinding table check
Depends: T08.3. Done-check: `rang keys` output equals the table of D08.9 (checked by a diff against a docs file) and `swaymsg -t get_binding_state` shows no duplicate bindings.

### T08.8 Retired (ruling 1.25/X21.8/X21.9): "Agent-shell session on core-vm" (boot-time tmux,
2 windows) assumed the agent-as-shell design. Replaced by `rang session` on demand (D08.2);
the equivalent check is now on that command, not on boot: `test/run.sh 'rang session >/dev/null
&& tmux ls'` lists the session with 2 windows (0 `agent`, 1 `sh`); `test/run.sh 'cat
/run/os/agent.state'` prints `off` with no network or credentials before `rang session` runs;
the status line shows the agent field. This Done-check moves to T08.1's scope since there is no
separate boot-time session task any more; T08.8's id stays retired rather than reused.
Depends: none. Out of scope: greetd (T08.1), installing the agents (T06.1).

### T08.9 gettext catalogue skeleton and the string-bypass CI lint (D08.7)
Depends: T03.10 (dispatcher skeleton). Done-check: `/usr/share/PRODUCT_ID/i18n/en.po` exists with every
current user-facing string of `rang`, `ao`, `vw` and the installer text extracted into it; a CI job fails
when a planted literal string is added to any of those tools outside the catalogue, and passes on the
clean tree. Out of scope: any non-English `.po` file; translation tooling beyond extraction and the lint.

### T08.10 `rang session` (new, X21.8/X21.9: the on-demand replacement for the retired boot-time tmux session, T08.8)
Depends: T03.10 (dispatcher skeleton), T08.1 (bash login shell; C27).
Done-check: from a fresh `bash -l` login (no tmux running), `rang session` creates the
2-window layout of D08.2 and attaches to it; running it again while attached/detached
re-attaches instead of creating a second session (`tmux ls` still shows one session named
`PRODUCT_ID`); `rang session --json` exits 0 with the documented fields; nothing starts this
automatically at login (`test/run.sh 'pgrep tmux'` after a fresh boot, before any manual
`rang session` call, finds nothing).
Out of scope: the tmux keybindings and window content themselves (D08.2, already specified).

### T08.11 Design of the launcher as the default surface (new 2026-12-25, ruling 1.36)

A small text box with autocompletion that launches programs, as the default surface of the OS in place of a terminal. Depends: none. Done-check and Out of scope: `plan/tasks.md`.
