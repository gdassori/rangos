# 8. Session and UI

Re-designed 2026-12-24 after rulings 1.24-1.29. Updated 2026-12-25 by ruling 1.36 (D08.10: the launcher is
the default surface); the decisions it touches carry a dated note and keep their earlier text.

## Scope

Login, the launcher (the default surface, D08.10), the TTY session (tmux, status line, launcher entry), the desktop session (greetd, sway, foot,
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
- Ruling 1.36 (2026-12-25): "non vogliamo un terminale come default dell'OS, ma una piccola textbox con
  autocompletion, che permette di caricare programmi, abbastanza eye-candy in linea con l'OS" (we do not
  want a terminal as the default of the OS, but a small text box with autocompletion that launches
  programs, fairly eye-candy, in line with the OS). Narrows 1.4 and X21.8's first clause; keeps 1.25/1.26
  (bash stays the login shell of the account). Design: D08.10.

## Decisions

### D08.1 Login: greetd in both variants, autologin after LUKS, bash not tmux as the TTY target (X21.8)
- Updated by ruling 1.36 (2026-12-25, D08.10): on the TTY variants greetd's `initial_session` runs
  `session-tty`, which starts the launcher's text skin on vt1 and falls back to `/bin/bash -l` on the same
  console if the launcher exits abnormally; on the desktop `session-sway` is unchanged and sway shows the
  launcher. The account's login shell stays bash (ruling 1.26), so ssh, `su` and the serial console are as
  below. The TTY variants take the launcher (Q08.4, decided (a)); T08.15 made the switch. Mechanism
  (greetd, autologin after the LUKS passphrase, tuigreet after logout) unchanged.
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
  Without it the serial line of the medium asks for a login that lets nobody in: the build locks every
  account, root's included (F152). The first two consoles of the screen need none.
- Rejected: getty autologin (no PAM session, no `XDG_RUNTIME_DIR` through elogind); always-ask login (friction
  after LUKS); `agetty` + `login` (no greetd `initial_session`); keeping tmux as the boot-time
  `initial_session` (X21.9 explicitly retires this, T08.8).
- Evidence: `apk info -s` greetd 625 KiB, tuigreet 2023 KiB; combined greetd+tuigreet root delta +1.16 MB xz (size job).
  Behaviour NOT verified here: T08.1.
- Q08.1 (below) asks the user to confirm autologin.
- As built by T08.1 (2026-12-26), on the installed system (the first console of the live medium is the
  installer's). The installer adds greetd, greetd-tuigreet, elogind, dbus, bash and tmux (`LOGIN_PACKAGES`,
  `install_login`), makes bash the shell of the account and takes the getty off `tty1` (tty2 to tty6 keep
  theirs, with the password, and so does the serial line where the installation asked for one, D02.10). Three files of `/usr/libexec/os`, copied from the medium:
  - `os-greetd start`: what init runs, as root, in place of the getty of the first console (the line
    `::respawn:` of `/etc/inittab`), and again whenever it ends (greetd ends when its login screen does, and the
    console must not stay empty). It writes the configuration of greetd for this start to `/run/os-greetd` and
    becomes greetd; what both say goes to the system log. The package's own service `greetd` is not used: its
    configuration is a fixed file, and the decision below is made at each start.
  - `session-tty`: the one place that names what a login starts, for the automatic login and for the one with
    the password alike: the launcher, and the login shell when it fails (T08.15, D08.10, "On the first
    console").
  - `os-status` (D08.2).
- When the user is logged in without the password. All of this must hold; if anything does not, or cannot be
  told, the login screen asks for the password:
  1. The filesystem at `/` is on a LUKS2 volume: the number of the device `/` is mounted from
     (`/proc/self/mountinfo`) has a device-mapper entry in the kernel (`/sys/dev/block/<number>/dm`), whose
     identifier is the one cryptsetup gives a LUKS2 volume (`CRYPT-LUKS2-<UUID>-<name>`), and
     `cryptsetup status` reads it back as LUKS2 with a cipher that is not the null one.
  2. The boot image opened that volume, and had no other way to than the passphrase. That is a conclusion, not
     a record: `nlplug-findfs`, which asks for the passphrase, writes no file and no log, and the init of
     mkinitfs says the same `Mounting root: ok` after a key file, so nothing in the running system tells the
     two apart (mkinitfs 3.15.0: the init read, the program by what it imports). So the image says it itself,
     and the rest is asked of this boot; the files in `/etc` are not asked, because they tell what the next
     image will be made from, not what this one was:
     - the image has the word `os.unlock=ask` on its kernel command line, once. `/usr/libexec/os/boot-image`
       (D02.9) puts it there, and only after it has looked into the initramfs it just made: its `init` and its
       `nlplug-findfs` are byte for byte those of the package mkinitfs, which take a key file only when the
       kernel command line names one; and it holds nothing that the features of the installer do not bring: no
       key file, no token plugin of cryptsetup, no file of a feature of one's own, and no second archive after the first
       (cpio would not list it, the kernel unpacks it). If that does not hold, or a step of the look fails,
       whatever it wrote, the image is made without the word, and the program says why. The word in `/etc/kernel/cmdline` never
       reaches an image. The image before the one in use has the word of its own build; an image from before
       this rule, or made by hand, has none and gets the login screen;
     - of the words about unlocking the kernel command line of this boot (`/proc/cmdline`) has exactly the two
       the installer writes to `/etc/kernel/cmdline`, once each, `cryptroot=UUID=` with the UUID of this volume
       and `cryptdm=` with its name; any other word with `crypt`, `luks`, `key` or `header` in it, and
       `rdinit=`, is one too many;
     - the LUKS2 header, read from the device the volume is on, has no token: a TPM (T04.9), a security key or
       a key in the kernel's keyring would open the volume without a question;
     - what cannot be read counts as a no.
     A task that adds a way to unlock (T04.9) gets the login screen from this rule without a change here.
     The whole rule takes about 30 ms on a machine with KVM (0.4 s in a fully emulated one); `test/greetd.sh`
     prints the time of each run.
     The limits, written down and not solved:
     - whoever sits at the machine can edit the kernel command line in the boot loader while Secure Boot is
       off, and write the word there; that person can as well start any other init;
     - when the root cannot be mounted, the init of mkinitfs gives a shell; whoever opens the volume there by
       hand, with a key file or otherwise, and goes on is logged in: the key was in that person's hands;
     - root can make any image and any answer (it can also log in as anybody). A program of a package that root
       has replaced is what the comparison goes by; `rang diff` reports it;
     - the one who typed the passphrase is taken to be the user of the machine.
  3. It is the first time in this boot: `/run/os-greetd`, on the RAM filesystem and root's, is made before
     greetd starts and is there from then on. A crash of greetd, a new start of it, a logout or an
     automatic login that fails all find it. greetd's own mark (`/run/greetd.run`) is a second one.
  4. The account, named by its uid in `/etc/conf.d/os-greetd`, exists and has a password that works, and
     `autologin=` in that file says `yes`.
  Nothing goes by a name, a label, a crypttab or the command line alone, which an unencrypted disk can carry.
  `os-greetd check` prints the answer to 1 and 2 with the reason, and the reason of the last start is a comment
  at the top of `/run/os-greetd/greetd.toml` and a line in the system log. What it does not claim: somebody who
  can write the disk of an unencrypted system can change these files too; that system has no secret to keep.
- The login screen: tuigreet with the 16 colours of the console set to the palette of D08.7/D08.10 (background,
  foreground, line, accent, warning, error); the product's name (`NAME` of `/etc/os-release`), the host name,
  the time, the name of the account filled in. Printable ASCII and a plain box only, which every console font
  of D03.7 has. The rows of tuigreet for a command, a session and the power are off: they need polkit or change
  what the login starts.
- The login comes after the services (F97, 2026-12-26). Until then `os-greetd` was a service of the runlevel
  `default`, and the services after it wrote their lines over the prompt. No order inside the runlevel cures
  that: `local` declares `after *` and is started last whatever another service declares. So init starts the
  login, as it does every getty, once `openrc default` has ended: nothing of the runlevel is left to write.
  - Up to that moment the screen has the messages of the start, as they come; then the login clears it.
  - A service that did not start is named in a line above the launcher's box (above the prompt when the launcher
    fails), by `session-tty`, after either way to log in: `Did not start: <names> (see /var/log/messages)`. It compares the runlevels `sysinit`, `boot` and
    `default` with what OpenRC has as started; the reason is in the system log, which the account can read
    (group `wheel`). A service of ours that runs once and is over says so (`service_set_value done yes`,
    `os-try-gc`). The login screen itself does not say it;
    a daemon that starts and ends later is not told.
  - The login waits until the services of `default` have been started, in whatever order they are, and not for
    the network: iwd, NetworkManager and chronyd (T11.21) go to the background without one (their scripts read;
    chronyd without a network measured, 10 ms), and a service that waits for a connection does not belong in that
    runlevel. Whatever is slow there is waited for, and a
    service that never comes back keeps every login away, on this console as on the others, whose gettys have
    always been started in the same way.
- The desktop on an installed system (T08.22, 2026-12-28).
  - What it is. Its packages are those of `PACKAGES_desktop` that no other list brings, in
    `/usr/share/PRODUCT_ID/desktop.packages`, which `build.sh` writes from the recipe; the installer
    (`desktop = "yes"`, D11.1) and `ao add PRODUCT_ID-desktop` / `ao rm PRODUCT_ID-desktop` read it. **That name
    becomes the real meta package (X21.4) once the repository of the project is published (T11.18)**: until then
    `ao` puts the packages of the list in its place, and nothing else changes for the user then. `ao rm` of the name
    takes every package of the list that `/etc/apk/world` has, also one that was asked for by its own name, and its
    plan says so. The move to the real package has to put its name into `/etc/apk/world` where all of the list is
    there, and take out the names of the list in the same commit, but for those the person wants to keep by name:
    or they stay when the package goes. The session files
    (`session-sway`, the configurations, the wallpapers where the medium has them; without them the ground is
    the colour of the theme) are on every installed system, also one without the desktop, so that adding the
    packages later is all there is to it.
  - What is different on each machine (F82, 2027-01-02): a laptop whose audio needs `sof-firmware` (the installer's
    firmware map, D11.1) has it in the same list, so it comes with the desktop, at the installation or later, and
    goes with it. The installer adds it to the installed system's copy. With the real meta package it has to come
    from somewhere else, because a package is the same on every machine. Only the choice is tested, in a container;
    that such a laptop then plays sound is for T03.7 and T03.8.
  - Which session a login gets is asked at each login, by `session-tty`, and set nowhere: the desktop where sway
    and `session-sway` are, or else the text session. `os-greetd` and the account's shell are as before.
  - A desktop that ends with status 0 (a logout) or is told to end (HUP, INT, TERM) ends the session. Any other end
    leads to the text session in the same login, with one line above the box: "The desktop did not start (status N)"
    or "The desktop ended (status N)", and where its log is. What tells the two apart is a mark that sway leaves
    when it has a screen and has read its configuration. The desktop is not started again before the next login,
    so there is no loop.
  - A machine without a graphics card. sway waits ten seconds for one and then ends. `session-tty` says on the
    console that the desktop is being started, and, if `/dev/dri` has no card, that a text session comes if none does
    in ten seconds. Measured in a virtual machine without one: sway gives up after 10.2 s, and the text session is there
    13.5 s after the login (under emulation). The wait is kept although `simpledrm` is in the kernel: when the driver of the card takes
    over from it, the first card is gone before its own is there, and that can take seconds; and firmware that
    leaves no framebuffer gives simpledrm nothing. That no machine needs the wait can therefore not be shown (from how
    the kernel works; not measured on hardware).
  - `ao rm` refuses to take `sway` away while a sway runs. The running one would go on, but its keys, its launcher
    and the question before leaving start programs of those packages: no terminal, and no way out. The refusal
    says to log out and do it on a text console.
  - The services of the desktop (F138, 2027-01-02): `build.sh` writes those the desktop variant
    enables in the default runlevel beyond core-hw (`bluetooth` now) to
    `/usr/share/PRODUCT_ID/desktop.services`, next to `desktop.packages`. The installer enables
    them on a system installed with the desktop; `ao` enables them when all packages of
    `desktop.packages` are installed and disables them when one is removed, as part of the same
    commit of `/etc` (also in `rang apply` and `rang update apply`). A service whose init script
    is gone is disabled with its package, so no login reports it as "Did not start".
  - Tests: `test/installer-desktop.sh` (the choice, no VM), `test/session-sway.sh` (the ends of a session, no VM),
    `test/desktop-installed.sh` (one install, two machines).
  - The film of a run (ruling 1.44) shows this session. Its disk is installed from the core-hw image, for the wallpapers.
    That costs the test nothing that counts: core-hw starts as fast as core-vm (D10.8), and during an install with the
    desktop and a browser 1.5 of the machine's 2 GiB of memory stay free.
- Test: `test/greetd.sh` (one install; the disk, a copy of it on an unencrypted root, and the live image without
  `os.test=1`), with keys typed at the machine's keyboard and the console read back.

### D08.2 TTY session: `rang session` tmux layout on demand, and the status line (superseded trigger, X21.8/X21.9)
- Updated by ruling 1.36 (2026-12-25, D08.10): `rang session` keeps its meaning and stays on demand; it is
  now reached from the launcher (row `session`) as well as from a shell. The `M-Space` popup runs the
  launcher's text skin (`os-launcher --popup`) in place of `vw run .../launcher.view`, which is retired; a
  program chosen in the popup opens as a new tmux window. The popup's fallback to a plain shell stays. The
  status fields of `os-status` are also drawn by the launcher on vt1 (last row) and under the desktop card.
  "Rejected: a custom TUI shell (views cover it)" below is narrowed: the launcher is a text box that starts
  programs, not a shell (no job control, no scripting, no pipes).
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
- As built by T08.10 (2026-12-26). The verb starts the session detached (`new-session -d`, then
  `new-window`) and then attaches, so that both windows are there at the first attach; the effect is that of
  `-A`. The window `sh` is the login shell of the account (F71): bash on an installed system since T08.1,
  busybox ash on the live medium. The window `agent` runs `rang agent start` and, when that ends for any reason (no agent, no network,
  the person left it), says so with the exit status and becomes that login shell. When the verb starts the tmux
  server it sets the options below, then reads the files tmux itself reads (`~/.tmux.conf` and the others), so
  the person's own settings win; a server that runs already keeps its options. Inside the session the verb does
  nothing and exits 0; inside another session of the same server it switches to the layout; inside another tmux
  server it refuses (exit 1). With no terminal, or with `--json`, it starts the session and attaches nothing.
  `--json`: `session`, `started`, `attached`, `windows`. Of the keys without prefix above `M-Space` is bound
  (T08.17, D08.10); the others are not bound yet.
- Launcher (superseded by T08.17, 2026-12-27: command, size and fallback as in D08.10, "As built, T08.17"):
  `tmux display-popup -E -w 80% -h 80% 'vw run /usr/share/PRODUCT_ID/views/launcher.view'` (area 7 owns the
  file; user copies under `~/.config/PRODUCT_ID/views` shadow it, superseded path, was
  `/data/views`). If the view binary fails, the popup falls back to a plain shell.
- Status line (`status-interval 5`, right side `#(os-status)`):
  `agent:<id|off>  net:<SSID 72%|eth|portal|off>  bat:<87%+|23%-|n/a>  <HH:MM>`.
  `os-status` is a shell script (no polling of NM): it reads `/run/os/agent.state` (area 6 writes it; any
  registered agent id, e.g. `claude`, `smith`, or `off`, not a closed enum) and `/run/os/net.state` (written by `os-netstate`, below) and
  `/sys/class/power_supply/BAT*/{capacity,status}`. The field is red under 15 % battery (not while it charges) or with `net:off`.
  While `os-diskwatch` has a notice (`/run/os/disk.notice`, from 90 % of the disk on, D04.10) there is one field more before the
  time, `disk:full`, red; the login shows the text.
  tmux expands the output of `#(...)` once more (seen with 3.8a: `#{...}` and `#[...]` take effect, a nested
  `#(...)` is dropped), so `os-status` doubles every `#` that comes out of a file. On a terminal it prints plain text.
  With `--plain` too: that is the line the launcher shows under its box (F98), asked for when a state file or
  the minute changes, so what `net.state` means is known in one place.
- **`/run/os/net.state`, the interface (T08.2).** One line, mode 644, replaced by a rename; no file means `off`.
  Its last word says how to read it:

  | Line | Meaning | `os-status` shows |
  |---|---|---|
  | `off` | no network card with a link and an address | `net:off`, red |
  | `eth0 up` | that interface has a link and an address | `net:eth`; for a name that does not begin with `e`, the name |
  | `<SSID> 72%` | Wi-Fi, as NetworkManager has it; the last word is the strength | the line |
  | `portal` | connected, and NetworkManager reports a captive portal | `net:portal` |

  The SSID is one line without control, invisible or reordering characters (each is a `?`), at most 20
  characters (a longer one ends in `~`). It is not escaped for tmux or a shell: that is the reader's part.
- `os-netstate` (OpenRC service, `supervise-daemon`, every variant and the installed system; the login comes after
  every service, F97; this one does not wait for what brings the network up): `rang` under a second name
  (`cli/src/netstate.rs`), one process with two sources, asleep until one of them has something:
  - the kernel, through a netlink socket: links and addresses. It alone decides between `off` and connected.
    NetworkManager cannot: it goes on saying "connected" for 6 s after a carrier is lost (seen with 1.58.1), and says nothing
    while it restarts. core-vm has only this source; its busybox `ip` has no `monitor`, and iproute2 is not added for it;
  - NetworkManager, where it is installed, for the SSID, the strength and the portal: its D-Bus signals, through one
    `dbus-monitor` (superseded: was `nmcli monitor`, which has no event for the strength). A signal leads to one
    `nmcli` call, at most one in 2 s, and one in 30 s for the radio's own; its content is not read. The bus outlives a restart of NetworkManager.
    What it signals while `dbus-monitor` is away is lost, so there is one question each time it listens again,
    known by the first thing it writes: it writes nothing before the bus has made it a monitor. (A question at its
    start could come too early, and one after a fixed pause would be a guess.) It is started again after 1 s, 2 s and
    so on up to 60 s, and the row begins again only after one that lived for 60 s.
  - A question without an answer is asked again after 2, 4, 8 and 16 s, not while there is no link. So long the line
    stays, which is what a restart of NetworkManager needs; then a name, a strength or `portal` that nobody confirms
    gives way to `<if> up`, until the next signal or subscription leads to an answer.
- Only interfaces of a network card count: a VPN or a bridge is not shown. With a cable and Wi-Fi the cable is shown.
- `portal` needs the connectivity check of D03.5, which no variant configures yet: until then a portal reads as connected.
- The dispatcher of NetworkManager is in the image but not used: it knows nothing of the strength or of the carrier.
- tmux options: `mouse on`, `set-clipboard on` (OSC 52 copy to foot or the terminal), `escape-time 10`,
  `history-limit 50000`, `default-terminal tmux-256color`.
  Colours (F93, 2026-12-26): the dark palette of D08.7, set by `rang session` before the person's files are read,
  so `~/.tmux.conf` has the last word. tmux 3.8 draws everything of its own (bar, panes, messages, menus, copy
  mode) with ten named theme colours; those get the palette on a terminal of 256 colours or more, and the console's
  own white, cyan and black on one with less (tmux would turn the accent into dark blue, 1.6:1). Every text is
  7:1 or better. The error colour `#ff6b6b` is 6.5:1 on `#14161b`, too little for text: the alert of `os-status`
  is black on it (7.6:1), bright white on red (7.7:1) on the console. T08.6 takes these values into the one file.
- Console font: `os-locale` sets Terminus `ter-v28n` on framebuffers 2000 px wide or more (D03.7).
- Rejected: screen/zellij (tmux is in the base, D4); a custom TUI shell (views cover it).

### D08.3 Desktop session: greetd, sway, per-user services
- Updated by ruling 1.36 (2026-12-25, D08.10): after `exec sway` the vendor config starts the launcher
  (`exec os-launcher --resident --show`), resident for the whole session, shown at session start in its home
  state and toggled by the launcher key (D08.9). An empty sway with nothing to type into is no longer the
  first screen. Nothing else in this decision changes.
- Built by T08.3 (`cli/data/session/session-sway`, `sway.config`, `foot.ini`; `build.sh` installs them where there is a
  sway). Changed there, with the reason:
  - sway is not `exec`ed: the script waits for it and then ends the bus. With lingering on (the boxes, area 5) the directory
    outlives the login, and the address would be taken at the next one. The script ends with sway's status.
  - What sway and its programs say goes to `~/.local/state/PRODUCT_ID/sway.log`, the one of the last session: on the
    console it showed for a moment between sway and the login screen.
  - The bus (review of T08.3, 2026-12-28). sway starts only once our own `dbus-daemon` has written that it listens (10 s
    at most); if it does not, there is no desktop, and a line on the console says why. dbus-daemon takes the address of
    another bus without a word. **A second desktop session of the same account is refused** while the first runs: the
    script holds a lock (`$XDG_RUNTIME_DIR/session-sway.lock`) from its start to its end, and its bus holds it too, so
    that after a KILL of the script there is a session for as long as that bus lives, whether it listens already or not;
    a service that the bus starts does not get it. It also looks whether another bus listens at the address. The reason:
    on one bus the portals and the notifications of both would show in the first, and its end would take the bus from
    the second. A socket nobody listens on is replaced. A TERM or HUP to the script ends its sway and its bus, and waits
    for both; no other bus is touched. Tested without a VM by `test/session-sway.sh`.
  - All of the script runs in the environment of the login shell, `rang theme` as well as sway. The configuration directory
    is `XDG_CONFIG_HOME` if that is absolute, else `~/.config`, for `rang theme`, sway, swaynag and foot alike. foot's
    own file cannot name a variable: when the directory is another one, the session gives foot a file with the path in it,
    in `$XDG_RUNTIME_DIR/PRODUCT_ID/xdg`, first in `XDG_CONFIG_DIRS`.
  - **The first keys after a change of console (F149, 2026-12-28).** They were lost, after each question on console 12 too.
    The cause is in wlroots (0.20.2, the libinput backend): when the session is active again it calls `libinput_resume`,
    which opens the devices and queues that they are there, and nobody reads that queue until libinput's descriptor has
    something new. So sway had no keyboard until the next key, however long that took; that key reached no window, nor did
    those behind it until the window had taken the new keyboard (up to 0.3 s under emulation). They went nowhere: the
    keyboard of sway's console is off (`K_OFF`), and none of them was in the queue of that console. Decision: `os-privd`,
    which runs as root and has to do with consoles already, watches `/dev/input` (inotify) and sends a `change` uevent of
    an input device after each opening of one; libinput has bound its udev socket before it opens the first, so the uevent
    is there to be read when it is done. It changes nothing else, needs no clock and works for every change of console,
    not only for a question. To be taken out when wlroots reads the queue itself.
    What is typed before sway has its devices again (0.5 s under emulation) still goes nowhere.
    When the watch cannot be had or ends (the kernel removes `/dev/input` with the last input device), the daemon says so
    in the system log, once for each cause, and tries again after 1 s, then at longer and longer intervals up to 60 s, for
    as long as it runs; that it works again is logged too. Until then the first keys may be lost as before, and requests
    and questions are not affected.
  - `rang theme` writes the colours of sway, foot and swaynag anew before each session, and names the wallpaper of the
    theme, which `swaybg` draws. `swaybg` and `font-dejavu` are packages of the desktop now: without a font foot
    opens no window.
  - The vendor configuration has the keys of D08.9 whose program exists. Not there yet: `os-display` (the scale is what
    `rang ui scale` says), `os-session-audio`.
  - Where the configuration is (T08.22, 2026-12-28; it was in `/etc/sway` and `/etc/xdg/foot`). Those are files of the
    packages sway and foot: on an installed system `apk` would leave its own beside ours as `.apk-new`, or ours
    would be a change in the git of `/etc` that nobody made. So nothing of the desktop is written to `/etc`:
    `session-sway` starts sway with `/usr/share/PRODUCT_ID/sway/config`, and puts `/usr/share/PRODUCT_ID/xdg` first in
    `XDG_CONFIG_DIRS` for foot. For every account of a machine, the administrator has `/etc/sway/config.d/*`, which
    that file includes last. A user's own `~/.config/sway/config` (or `~/.sway/config`) counts alone; it can include
    the file of the product and overrule it. foot does the same with `~/.config/foot/foot.ini`.
- `session-sway` (script in the overlay) does, in order: export `XDG_SESSION_TYPE=wayland`,
  `XDG_CURRENT_DESKTOP=sway`, `XDG_SESSION_DESKTOP=sway`; require `XDG_RUNTIME_DIR` from elogind (abort with a message
  otherwise); start `dbus-daemon --session --address=unix:path=$XDG_RUNTIME_DIR/bus --nofork --nopidfile`
  and export `DBUS_SESSION_BUS_ADDRESS` to that fixed address (boxes and portals find it without negotiation);
  start `os-session-audio` (D03.10); `exec sway --unsupported-gpu` is NOT used; `exec sway`.
- Vendor config `/usr/share/PRODUCT_ID/sway/config` (as built: started with it by `session-sway`, see above); the user's
  `~/.config/sway/config` (on `/home`, the installed root) includes the vendor file and overrides. Output scale is
  chosen by `os-display` from the panel's physical size: scale = clamp(round(dpi/96 x 4)/4, 1, 2.5)
  (sway supports fractional scale); the user can pin it.
- Input defaults: libinput touchpad `tap enabled`, `natural_scroll enabled`, `dwt enabled`;
  keymap from the installer (D03.15: `XKB_DEFAULT_LAYOUT` and `_VARIANT` from the login shell, so no
  `xkb_layout` line; one in the user's own configuration wins); `repeat_delay 300`, `repeat_rate 40`.
- Idle: `swayidle` locks with `swaylock` after 10 min, DPMS off after 15, never suspend automatically on AC
  (the user opts in). Lock uses the account password (PAM).
- **As built, T08.25 (2027-01-02).** `rang lock` is the one way to lock, for the key (`Mod+Ctrl+l`), the row `lock` of the
  launcher, idleness, the sleep and a login on another console. It ends when the screen is locked.
  - Behind it stays a holder that waits for swaylock. A locker that dies is started again: sway keeps the screen
    covered without one, and then nothing takes a password. While the screen is locked the file `session-sway.locked`
    in `XDG_RUNTIME_DIR` says so, and the holder has a lock on it, so there is one at a time.
  - A sway that dies while the screen is locked ends the session: `session-sway` reads that file and ends with 0, as
    after a logout, and the login screen asks for the password. The text session that follows a crash otherwise (T08.22)
    would give a shell to whoever made the locked desktop crash. swaylock ends with 0 then too, as after the right
    password, so the holder asks whether sway is still there before it takes the file back.
  - The watcher is swayidle, started by `rang lock --watch`: ten minutes to the lock, fifteen to the dark, other times in
    `lock.conf` (rang(1)).
  - Before a sleep, whoever asked for it (`rang power suspend`, the lid, the battery, F106), elogind runs `os-lock`, a
    name of `rang`, as root, and the machine sleeps when that has ended: each desktop is locked then. This has no
    setting. A desktop that cannot be locked does not stop the sleep; the system log says so. swayidle has a
    `before-sleep` of its own, which guarantees nothing here: holding a sleep up needs polkit, and there is none (D03.5).
  - The screens are lit again by `rang lock --light`, which asks sway until they are. On a card without a table of
    colours (the plain one of QEMU is one) the first `output * power on` after they were dark fails, and sway says so
    only in its log: wlroots 0.20.2 sends the table with it. Found on an installed disk, 2027-01-02.
  - The live medium never locks: its account has no password (build.sh), and nothing could open the screen again. What
    tells it from an installed system is the git repository of `/etc`. The screens do go dark there.
  - The ring is always there, in the colours of the theme over its wallpaper: without it a locked screen looks like a
    desktop without windows. What was typed is not shown, the last key is a mark on the ring.
  - Limits. It is no wall between the programs of one account: each of them can end the locker with a signal. A person
    who locks the password of the account itself (`passwd -l`) on an installed system locks themself out, as they do
    at the login; the way back is the live medium.
- Xwayland: not installed (1.7 MiB, not needed by Chromium Wayland); boxes that need X use their own.
- Evidence: sizes `apk info -s`: sway 496 KiB, foot 479, grim 38, slurp 38, wl-clipboard 77, mako 112, swaylock 64, swayidle 30.
  The whole graphics set is dominated by LLVM and Mesa (D03.11). Verified by T08.3 (`test/desktop.sh`, `test/session-sway.sh`): a login
  reaches sway on a virtio-gpu card, foot opens with its key, grim takes a picture.
- Rejected: seatd + profile snippet (D03.3); `dbus-run-session` (random socket path breaks boxes); a display manager other than greetd.

### D08.4 Terminal, notifications, clipboard
- Updated by ruling 1.36 (2026-12-25, D08.10): foot stays the terminal and `Mod+Return` still opens it, but
  it is no longer the default surface. foot also hosts every text program the launcher starts on the
  desktop (one window per program, the argv passed to foot, no shell in between) and, until the surface skin
  exists or if it fails its budget, the launcher itself (`app_id` `PRODUCT_ID.launcher`, floating).
- Terminal: foot (479 KiB; server mode `foot --server` started by the session so new windows open in ~ms). `foot-terminfo`
  in the core. Default font DejaVu Sans Mono 11 (D08.7).
- As built (T08.5): `mako`, `libnotify` (`notify-send`) and `wl-clipboard` are packages of the desktop: 112, 74 and
  77 KiB installed, and nothing else comes with them (`apk --simulate` on the desktop set, 131 to 134 packages). sway
  starts mako with the colours that `rang theme` writes, and a notification stays for 10 s (by itself mako keeps
  them for ever; `makoctl history` has the last ones). The agent has no `wl-copy`: it asks (D08.5).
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
| Screenshot of one window | `rang shot --window [<id>]` (grim) | ask each time | until that window is closed |
| Screenshot of a region | `rang shot --region` (the person draws it with slurp, then grim) | ask each time | none |
| Screenshot of whole output | `rang shot --output` | ask each time | never persistent |
| Read window tree and titles | `rang win list` (without the titles), `--titles` | ask once per session, the titles apart | session |
| Mark or move its own agent window | `rang win agent [attention / move <n>]` | allowed; it never takes the focus: what the person types at that moment, a password into a browser too, would go to the agent. It is marked as urgent, and the person goes there; a move takes neither the focus nor the view along | n/a |
| Launch an application | `rang open <desktop-id>` | allowed for the applications of the system (`/usr/share/applications`, root's files and programs, those the launcher lists); refused otherwise | n/a |
| Close, move or resize other windows | `rang win act ...` | ask each time | none |
| Read clipboard | `rang clip read` | ask each time | none |
| Write clipboard | `rang clip write` | allowed, notification | n/a |
| Synthesize keyboard or mouse input | not provided (no `wtype`, `ydotool`) | denied | none |

- As built (T08.5, 2026-12-28). `cli/src/desk.rs` is the half of the caller, `cli/src/deskd.rs` that of `os-privd`: no
  second daemon and no second prompt. A caller needs one thing, `/run/os/priv.sock`.
  - `os-privd` finds the desktop itself: the sockets in `/run/user/<uid>` on which, by what the kernel says, `/usr/bin/sway`
    of that account listens. It starts grim, slurp, `wl-paste`, `wl-copy` and `notify-send` by their absolute paths, as the
    account and with an environment made from nothing, for 10 s at most (60 to draw a region), and reads at most 32 MiB
    of a picture and 1 MiB of the clipboard. Only an application of `rang open` gets, of the session, the variables that say
    where its configuration is. sway is talked to directly, with commands made of numbers.
  - A picture and the clipboard are taken before the question: while console 12 is in front the desktop draws nothing, and so
    what was agreed to is what is handed out. What was taken is held in memory, for the one request whose turn it is, is given
    to nobody, and is dropped at a no, at a timeout, and when the client goes away.
  - A yes until a window is closed holds for its `foreign_toplevel_identifier`, 128 random bits, never for its number or name;
    a command to a window looks again after the yes whether the number is still that window, once the desktop is back on
    the screen: while another console is in front sway has no screen, and then no window in its tree. These answers are in the memory of
    the daemon only. `D` is a no to the verb, not to the number of one window.
  - The program of a window is what the kernel says; its app and title are what the program says: in quotes, cut after 100
    characters, in the question, the list, the log and the notification, where they are the title, in which nothing is markup.
  - The question for the clipboard has the number of its characters. Neither log has its text.
  - Without a desktop that is the answer (D03.7): exit status 0, `"available":false` and a reason.
  - `rang win agent` does not find the window of a program in tmux, whose server belongs to no window; it says so. The window of
    `Mod+a` has the agent without tmux.
  - Changed: every call is in syslog, but a notification is shown only where nothing was asked (the clipboard was written, a yes
    that was remembered): the question is the notice for the others. No thumbnail: the picture would stay on the screen, over
    what it shows. `rang open` asks nothing about files of the user, which any program of the account can write: refused.
- Every helper logs the request to syslog `user.notice` and shows a mako notification (see above). Images are
  written to `/home/<user>/Pictures/Screenshots/` (superseded path, was `/data/home/<user>/...`) (agent captures to `.../agent/`, deleted after 7 days).
- Honest limit: outside the sandbox the same-uid human session is unprotected; this is a convention plus
  the sandbox boundary, not isolation between desktop apps.
- Rejected: sway `permit/reject` per-program policy (sway 1.12 has no such command); granting the agent `SWAYSOCK` with a command filter (the IPC socket is all or nothing).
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
  Accent `#6fb1ff`, warning `#f2c94c`, error `#ff8585` (T08.6, F37: at least 7:1 against both background and card); none of the status colours is the only signal (text
  labels accompany colour).
  For T08.6 (F98, 2026-12-26): foot draws `dim` text at 5.9:1 on this ground by itself. Its `dim7` has to be the
  muted text of D08.10 (`#a9b4c6`, 8.6:1, seen on a picture) and its `regular7` the foreground, or foot does not
  apply it. The film's test disk has both; no file of the product configures foot yet.
- Accessibility v1: keyboard-only operation for everything in the table below; font and UI scale
  (`rang ui scale <1.0-2.5>` sets the scale of sway's outputs, with which windows and text grow; the font size of foot,
  swaynag and mako stays, or text would grow twice, F133); high-contrast variant of the palette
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
Updated by ruling 1.36 (2026-12-25, D08.10): the Launcher row is rewritten and three rows for keys inside the
launcher are added; the launcher's full key list is in D08.10. The swap of `Mod+Space` and the agent key is
not applied here: it is Q08.5.
Updated by T08.18 (2026-12-28), Q08.5 (a): `Mod+Space` and `Mod+d` are the launcher's; the agent window (T08.5)
gets `Mod+a` (bound since T08.5: a foot of its own app id, floating, in the scratchpad, with `rang agent start` in it; the key
shows and hides it, and opens it when there is none). `rang keys [--json]` prints the bindings of the vendor configuration of
sway, in which a line `#: <what it does>` stands before those of one action, and the keys inside the launcher,
from the table that its `F1` shows. T08.7 compares both with this table.

**Shipped binding check (T08.7).** The table below describes the design, including actions
that are not implemented yet; it is not a claim that every row has a vendor binding.
The exact currently shipped desktop and launcher help is recorded in
[`docs/keys-desktop.txt`](../../docs/keys-desktop.txt) and
[`docs/keys-tty.txt`](../../docs/keys-tty.txt). The latter is the launcher on a system
without sway, not a listing of all tmux commands. The desktop help follows Q08.5(a):
`Mod+Space` and `Mod+d` are the launcher; `Mod+a` is the agent window.
The separate floating Shell, Lock, screenshot, notification, media/brightness and
desktop Key help rows below are not vendor sway bindings yet. Keep those documented
as planned, not as shortcuts that work today. The check compares the actual
`rang keys` output with the two docs files, and counts all vendor `bindsym` chords
within each mode, including the resize mode. Personal sway includes and runtime
binding state are outside this check; `get_binding_state` reports a mode, not the
binding table. New implemented bindings must update the docs files and pass the check.


| Action | Desktop (sway) | TTY (tmux) |
|---|---|---|
| Terminal | `Mod+Return` (foot) | `M-Enter` (in tmux: new shell window; in the launcher on vt1, empty box: the account's login shell with `-l`, D08.10) |
| Agent window (scratchpad, toggle) | `Mod+a`, as on the TTY | `M-a` |
| Launcher (superseded 2026-12-25: was "view in a floating foot"; now the launcher of D08.10) | `Mod+d` (Q08.5 proposes `Mod+Space`, keeping `Mod+d` as a second binding) | home screen of vt1; `M-Space` popup in tmux; `rang launcher` from a shell |
| Run the selected row in a terminal (inside the launcher) | `Alt+Enter` | `M-Enter` |
| Run row 1..9 (inside the launcher) | `Alt+1`..`9` | `M-1`..`M-9` (the launcher has the keyboard while it is open) |
| Hide the launcher / clear its box | `Esc` | `Esc` (clears; on vt1 it does not hide) |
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
| Lock | `Mod+Ctrl+l` | none: a text session is left with `log out` (T08.25) |
| Reload / exit confirm | `Mod+Shift+c` / `Mod+Shift+e` | n/a |
| Screenshot region to file + clipboard | `Print` / `Mod+Shift+s` (user keys, not the agent) | n/a |
| Screenshot window / output | `Alt+Print` / `Shift+Print` | n/a |
| Dismiss / restore notification | `Mod+n` / `Mod+Shift+n` | n/a |
| Volume, mute, mic mute | `XF86Audio*` -> `wpctl` | n/a |
| Brightness, keyboard backlight | `XF86MonBrightness*`, `XF86KbdBrightness*` -> `brightnessctl` | `rang brightness` |
| Key help | `Mod+F1` (view) | `M-?` |
Rule: no binding uses `Mod+Ctrl+Alt` combinations; every binding is in `/usr/share/PRODUCT_ID/sway/config` with a
comment, and `rang keys` prints the table from that file (so the help view and docs cannot drift).

### D08.10 Launcher as the default surface (ruling 1.36)
Added 2026-12-25 (T08.11). Ruling 1.36, as said: "non vogliamo un terminale come default dell'OS, ma una
piccola textbox con autocompletion, che permette di caricare programmi, abbastanza eye-candy in linea con
l'OS" (we do not want a terminal as the default of the OS, but a small text box with autocompletion that
launches programs, fairly eye-candy, in line with the OS). Mock-up: `plan/notes/launcher-mockup.html`,
rendered to `plan/notes/launcher-{desktop,tty}-{dark,light}.png`.

**What the ruling changes and what it leaves alone.**

| Earlier ruling or decision | Effect of 1.36 |
|---|---|
| 1.4 "Solo TTY + tmux" (v0) | Narrowed. The TTY variants stay text-only and tmux stays in the base, but what the user meets after login is the launcher, not a shell prompt or a tmux layout. |
| 1.3 "Agente come shell", already superseded by 1.25 | Unchanged: the agent is a program. It gains one more entry point: free text typed in the launcher, handed over only on an explicit Enter (X4). |
| 1.25 / 1.26 bash is the login shell | Kept. The account's shell in `/etc/passwd` stays `/bin/bash` (ssh, `su`, the serial console, scripts and both agents need it). Only the command greetd starts on vt1 changes (D08.1 note). |
| 1.27 / 1.30 QX1 explicit lookup, local hint, never an agent | Kept and reused: the launcher reads the same local command data as `ao which`; nothing installs without a keypress; no agent is called while typing. |
| X21.8 "bash login on TTY ... `rang session` starts tmux on demand", X21.9 no boot-time session | Superseded for the first clause on vt1 (launcher, not a bare bash prompt), pending Q08.4; kept for the rest: no tmux at boot, `rang session` on demand. |
| Questionnaire "sway + foot + grim", D08.3, D08.4 | Kept. foot stays the terminal; it stops being the first thing a user must open. |
| D7 / D07.7 "views are the UI", launcher as a view | Narrowed: the launcher is a component of its own (a view cannot own a text box with ranked completion over five sources); views are one of its sources and one of its targets. `launcher.view` is retired (D08.2 note). |
| D08.9 keys | Extended (table below); one change is a question (Q08.5). |

**Decision.** One launcher, built by us in Rust, with **one core and two skins**.

- Core (library crate `launcher` in the `views/` workspace, next to `view-core`): the index of the five
  sources, the matcher, the ranking, and the resolver that turns the selected row into an `Action` holding an
  argv. It has no drawing code. `rang launcher query --json <text>` prints the ranked rows and the argv each
  would run, without running anything: this is what the tests and the agent skill use.
- **Text skin** (ratatui + crossterm, the stack `vw run` uses, D07.2): a small box, 76 columns wide, drawn in
  the upper third of the screen; the rest of the screen is empty except for the status fields of D08.2 on the
  last row. It is the skin of `core-hw` and `core-vm`, of the tmux popup inside `rang session`, and the
  fallback of the desktop.
- **Surface skin** (desktop): a `wlr-layer-shell` surface on the `overlay` layer with exclusive keyboard
  focus, 680 px wide at scale 1, rounded card, its own soft shadow, drawn in software into a `wl_shm` buffer
  (no GL, so it also works on `virtio-gpu` and the headless backend CI uses). Same rows, same keys.
- Same binary, `os-launcher` (in `/usr/libexec/os/`, like the other session helpers); the user-facing verb is
  `rang launcher [show|hide|toggle|query|bench]`. The name is Q08.6.
- A third mode, **plain**: when `TERM=dumb`, when stdout is not a terminal that can address the cursor, or
  with `--plain`, the launcher is a line prompt (`> `; Tab prints the matches as numbered lines; Enter runs).
  It is what the serial console, a braille display or a screen reader on the console get (see Accessibility).

**Where it runs, and what the user sees after login.**

| Variant | After login | Where a launched program appears |
|---|---|---|
| `core-hw`, `core-vm` (vt1) | greetd's `initial_session` runs `session-tty`, which starts the text skin on the console: the box, an empty text field with the cursor in it, the five most used entries under it, the status fields on the last row. No shell prompt, no tmux. | In the foreground on the same console. When it exits the launcher is back. |
| `desktop` (sway) | sway starts with the wallpaper and the surface skin open in its home state (the card, the most used entries, the status fields under it). The first launch or `Esc` hides it; the launcher key brings it back over anything, fullscreen windows included. | GUI program: its own window. Text program: a foot window. |
| Inside `rang session` (tmux, either variant) | `M-Space` opens the text skin in a tmux popup (`display-popup -E`). | A new tmux window named after the program. |
| Serial console, ssh | bash, as today (the harness's `os.test=1` root shell is untouched). `rang launcher --plain` works there. | Foreground. |
| Live/installer medium | Unchanged by this decision: the installer owns the first screen (area 11). After `installer` exits, the same `session-tty`. | As above. |

The process on vt1 is supervised by `session-tty`, a short script: it runs the launcher, and when the launcher
exits with a status other than "log out" it starts `bash -l` on the same console and prints one line saying
so. A broken launcher can therefore never leave a console with nothing on it. (Q08.4, decided 2026-12-25: (a),
the TTY variants have it as well as the desktop.)

**On the first console** (T08.15, 2026-12-27; `cli/data/session/session-tty`, tested by `test/login.py`).
- The launcher runs with `--home` and is left in one way, the system row `log out`: status 0, `session-tty` ends,
  and the login screen comes back. `Esc` does not leave it. In a launcher started by hand the row says that only the
  one a login started can end the session; it needs no verb of `rang`.
- Every other status (3, a signal, a program that is not there) gives the login shell of the account on the same
  console, blank but for `The launcher ended (status N). This is a shell: exit logs out.`; the status is in the
  system log too. The launcher is not started again in that login, so the bound on a launcher that always fails is
  one start for each login, and a login after the first of a boot needs the password.
- `session-tty` starts it with job control, so that the console comes back to it when the launcher is killed
  while a program has it, and puts the modes of the terminal back: a killed launcher cannot.
- It starts it through the login shell (`$SHELL -lc "exec os-launcher ..."`, fixed words only). No shell comes first any more, and what
  `/etc/profile`, `/etc/profile.d` and the user's own files set (the settings of mise, the PATH) has to hold
  for the programs started from the box. A file of the user that ends the shell, or that starts something else in
  its place on this console, does so here as it did in the shell of D08.1.
- What a login has to be told stands above the box, a line each, from files named by `--notice`: the notice of a
  battery that is nearly empty (`/run/os/battery.notice`, F106), that of a full disk
  (`/run/os/disk.notice`, T04.6), that of the partition the machine starts from (`/run/os/esp.notice`, F93) and the services that did not start (F97). The files are read when the
  launcher starts, each time a file in `/run/os` changes and with the clock, so a disk that fills up while the box
  is on the screen is told at once; a login shell alone tells it only when it starts. On a console of 25 rows the
  box moves down to make room and keeps the ten rows it needs.
- The console of the kernel sends `M-Enter` as `ESC` and Enter, one after the other, and the launcher could read the
  first alone: it was then the keys Esc and Enter, by chance. An Enter or a digit that comes within 50 ms of an
  Esc is now the key with Alt.
- `exit` in the shell of `M-Enter` brings the box back at once, whatever the last command's status was. The screen is held
  (`[exit N] press a key`) for a shell only when it failed within 1.5 s, which is a shell that did not come up.
- The login shell in `/etc/passwd` stays what it is; ssh, `su` and the serial console are unchanged.

**Candidates considered.** The package mirror was not reachable from the design session (the proxy refused
it) and there was no container daemon there, so the design was written with no package size measured:
licence, language and dependencies as stated by each upstream project. Updated 2026-12-25 (T08.12): the
dependencies in the table and the sizes in the table under it are now measured on the pinned Alpine branch,
`v3.25` (`x86_64`, index `v3.25.1-124-gbda7dadb872` main and `v3.25.1-128-gc279bda24d8` community, apk-tools
3.0.15-r0), in the booted image, by `test/launcher-spike.sh`; source: CI run 51787757925, job `test`, step
"Task tests (test/ci.list)", commit `1ccc5d3`. All six packages are in the branch (repository `community`);
none is absent. The licences are the ones the index gives. What was measured at design time is our own
option (spike, 2026-12-25, in the design session: Rust 1.100, x86_64 glibc host, release profile
`opt-level=s`, LTO, stripped).

| Candidate | Surface | Licence | Depends on (packages: measured, `apk info -R`, T08.12) | Two skins? | Sources and Enter | Verdict |
|---|---|---|---|---|---|---|
| Our own, on the `views/` workspace | console and Wayland | the repository's | text skin: ratatui, crossterm only (pure Rust, already the `vw` stack). Surface skin: Wayland protocol and font rasteriser crates, `libxkbcommon` (already pulled by sway) | yes, one core | all five sources, own ranking, typed `Action`s | **chosen** |
| `fuzzel` | Wayland layer surface | MIT | 11 shared libraries: musl libc, cairo, fcft, fontconfig, glib (gobject), pixman, libpng, librsvg, wayland-client, wayland-cursor, libxkbcommon | no (no console) | `.desktop` entries; a `--dmenu` mode filters lines we would feed it and returns one line | best existing desktop option; rejected, below |
| `bemenu` | curses, Wayland, X11 back ends | GPL-3.0-or-later (program), LGPL-3.0-or-later (library) | 10 shared libraries, one package for the three back ends: musl libc, ncursesw, wayland-client, libxkbcommon, cairo, pango, pangocairo, glib (gobject), libX11, libXinerama | the only one with both | a dmenu: filters lines, returns one | rejected, below |
| `tofi` | Wayland layer surface | MIT | 12 shared libraries: musl libc, musl-fts, wayland-client, freetype, harfbuzz, cairo, pango, pangocairo, glib (gio, glib, gobject), libxkbcommon | no | `.desktop` or dmenu lines | rejected: same limits as `fuzzel`, fewer features |
| `wofi` | Wayland, GTK 3 | GPL-3.0-only | 10 shared libraries: musl libc, GTK 3 (libgtk-3, libgdk-3), gdk-pixbuf, cairo, pango, glib (gio, glib, gobject), wayland-client | no | `.desktop`, dmenu | rejected: GTK is a toolkit the product has refused once already (D07.4, D08.6) |
| `rofi` | X11; Wayland in recent releases | MIT | the package `rofi` has none (data only); `apk add rofi` installs `rofi-x11-wayland` for the name, which needs `rofi` and 22 shared libraries: musl libc, cairo, pango, pangocairo, gdk-pixbuf, glib (gio, glib, gmodule, gobject), startup-notification, wayland-client, wayland-cursor, eight xcb libraries, libxkbcommon, libxkbcommon-x11 | no | modes and scripts | rejected on reasons (1) to (3) below. Corrected 2026-12-25 (ruling 1.42): the reason first written here, "the largest dependency set of the group for a text box", was disproved by T08.12: `wofi` has the largest, and `rofi` is level with `fuzzel` |
| `fzf` | terminal | MIT | 2: `/bin/sh` and musl libc (one binary, linked against the C library) | no (no Wayland) | filters lines from a pipe; behaviour is shell glue around it | rejected: the glue is shell (`sh -c` on built strings), the opposite of the argv rule below |

Measured cost of each package (T08.12, 2026-12-25, Alpine `v3.25`, CI run 51787757925). "Alone" is `apk info
-s`. The closure is what the solver picks on an empty system (`apk query --recursive`; `apk fetch --simulate
--recursive` lists the same number of packages). The two "adds" columns are what `apk add --simulate` would
install, with the sizes the index gives for those packages: on the booted image as it is today (47 packages,
no sway), and on that image once `sway` and `foot` are in it (they add 78 packages; D08.3, D08.4). Each cell
is packages / download / installed. Nothing was installed.

| Candidate | Package | Alone | Closure, empty system | Adds to the image today | Adds on top of sway + foot |
|---|---|---|---|---|---|
| `fuzzel` | `fuzzel` 1.15.0-r0 | 198 KiB | 54 / 17.0 MiB / 44.5 MiB | 44 / 14.9 MiB / 39.7 MiB | 1 / 89 KiB / 198 KiB |
| `bemenu` | `bemenu` 0.6.23-r0 | 219 KiB | 41 / 9.3 MiB / 24.2 MiB | 33 / 8.1 MiB / 22.0 MiB | 2 / 86 KiB / 233 KiB |
| `tofi` | `tofi` 0.9.1-r2 | 102 KiB | 39 / 9.1 MiB / 23.7 MiB | 33 / 8.1 MiB / 21.9 MiB | 2 / 50 KiB / 124 KiB |
| `wofi` | `wofi` 1.5.3-r0 | 87 KiB | 80 / 24.7 MiB / 63.9 MiB | 70 / 22.6 MiB / 59.1 MiB | 28 / 7.6 MiB / 19.4 MiB |
| `rofi` | `rofi` 2.0.0-r0 with `rofi-x11-wayland` 2.0.0-r0 | 130 KiB + 455 KiB | 60 / 17.1 MiB / 44.6 MiB | 50 / 15.0 MiB / 39.9 MiB | 7 / 277 KiB / 723 KiB |
| `fzf` | `fzf` 0.75.0-r0 | 5 969 KiB | 4 / 3.1 MiB / 7.3 MiB | 1 / 2.3 MiB / 5.8 MiB | 1 / 2.3 MiB / 5.8 MiB |

What the numbers say about this decision (T08.12; the verdicts above are left as they were written, the
points below are findings for the owner, not changes). No number touches reasons (1) to (3) below, which are
about function, not size. Two statements of the table did not survive the measurement: (a) `rofi` was
rejected as "the largest dependency set of the group"; the largest is `wofi` (80 packages, 63.9 MiB), and
`rofi` (60 packages, 44.6 MiB) is level with `fuzzel` (54 packages, 44.5 MiB). Question: is `rofi` still
rejected, on reasons (1) to (3) alone? (b) `fzf` is not "none (one static binary)": it needs `/bin/sh` and
the C library, and at 5 969 KiB it is the largest single package of the group. One number bears on the
choice itself: (c) size does not argue for our own surface skin. On a desktop that already has sway and
foot, `fuzzel` adds one package of 198 KiB, `tofi` two (124 KiB), `bemenu` two (233 KiB), against the 6 MiB
budget of the surface skin and the 1.5 MiB of the text skin (table "Size and dependency cost in the image").
Question: does the owner keep the choice knowing that the existing desktop components cost less than a
quarter of a MiB there?

Decided 2026-12-25 (ruling 1.42), after these questions were put to the owner: the decision stands and the
product builds its own launcher. (a) `rofi` stays rejected, on reasons (1) to (3) alone; its row in the
candidates table no longer gives its dependency set as the reason. (b) The `fzf` row gives its two
dependencies; it is rejected for the shell glue, as before. (c) The 0.2 MiB an existing desktop component
would cost does not buy the console: ruling 1.38 wants one program with two skins and the argv rule, and no
measured candidate has both skins. The 6 MiB of the surface skin is a ceiling, not a target.

Why not adopt. (1) Every existing component is, at heart, "filter these lines and print the chosen one". The
product's launcher has to rank five sources of different kinds against each other, say on each row what kind
it is and what Enter will do, offer an install for a row that is not installed, and fall through to the agent
for text that matches nothing. With a dmenu-style component all of that lives in a wrapper process that
pre-computes lines and parses the answer back, so we would write the core anyway and lose control of ranking
(the component re-filters with its own matcher). (2) None but `bemenu` has a console form, so the TTY
variants, which are two of the three, would need a second, unrelated tool and the two would not look or
behave alike. `bemenu` has both but offers one line per item, no second column, no footer, no states. (3) The
security rules of D07.9 (argv, sanitised output, no shell) are already written once in `view-core`; a wrapper
around a C component would restate them in shell. (4) Cost of our own text skin is small and known (below).

Measured basis for our own option (spike binary: PATH scan, a subsequence matcher, one ratatui frame):
binary **446 208 bytes**; scanning the 1 507 entries of this host's `PATH` **2.1 ms**; match and rank of
**15 000** candidates (the planned ceiling: `PATH` + `alpine.idx` ~9 000 + DSL ~1 000 + views + `.desktop`)
per keystroke **median 0.78 ms, p95 1.24 ms, worst 4.0 ms** over 600 queries; one frame drawn into ratatui's
test back end **0.5 ms**. Not measured: the static-musl build, the surface skin, anything on the reference
laptop (T08.13, T08.14, T08.19 gate them).

Rejected ways of building our own: an egui window through `eframe`/winit like `vw-gui` (winit, to our knowledge, creates
`xdg_toplevel` windows only, which T08.19's spike confirms or corrects; a launcher must be a layer surface so that sway does not tile it and it can sit
over a fullscreen window; and egui wants GL); a view (`launcher.view`; a view has no ranked completion and
cannot offer an install); a bash function with `read -e` and programmable completion (no ranking across
sources, no skin, and it is a terminal).

**Fallback, decided by precedent (Q07.1).** If the surface skin misses its budget or the spike of T08.19
fails, `desktop` ships the text skin inside a dedicated foot window (`app_id` `PRODUCT_ID.launcher`; sway
rule: floating, no border, centred, sticky; its own foot configuration: 14 pt, 16 px padding). That form is
also the first desktop deliverable (T08.18), so the desktop has a working launcher before the surface skin
exists. No question to the user: Q07.1 settled the same trade for views ("TUI in foot").

**Completion sources.** All local, all read at open, none started per keystroke.

| # | Source | Read from | Row kind shown | Notes |
|---|---|---|---|---|
| 1 | Installed programs | executables in the directories of `PATH` (the login `PATH`, not the caller's) | `program` | description from the catalogue seed (D07.5) or the DSL line, else none |
| 2 | Applications | `.desktop` files in `/usr/share/applications` and `~/.local/share/applications` (box exports land there, D05.3); `NoDisplay`, `Hidden`, `TryExec`, `OnlyShowIn` honoured | `app` | desktop variant only for `Terminal=false` entries; an entry and the `PATH` program it runs are one row |
| 3 | Views | `/usr/share/PRODUCT_ID/views/*.view`, `~/.local/share/PRODUCT_ID/views/*.view` (D07.8), title from the `view` statement, parsed by `view-core` | `view` | archived views are not listed |
| 4 | System actions | a fixed table in the binary: `session`, `shell`, `agent`, `lock`, `log out`, `suspend`, `reboot`, `power off`, `keys`, `display`, `network`, `update` -> the `rang` verb or the shipped view that already exists for each | `system` | no new behaviour: each row runs a documented `rang` verb; the three power rows ask `y/N` |
| 5 | Installable commands | the `ao` data of D05.6, read directly: the `.cmd` layers and `alpine.idx` | `install · apk`, `install · deb`, `install · mise` | hidden when the same name is installed; `note` and `alias` lines show their text |
| 6 | History | `~/.local/state/PRODUCT_ID/launcher/history.tsv` (mode 0600): `timestamp<TAB>kind<TAB>key<TAB>line` | raises rows of the other sources; `Up` on an empty box recalls whole lines | see Security for what is and is not stored |
| 7 | The vault (T09.18) | the names of the files in `~/.passage/store`; no link is followed | `vault` | only the name is read; never in the history, a pin or the home state (09 D09.16) |
| - | The agent | no data: one row, always last, `Ask <agent id>` with the typed text | `agent` | never selected by default while any other row matches; see below |

Query syntax: the first word is matched against the sources; the rest of the line are arguments. The line is
split with the views lexer (`view-core`: words, `'..'`, `".."` with `\"` and `\\`), nothing else: no variable,
glob, tilde or command substitution, no pipes. A first word starting with `/`, `./` or `~/` completes paths to
executables. A leading `?` puts the agent row first. A leading space keeps the line out of history.

**Ranking.** Rows are ordered by, in turn: (1) match class of the first word against the row's name: exact,
then prefix, then start of a word inside the name (`fox` in `fire-fox`), then subsequence; names are compared
case-insensitively, a row's description is matched only from three characters on and counts as the lowest
class; (2) inside a class, kind: `program`/`app`, `view`, `system`, `vault`, `install`, in that order, so that an
installed thing is never below an installable one of the same match quality, while an exact name that is not
installed is above a loose match that is, and with one exception (F113, below); (3) frecency from history, the formula of D07.7 so views and
programs age alike: `sum of 0.5^(age_days/10)` over the row's launches; pinned rows first; (4) shorter name,
then name. At most 8 rows are shown (9 with the agent row); `Alt+1`..`9` pick one. With an empty box the list
is the pins followed by the five highest frecency rows ("home" state). The ordering is a pure function of the
index and the query, so it is unit-tested with fixtures and identical in both skins.

**Latency budget** (gates in the tasks; numbers above show the headroom):

| Step | Budget | Where it is checked |
|---|---|---|
| Key press to visible box, desktop (the process is resident and hidden) | 50 ms | T08.19 |
| Start to first frame, text skin, cold cache | 80 ms; typing is accepted from the first frame, sources arrive behind it | T08.14 |
| Building the index, warm (cache keyed by directory mtimes under `$XDG_CACHE_HOME`) | 30 ms | T08.13 (`rang launcher bench`) |
| Keystroke to redrawn list, 15 000 candidates | 16 ms at p95 | T08.13 |
| Network use | none, ever | T08.13 (runs with no interface up) |
| Idle cost | no timer while hidden; in the home state one wake-up a minute for the clock plus file events on `/run/os/*.state` | T08.14 |

**What Enter does.** The footer of the box always shows it before the key is pressed (`Enter  run
/usr/bin/diff`, `Enter  install bind-tools with ao, then run dig`); that line is the argv, elements quoted
for display as in D07.2's confirm modal.

| Selected row | Action |
|---|---|
| `program`, text | TTY: the launcher leaves the alternate screen, restores the terminal modes, starts the argv as a child in its own foreground process group on the same console and waits. When the child exits the launcher redraws; if it ran under 1.5 s or exited non-zero, one line `[exit N] press a key` holds its output first. `Ctrl-Z` in a child returns to the launcher with a `suspended` row (resume or kill): one program at a time is the rule here, more than one is what `rang session` is for. Desktop: `foot` runs the same argv in a new window (through a small `os-launcher run --hold-on-fail --` shim, no shell). Inside tmux: `tmux new-window -n <name> --` plus the argv. `Alt+Enter` forces "in a terminal" for any row. |
| `program` or `app`, GUI (a `.desktop` entry with `Terminal=false`, or the `PATH` program such an entry runs) | Desktop: started detached (`setsid`), in the session's environment, through `rang open` so D08.5's log line exists. TTY variants: such rows are not listed. |
| `app` with `Terminal=true` | As a text program. |
| `view` | `vw run <name>` as a text program on the TTY variants; on the desktop `vw-gui <name>` in a window of its own where that is installed (T07.7), else `vw run` in foot (Q07.1). |
| `system` | The `rang` verb of the row. `session` attaches the tmux layout; `shell` is the terminal (below); `agent` is `rang agent start`. |
| `vault` | Desktop: `rang vault copy <name>`, detached: the question on console 12, then the password in the clipboard for 45 s. TTY variants: `rang vault show --briefly <name>`, as a text program (09 D09.16). |
| `install · <route>` | Nothing is installed by the first Enter. The footer becomes a choice, D05.6's own: `[a] install`, `[t] try`, `Esc`. On `a` or `t` the launcher runs the argv that `ao which --json <name>` returns for that choice, as a text program (so `ao`'s own output, its password or broker prompt and its failure are in front of the user), and on exit 0 runs the command that was typed, with its arguments. `note` rows print their text; `alias` rows offer the real name. |
| `agent` | Explicit only (X4): the row is at the bottom and is the default only when nothing else matches. Enter runs `rang agent start <id> --message <text>` (F112; it was `-- <text>`), the text as one argv element (area 6's `{prompt}` rule, D06.4), as a text program: the console, the agent window on the desktop, the `agent` window inside tmux. The row names the active agent (`claude`, `smith`, any id; which one: "As built, T08.17"); with no agent set up it reads `Set up an agent` and runs `rang agent login`. The launcher never sends text anywhere by itself and never calls `rang agent ask`. |
| Text with shell syntax (`\|`, `>`, `&&`, `;`, `$(`) | Not interpreted. A row `Run in a shell` appears; Enter opens the terminal and runs `<the account's login shell> -lc <the typed line>` there, the line as one argv element. The shell is the one the account database names for the current user (the seventh field of the user's line in `/etc/passwd`, looked up by uid; never a name written in the launcher, never `$SHELL`); when that field is empty, or names a file that is not there or cannot be run, the row says so and Enter runs nothing. Only text the user typed can reach this row, never text from a source. (Decided 2026-12-25 by the orchestrator, finding F71: this sentence said `bash -lc`, and no variant ships bash.) |
| Nothing typed | Enter runs the selected home row. |

**The terminal, one keystroke away.** Desktop: `Mod+Return` opens foot, unchanged (D08.9). TTY variants:
`M-Enter` in the launcher with an empty box starts the account's login shell with `-l` on the console (the
same shell as the row `Run in a shell`, and the same rule when it cannot be run: decided 2026-12-25 by the
orchestrator, finding F71; the same key tmux uses for a new shell window in D08.9); `exit` or `Ctrl-d` returns to the launcher. `shell` typed in the box does the same.
From a shell, `rang launcher` is the way back in place.

**`rang session`** keeps its meaning (D08.2): the tmux layout, started on demand, `agent` and `sh` windows,
re-attach on a second call. It is no longer the only alternative to a bare prompt but the multi-window mode of
the TTY variants, one row away (`session`). Its `M-Space` popup runs the launcher's text skin in place of
`vw run launcher.view`, and a program launched from the popup opens as a new tmux window. Nothing starts tmux
at login: T08.10's check stands.

**Look.** Tied to D08.7: the palette file is the only source of colour, both themes exist, and the launcher
adds tokens to it rather than colours of its own.

- Palette. From D08.7: background `#14161b`, foreground `#d8dee9`, accent `#6fb1ff` (dark). Added tokens,
  dark / light: card `#1b1e25` / `#ffffff`, selected row `#252a35` / `#e6ecf7`, hairline `#39404e` /
  `#8a94a6`, box line on the console `#677286` / `#6b7586` (3.7:1 and 4.3:1 against the background: a
  non-text boundary, 3:1 or better), muted text `#a9b4c6` / `#3d4656`. `os-light` values of D08.7's own
  names, which D08.7 leaves undefined, are proposed here as background `#f6f7f9`, foreground `#14161b`,
  accent `#0b4a94`; T08.6 fixes them.
- Identity. 01-product and 01a-name define a name and a codename, no visual identity. This decision proposes
  the smallest one that the codename gives for free: the **fin**, a three-stop gradient after the fighting
  fish's fins, `#6fb1ff -> #b3a4ff -> #f08bd8` (light: `#0b4a94 -> #4a35b5 -> #8f1f7c`). It is used only where
  there is no text: the 2 px line under the text field, the 3 px bar on the selected row, the prompt chevron.
  Text never sits on it and no meaning depends on it. The wallpaper is not the fin: it is the nest of the
  release (rulings 1.50, 1.51 and 1.53), for Betta the raft of bubbles, in flat tones mixed from `background`,
  `accent` and `fin_middle`, with no gradient. On the console
  (16 colours, set to the palette with the console's palette escape by `rang theme`) the fin is the plain
  accent.
- Raft (ruling 1.51, T08.23, T08.24): what we draw has the shapes of the wallpaper's raft. Bodies with round corners
  (28 for the launcher's list and for a question, 24 for a tile of a view), pills for the text field, rows, buttons and
  keys, an edge of 1.5 in `box_line`, no line between rows, no shadow, no blur and no gradient behind text. The focus
  is a ring of 3 in the accent, a full dot and bold text, never colour alone. Two pull requests: a view in a window and
  its question (D07.4, as built), then the launcher and the notifications; until the second one the launcher is as
  described above. foot and the borders of sway stay square, the text console stays as it is. sway leaves 14 between
  windows, and a view has no border of sway: its tiles are the edge.
- Contrast (computed in the design session with the WCAG luminance formula; T08.20 makes it a test):
  foreground 13.4:1 on the background, 12.4 on the card, 10.6 on the selected row; muted text 8.6 / 8.0 on
  background / card; accent 8.1 / 7.5. Muted and accent fall under 7:1 on the selected row (6.9, 6.4), so the
  selected row draws every text in the foreground colour and marks the matched letters by underline, not by
  colour. Light theme: every text pair is 7.3:1 or better, the selected row included. Kinds are words (`program`, `view`, `install · apk`), not colours or icons.
- Type. Desktop: DejaVu Sans 22 px in the text field, 14 px for descriptions, DejaVu Sans Mono 15 px for names
  and for the footer's argv (D08.7's fonts; no new font). Console: the console font of D03.7; glyphs are
  limited to ASCII plus the box-drawing set every console font has (`┌ ─ ┐ │ ├ ┤ └ ┘ ▌ ·`), which T08.12
  verifies on the real console. Corrected 2026-12-25 by that measurement and ruling 1.42: `▌` (U+258C) is in
  neither console font of D03.7, so on the console the selected-row mark is a glyph both fonts hold (U+2588
  `█` is measured present); the launcher task picks it from the measured set and its test asserts that it is
  stored on vt1.
- Text styles (F98, 2026-12-26; `views/tui-kit/src/look.rs`, the launcher's and `vw run`'s). On the text console
  `dim` and `reversed with bold` both give the dark grey of entry 8: 2.8:1 on black, 3.2:1 on the grey of a
  reversed cell (seen on a picture of vt, kernel 7.3.11). So on the console (`TERM=linux`) muted text is plain
  text, and nothing anywhere is reversed and bold; `dim` is for lines and for what cannot be used. Not solved:
  inside tmux on the console a program does not know where it is, and `dim` is expected to stay dark there (not tried).
- Shape. Desktop card: 680 px wide, 14 px corner radius, 1 px hairline, a soft shadow drawn by the client
  (sway draws none), rows 42 px. Text skin: 76 columns, square corners, one blank row above and below the list.
- Motion. Desktop only: the card fades in and rises 8 px over 120 ms; the selection bar slides 80 ms; hiding
  is immediate. The cursor does not blink. With reduced motion (`rang ui motion off`, a new
  key of the same config `rang ui scale` writes) every duration is 0. The text skin has no
  motion at all. Nothing flashes (D08.7).
- High contrast (`rang theme contrast`): the fin becomes the solid accent, hairlines become 2 px in the
  foreground colour, the card loses its transparency.
- Configured policy inspection (T08.20): `rang launcher query --json --state` reads the same atomic UI state as
  `rang theme --json`; it is read-only and reports `motion_ms` and `gradient`. The foot-hosted skin uses
  its generated palette and does not animate. This query is not a measurement of the layer surface (T08.19).

**Console capabilities, measured (T08.12, 2026-12-25).** On vt1 of the booted image in the CI virtual
machine (kernel 7.3.11-0-virt), by `test/launcher-spike.sh`; source: CI run 51787757925, the lines between
`=== T08.12 console BEGIN ===` and `END` in the log of job `test`.

- The console itself. Two states, kept apart. As measured by T08.12 (run 51787757925, before finding F49 was
  fixed): as booted, vt1 was on the kernel's dummy console (80x25, no frame buffer), because `simpledrm` was
  in the image but not loaded at boot. Since pull request 22 (F49, 2026-12-25) the image loads `simpledrm` at
  boot (`/etc/modules-load.d/console.conf`, checked by `test/console.sh`), so vt1 is a frame buffer console as
  booted and the dummy console is no longer what a user meets; the test's own loading step is now only a
  fallback, and its "as booted" line names the driver it finds. In the original measurement the test loaded
  the driver for the run; vt1 then is a frame buffer
  console of 160x50 cells (1280x800, 32 bits per pixel). The glyphs with the kernel's font were checked on
  both; the Terminus fonts, the palette and the keys on the frame buffer console.
- Glyphs, the kernel's own font. The ten glyphs are stored on vt1 each as a glyph of its own, none replaced
  (`/dev/vcsa1`: `da c4 bf b3 c3 b4 c0 d9 dd fa`; U+FFFD is `fe`, `?` is `3f`), on the dummy console and on
  the frame buffer console.
- Glyphs, the console font of D03.7 (`font-terminus` 4.49.1-r4, loaded with the image's `setfont` from the
  package file, not installed). With `ter-v16n` (the one D03.7 picks at this width) and with `ter-v28n`,
  nine of the ten have a glyph. **U+258C `▌` is in neither font**: their Unicode tables do not list it, and
  the kernel stores `#` in its cell (an ASCII stand-in, not `?`). U+2588 `█` is in both; U+2590 `▐` and
  U+2503 `┃` are not. So the sentence under "Type" above, "the box-drawing set every console font has",
  holds for nine glyphs and not for `▌`. Question for the owner: which mark does the text skin draw on the
  selected row on the console: `█`, one of the nine, or does D03.7 take a font that has `▌`? Decided
  2026-12-25 (ruling 1.42): a glyph both fonts hold; D03.7's fonts stay.
- Palette. The console takes the palette escape (`ESC ] P n rrggbb`): the sequence is consumed, and each of
  the 16 entries, once set, is the colour a full block is then drawn in (pixel read back from `/dev/fb0`;
  foreground, SGR 30-37 for entries 0-7 and 90-97 for 8-15), 16 of 16 with the kernel's font and 16 of 16
  with `ter-v16n` (512 glyphs). `ESC ] R` restores the default. A background can name entries 0-7 only: SGR
  101 draws entry 1, not entry 9, so a token used as a background (card, selected row) has to be one of the
  first eight entries. T08.6 reserves slots 5 (card) and 6 (selected); normal red and green
  (1 and 2, also bright 9 and 10) use the contrast-checked error and success tokens, so ordinary
  diff text remains readable. Entry 12 is the launcher accent.
- `Alt+Enter`. A program reading vt1 in raw mode gets the two bytes `1b 0d` (ESC, CR); Enter alone gives
  `0d`. `showkey -a` prints `27 0033 0x1b` and `13 0015 0x0d`. Keyboard in Unicode (UTF-8) mode, the
  kernel's default keymap (the image loads none).
- Not verified. The keys were not typed through QEMU's `sendkey`: the harness starts QEMU with no monitor.
  The events of left Alt and Enter were written to the event device of the virtual machine's keyboard
  (`/dev/input/event0`, "AT Translated Set 2 keyboard"), so the kernel's keymap and the line discipline of
  vt1 are covered, and the scan codes of a real keyboard, a keymap chosen at install and right Alt are not.
  For a human to close it: on vt1 of an installed system run `showkey -a`, press `Alt+Enter`, and expect the
  two lines above. A real panel was not looked at either: the colours are pixels read from the frame buffer.

**Size and dependency cost in the image.**

| Part | Cost | Basis |
|---|---|---|
| Core + text skin + plain mode, every variant | one binary, budget **1.5 MiB installed**, no new apk package, no new shared library | spike: 446 KiB with ratatui + crossterm linked (measured); budget leaves room for the index, the `.desktop` parser and a static musl link; gate in T08.14 |
| Surface skin, `desktop` only | budget **6 MiB installed** and **40 MB RSS** while shown, no new apk package beyond what sway already pulls (`libxkbcommon`) | estimate, not measured; T08.19 measures before building |
| Data | nothing new: the `ao` data files and the catalogue seed are already in the image for D05.6 and D07.5 | - |
| Retired | `launcher.view` | - |

**Accessibility.** Keyboard-only by construction; the mouse (click a row, wheel) works on the desktop and is
never needed. Every state is text in a fixed place: the footer says what Enter will do, kinds are words, an
error is a sentence in the footer, not a colour. Font and UI scale follow `rang ui scale` (the card is sized
in scaled pixels, the text skin in cells). High contrast and reduced motion as above. Plain mode is the
linear form for a braille display or `espeakup` on the console (v1.1, Q08.3) and for the serial console; it
needs no cursor addressing. The agent row is reachable but never the default while something else matches, so
a mistyped command does not go to a model.

**Keys inside the launcher** (both skins; added to `rang keys`):

| Key | Action |
|---|---|
| typing | filters; the best completion is shown dimmed after the cursor |
| `Tab` | completes the first word to the selected row's name; again: next row |
| `Up` / `Down`, `Ctrl-p` / `Ctrl-n` | move the selection; `Up` in an empty box recalls history lines |
| `Enter` | the footer's action |
| `Alt+Enter` (`M-Enter`) | run the row in a terminal (not the agent's, which only `Enter` runs); with an empty box: a shell |
| `Alt+1`..`9` | run row 1..9 |
| `Ctrl-u` / `Ctrl-w` | clear the box / delete a word |
| `Esc` | clear the box; on an empty box: hide (desktop, popup). On vt1 the launcher is home and has nowhere to hide |
| `Ctrl-c` | same as `Esc`; never quits the home launcher |
| `F1` | key help (the `keys` row) |

Additions to the table of D08.9 are in D08.9 itself, marked with this decision's date.

**Security** (area 9: T3, prompt injection reaching the agent, and same-uid tampering are the relevant
threats; nothing here crosses a privilege boundary, the launcher runs as the user and starts programs as the
user).

- argv, never a shell. The launcher starts every program with `execvp` on an argv it built from tokens. No
  source's text is ever joined into a string that a shell reads. The one shell row passes the user's own
  typed line as a single element to the account's login shell with `-lc` (decided 2026-12-25 by the
  orchestrator, finding F71), and only on that explicit row.
- `.desktop` `Exec` lines are parsed by the Desktop Entry rules into an argv (quoting, `%%`); field codes
  (`%f %u %F %U %i %c %k`) are dropped since the launcher passes no files; an `Exec` that does not parse is
  not listed. No `sh -c` is added around it.
- Names and descriptions from every source go through `view-core`'s sanitiser (D07.2: control characters,
  escape sequences, bidi overrides) before they are drawn, so a file name in `PATH` or a view title cannot
  move the cursor or disguise a row.
- Arguments typed after the name are passed as typed; a name is resolved to an absolute path before the
  launch and that path is what the footer shows, so a look-alike earlier in `PATH` is visible.
- User-writable sources (`~/.local/share/applications`, user views, `~/.local/bin`) can be written by any
  process of the user, an agent included (R08.4, D08.5's honest limit). The launcher does not pretend
  otherwise; it makes it visible: such rows carry the tag `user`, rank below a system row of the same name,
  and the footer shows the real argv. `rang open <id>` from an agent stays under D08.5's rule ("allowed for
  apps already in the launcher"), now defined as: rows from the system directories and the user's pins.
- The desktop process listens on `$XDG_RUNTIME_DIR/PRODUCT_ID/launcher.sock` (mode 0600) for three words
  only, `show`, `hide`, `toggle`. There is no "run this" request, so reaching the socket gives nothing; the
  agent sandbox does not receive `XDG_RUNTIME_DIR` paths of the session in any case (D08.5).
- The agent row hands text to `rang agent start`, which applies area 6's wrapper (`os-agent-run`: environment
  scrub, ledger). The launcher adds no route around the broker: installs go through `ao`, root through
  `rang priv` (X13).
- History is local, mode 0600, on the encrypted root, never in telemetry (D01.9), excluded from `rang bug`
  reports. It stores the line as typed for `program` rows so `Up` can recall it; lines for the agent row are
  not stored (the agent keeps its own history), lines starting with a space are not stored, `history = off` in
  `~/.config/PRODUCT_ID/launcher` stores nothing. A password typed as an argument is the user's risk as in any
  shell history; the doc says so.
- Installing is never one keypress away from typing: Enter on an `install` row opens the choice, a second key
  confirms, and `ao` then asks for the privilege in its own way.

**Consequences.** D08.1's TTY target, D08.2's popup command, D08.3's session start, D08.4's role of foot and
D08.9's table carry dated notes. Area 7: D07.7's "area 8's launcher calls `vw list --ranked`" becomes "links
`view-core` and uses the same formula". Area 5 is asked for `ao which --json` fields `route`, `package`,
`description`, `install_argv`, `try_argv`. Area 6 is asked for `rang agent start -- <text>` (an initial prompt
as one argv element). Build tasks T08.12 to T08.20; T08.1, T08.3 and T08.10 keep their checks and gain notes.
Evidence: the spike numbers above (measured); everything about packages and the surface skin is unmeasured
and says so. Updated 2026-12-25 (T08.12): the package numbers and the console capabilities are now measured
(CI run 51787757925); the surface skin still is not.

**As built, T08.16 (2026-12-26).**
- The argv of the choice are the `install_argv` and `try_argv` of `ao which --json`, which has the package as
  `target` (the field `package` asked for above is not added a second time). `ao` is asked on Enter, never while
  typing, and by `rang launcher query --json`. A route that cannot be tried (`mise`) has no `[t]`. An entry marked
  `@box` has no `[t]` either (since T05.9: `ao --sandbox`). What `ao` cannot
  install (a repository it does not have) has no choice: the footer gives `ao`'s reason, and before Enter it says
  `see whether ao can install <name>`, not that it will.
- After an install the command runs from the login `PATH` or, when it is not there, from where `ao which` finds it
  (the shims of mise). Only `a`, `t` and `Esc` answer the choice; other keys leave it.
- System rows: `shell`, `session` and `agent` run, and since T03.4 `suspend`, `reboot` and `power off` (`rang power ...`;
  these three ask `y/N` first), `keys`, and since T11.17 `update` (`rang update check`, whose output stays until a key
  is pressed). A verb that does nothing yet would be listed with `not available yet`, and never run. `display`
  and `network` have no verb named anywhere: they say so. `lock` runs `rang lock` (T08.25), on the desktop without a window. `log out` ends the launcher that a login started ("On the first console").
  The table is `views/launcher/src/system.rs`; a test in `cli` fails when a verb is built and its row is not changed.
- The whole name of a system row is that row first (F113), before any program, view or pin of that name: a person who
  typed `reboot` got `/sbin/reboot`, which asks nothing and which only root may run. The program is the next row.
  `poweroff`, `halt` and `shutdown` name `power off`, `logout` names `log out`; `sleep` does not name `suspend`, it is
  a program people run. Only the name alone: `reboot -f` and `reb` have the program first, as every other line has.
- A row whose verb does nothing in this version stays below a program of its name (`display` of ImageMagick): it would
  put a sentence before something that works. Its place changes when its verb is built. A machine that cannot do what
  a built row says (the live medium has no login manager) is no reason for the program: the row asks, and `rang power`
  says why it is not available, while the program would go around the question.

**As built, T08.17 (2026-12-27).**
- The agent's row is there for every typed line, below the eight others, and is the first one only when nothing
  else matches or the line starts with `?` (which is not sent). `query --json` has `"default":0` on the first row.
- The argv is `rang agent start <id> --message <line>` (F112, D06.4: after `--` a line of one word could be a
  subcommand of the agent): the line as it was typed, without the blanks around it, not split
  into words (an apostrophe in a question is no open quote). The id is that of the row, so that the text cannot
  reach another agent when the choice changes meanwhile. Whether the agent can take a line,
  one that starts with `-` for example, its definition says: `rang` refuses what it cannot hand over as a message,
  runs nothing, and the launcher holds what it said.
- Which agent: the choice of `rang agent use` (`~/.config/PRODUCT_ID/agent`, what `rang agent start` goes by), then
  `/run/os/agent.state`. The state file alone is `off` after every boot, and the row would offer to set up an
  agent that is chosen. With neither, the row is `Set up an agent`, runs `rang agent login`, and the text goes
  nowhere.
- Enter on the row is the only key that sends. `Alt+N` only selects it, `Alt+Enter` there says so and runs
  nothing (`Alt` with a line feed is the same key), `Tab` passes over it, the selection never comes to it by itself
  while there is another row, and on it the box shows the line as it is sent. The plain mode shows nothing before
  Enter, so there only a line that starts with `?` is sent, and `Alt+N` or `Alt+Enter` on it says that only Enter
  sends and drops the line. What was sent is not in the history file.
- A pasted text runs nothing, on any row, and answers no question. The box asks the terminal to mark a paste
  (bracketed paste) and takes that back whenever the terminal is not its own: on leaving, for a program, on a
  signal, on a panic. The text goes into the line: a line end or a tab is a blank, line ends after the last word
  and other control characters are left out, and what is over the 1024 characters of a line is cut, which the last
  line says. On the line `[exit N] press a key` a paste is no key: what follows its first character would go into
  the box. tmux marks a paste in its popup too. In a terminal that does not mark it a line end is
  Enter, as before (the console of the kernel is one, and has nothing to paste from). What was typed or pasted at a
  program that left it unread is dropped when the box is back. The plain mode writes no escape sequence and asks for
  no mark.
- The popup is `display-popup -EE -B -w 76 -h 20 -d <directory of the pane> /usr/libexec/os/os-launcher --popup`, as
  an argv, bound before the person's own tmux files are read, which can so change it. Changed: there is no
  fallback to a shell in the popup. The window under it is a shell already; with `-EE` a launcher that failed
  stays there with what it said. In a terminal that cannot place the cursor (a `default-terminal` of `dumb`) or
  with `--plain`, `--popup` is refused with a sentence: the line prompt runs a program in the foreground, which
  would be in the popup and not in a window.
- What is chosen runs in `tmux new-window -n <name> -- os-launcher run -- <argv>`. That small program is between
  them because tmux gives an argv of one element to a shell, and because the output of a program that failed or
  was over at once has to be held, as on the console. A `;` at the end of an element, which ends a command of tmux,
  is escaped, and the name of the window has letters, digits and `-_.+` only (a name can hold a format of tmux,
  and a format a command). The agent gets a new window `agent`, not the one of the layout: what runs there is not
  asked to take a text. An install stays in the popup, for its questions; then the command opens its window.

**As built, T08.18 (2026-12-28).** The text skin in a window of foot; tested by `test/launcher-desktop.sh`.
- `os-launcher --resident --show` is started by sway's configuration and lasts as long as the desktop. It holds the
  socket and starts the window: `foot --config=<launcher.ini> --app-id=PRODUCT_ID.launcher ... -- os-launcher --window`.
  **Hidden is ended, not kept**: `hide`, `Esc` or a launch ends the window, `show` starts a new one. The box is always
  a fresh one, and one that fails takes nothing with it; the price is the start of a foot each time.
  From the word of the key to the picture that has the box: 1.6 s (median of five, 1.5 to 1.7) in a machine that is
  emulated, where one look with grim takes 0.3 s of it; not measured yet on a real processor. The test prints the
  number on every run, so CI (KVM) has it. The budget of 50 ms is that of the surface skin (T08.19), which stays.
  `rang launcher show|hide|toggle` answers when it is done, status 1 and the reason if it is not. The launcher's keys
  start the resident process again if it is gone. There is one of it: it holds a lock (`launcher.lock`, next to the
  socket) from before it touches the socket until it has removed it. A second one waits 5 s, for the case that the
  desktop was left and entered again and the first is still ending its window, and then says that it is running already.
- The window floats in the middle of the screen, on every workspace, with the keyboard, also over a fullscreen window.
  Changed from the fallback above: a border of 1 px in the accent colour, and DejaVu Sans Mono 13 pt with lines of
  20 pt, so that the 76 columns are 760 px wide at scale 1. The colours are those of `rang theme`, which writes
  `launcher.ini` for this window; the fin is in the extra colours of that terminal. The status fields are inside the card.
- As long as nothing was used, the empty box shows one sentence and the keys: at the first login its list is empty.
- The line at the bottom says what `Alt+Enter` and `Esc` do at that moment (a shell and hide in an empty box, in a
  terminal and clear with a line typed); the page of the keys says for `Esc` what it does where the box is.
- `Mod+Return` hides the launcher as well as opening foot, or the new terminal would be under the card.
- What is chosen runs in a session of its own (`setsid`), and what it says goes to the log of the desktop session. An
  application (`Terminal=false`) is started with the argv of its `Exec`, a text program as
  `foot -- os-launcher run -- <argv>`, which holds the output of one that failed or was over at once, as in tmux.
  It does not go by `rang open` (T08.5), which is for a program that cannot reach the desktop: no line in the log. `Alt+Enter` starts either in a terminal.
- An install has such a window too, not the box, which the launcher's key would end: `run --then <line> <n>` runs the
  command that was typed after an install that ended well.
- `log out` on the desktop is `swaymsg exit`, and asks first: it ends every window.

## Interfaces

- To 3: greetd + elogind + PAM (D03.3), dbus session path, audio start (D03.10), fonts and console font (D03.7),
  `/run/os/net.state` writer (`os-netstate`).
- To 5: boxed GUI needs listed in D08.6; Chromium installed through the big-apps mechanism.
- To 6: `/run/os/agent.state` (agent writes: `claude|local|off`); helpers and defaults of D08.5;
  agent sandbox must not inherit `WAYLAND_DISPLAY`, `SWAYSOCK`, `DBUS_SESSION_BUS_ADDRESS`.
- To 7: launcher view path and `rang keys`/`makoctl history` as view sources; the launcher opens in a popup or floating foot.
  Updated 2026-12-25 (D08.10): the launcher is its own binary linking `view-core` (lexer, sanitiser, view
  titles); it reads the views directories of D07.8 and uses D07.7's frecency formula; `launcher.view` is retired.
- To 5 (D08.10): `ao which --json <name>` with `route`, `package`, `description`, `install_argv`, `try_argv`;
  the launcher reads the `.cmd` layers and `alpine.idx` of D05.6 for completion and never picks a route itself.
- To 6 (D08.10): `rang agent start --message <text>` (F112) takes an initial prompt as one argv element; the launcher shows
  the id of the person's choice, else that of `/run/os/agent.state` (T08.17).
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
- R08.7: the launcher on vt1 fails and leaves a console nobody can use (low, high). Mitigation: `session-tty` falls back to `bash -l` on any abnormal exit (D08.10, "On the first console"; `test/login.py` kills it, by itself and under a program, and makes it fail at every start).
- R08.8: the surface skin (layer surface, software drawing) misses its size or latency budget (medium, low). Mitigation: the text skin in a floating foot ships first and stays as the fallback (D08.10, T08.18, T08.19; precedent Q07.1).
- R08.9: a same-uid process plants a look-alike `.desktop` file or a program in `~/.local/bin` (low, medium). Mitigation: `user` tag, system rows rank first, the footer shows the real argv (D08.10 Security).
- R08.10: a user who wanted a shell prompt meets a box (certain for some, low). Mitigation: one keystroke to a shell (`M-Enter`, `Mod+Return`), Q08.4 lets the user keep bash on the TTY variants.

## Open questions

- Q08.1: Decided 2026-12-24 (ruling 1.23): (a) yes, autologin when the root is encrypted (superseded: was "`/data`"), else no.
- Q08.2: Decided 2026-12-24 (ruling 1.23): (a) v1.0 if T08.4 shows the delta under 15 MB xz; otherwise (b) v1.1.
- Q08.3: Decided 2026-12-24 (ruling 1.23): (a) none for v1.0; (b) TTY only (`espeakup`) as a v1.1 milestone; say so on the website.
- Q08.4: Decided 2026-12-25 (ruling 1.38): (a). The question was: is the launcher also what vt1 shows after login on the TTY variants (`core-hw`, `core-vm`)? (a) yes: `session-tty` starts the launcher, falls back to `bash -l` if it fails, the account's shell stays bash; (b) no: the TTY variants keep the bare `bash -l` of D08.1 and the launcher is desktop-only plus `rang launcher`. Recommendation: (a), the ruling says "default of the OS", not of the desktop. Built by T08.15.
- Q08.5: Decided 2026-12-25 (ruling 1.38): (a), built by T08.18. The question was: the launcher's key on the desktop. (a) `Mod+Space` for the launcher (as `M-Space` on the TTY), the agent window moves to `Mod+a` (as `M-a`), `Mod+d` stays as a second launcher binding; (b) keep D08.9 as approved: launcher `Mod+d`, agent `Mod+Space`. Recommendation: (a). Blocks T08.18 (the binding only).
- Q08.6 (open, ruling 1.36): the launcher's name. (a) no name of its own: `rang launcher`, binary `os-launcher`; (b) a short name of the user's choosing, in the line of `ao` and `smith`, with a collision check like T05.10 before it is used. Recommendation: (a) until the user gives one; a rename later touches one binary and one verb. Blocks nothing.

## Tasks

### T08.1 greetd login with autologin (done-check rewritten: bash, not tmux, is the TTY target, X21.8)
Depends: T03.9. Done-check: boot on an installed system with an encrypted root (area 4, X21.2)
unlocked by passphrase lands in a plain `bash -l` shell (superseded: was "the tmux session")
without a password prompt; `rang session` from that shell starts the tmux layout; logout shows
tuigreet; with the root unencrypted tuigreet shows at boot; `os.test=1` absent
means no root autologin on ttyS0 (`test/run.sh` fails without the flag). Out of scope: lock screen.
Note 2026-12-25 (ruling 1.36, D08.10): this task still delivers the `bash -l` target; it is the fallback the
launcher keeps and the state the TTY variants stay in if Q08.4 is answered (b). The switch of vt1 to the launcher is
T08.15.

### T08.2 Status line and `os-netstate`
Depends: T03.9. Done-check: `test/run.sh 'cat /run/os/net.state'` prints `eth0 up`; killing the link prints `off` within 2 s;
`os-status` prints the three fields; CPU use of `os-netstate` under 0.5 % over 60 s. Out of scope: Wi-Fi hardware.

### T08.3 Desktop variant boots to sway
Depends: T03.6, area 2. Done-check: headless QEMU (`virtio-gpu`), session reaches sway, `swaymsg -t get_version` works,
`foot` window opens, `grim /tmp/s.png` writes a non-empty PNG. Out of scope: real GPU.
Note 2026-12-25 (ruling 1.36, D08.10): unchanged; what sway shows at session start (the launcher) is T08.18.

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
Depends: T08.3, T03.10. Done-check: `rang keys` output equals the table of D08.9 for shipped bindings (checked by a diff against the docs files); the vendor sway configuration has no duplicate key within a mode (counted in the file; `swaymsg -t get_binding_state` only names the mode).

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
Note 2026-12-25 (ruling 1.36, D08.10): unchanged, including "nothing starts tmux at login"; with T08.15 the fresh
login is the launcher, from which the `session` row runs this command. The `M-Space` popup content is T08.17.

### T08.11 Design of the launcher as the default surface (new 2026-12-25, ruling 1.36)

A small text box with autocompletion that launches programs, as the default surface of the OS in place of a terminal. Depends: none. Done-check and Out of scope: `plan/tasks.md`.

### T08.12 Spike: launcher candidates measured, console capabilities checked (D08.10)
Depends: none. Done-check: with the network up in the CI VM, `apk info -s` and `apk info -R` for `fuzzel`, `bemenu`,
`tofi`, `wofi`, `rofi`, `fzf` and the simulated install delta on the pinned branch are recorded in D08.10's candidates
table (a package absent from the branch is recorded as absent); on vt1 of a booted image the glyph set of D08.10,
the 16-colour palette escape and the `M-Enter` key code are checked and recorded. Out of scope: building anything.

### T08.13 Launcher core: index, matcher, ranking, resolver, `rang launcher query` (D08.10)
Depends: T03.10, T05.5. Done-check: `cargo test` passes the ranking fixtures and the injection table of D08.10
Security; `rang launcher query --json <text>` prints rows with `kind`, `name`, `argv`; `rang launcher bench` meets the
index and keystroke budgets. Out of scope: any drawing; running the action.

### T08.14 Launcher text skin and plain mode (D08.10)
Depends: T08.13, T07.3. Done-check: driven with tmux `send-keys`/`capture-pane` in the VM: typing shows the ranked
rows and the footer argv, Enter runs a fixture program in the foreground and the launcher is back after it exits;
`TERM=dumb` gives the line prompt; binary within the 1.5 MiB budget. Out of scope: greetd wiring; install, view and
agent rows; the desktop.

### T08.15 Launcher as the default surface of the TTY variants: `session-tty`, fallback, shell key (D08.10, Q08.4)
Depends: T08.1, T08.14. Done-check: on an installed disk vt1 shows the launcher after the unlock; killing it leaves
`bash -l` on vt1; `M-Enter` gives a shell and `exit` returns; the account's shell is still bash; no tmux is running.
Out of scope: the desktop; `rang session` itself (T08.10).

### T08.16 Launcher actions: install offer through `ao`, views, system rows (D08.10)
Depends: T08.14, T05.6. Done-check: a command known to `ao` and not installed is offered, installs only after the
second key, then runs; a shipped view opens with `vw run`; each system row prints the `rang` verb it would run.
Out of scope: the agent row; choosing a route (area 5 does).

### T08.17 Launcher agent hand-off and the `rang session` popup (D08.10)
Depends: T08.14, T06.8, T08.10. Done-check: free text reaches a stub agent as exactly one argv element and only
after Enter on the agent row; with no agent the row offers the setup; `M-Space` inside `rang session` opens the
launcher and a chosen program becomes a new tmux window. Out of scope: the agents themselves (area 6).

### T08.18 Launcher on the desktop: resident process, key, foot-hosted skin, GUI and text programs (D08.10)
Depends: T08.3, T08.14. Done-check: headless sway in QEMU: the launcher is visible in a `grim` screenshot at session
start; `rang launcher toggle` hides and shows it; a text program opens in a foot window and a `.desktop` entry with
`Terminal=false` opens its own window (`swaymsg -t get_tree`). Out of scope: the surface skin (T08.19).

### T08.19 Launcher surface skin: layer surface, spike then build (D08.10)
Depends: T08.18, T08.6. Done-check: spike first, size and RSS recorded in D08.10; then a `grim` screenshot shows the
card over a fullscreen window, in both themes; key to visible box within 50 ms; within the 6 MiB / 40 MB budgets,
otherwise the foot-hosted skin stays and this task records why. Out of scope: icons; blur; any GL path.

### T08.20 Launcher look checks: contrast, reduced motion, high contrast, key table (D08.10)
Depends: T08.6, T08.18. Done-check: the contrast script of T08.6 covers the launcher tokens and fails under 7:1 for
text pairs and 3:1 for the console box line; with motion off the surface skin reports zero durations; `rang keys`
lists the launcher keys of D08.10. Out of scope: new palette colours beyond D08.10's tokens.

### T08.21 Original fin wallpaper assets (D08.10)

The first wallpaper family used thin fin curves at the edges. T08.23 replaced the pictures with
the nest of the release (rulings 1.50, 1.51, 1.53); what stays from this task is their frame: one picture
for each of the three themes, a central 1280x720 that is the ground colour alone, colours from the
palette, at most 1 MiB together. SVG masters and 2560x1440 PNGs live in `assets/wallpaper/`; the
authoring tool is not installed. `rang theme` names the PNG of the active theme for sway.

### T08.22 The desktop on an installed system: packages, session files, login (D08.1, D08.3)
Depends: T08.3, T08.18, T08.1. Done-check: in `plan/tasks.md`. The installer copies the session files and adds the packages of
`PACKAGES_desktop`; `os-greetd` starts `session-sway` where they are, and the text session where they are not, where there is no
graphics card, or where sway has failed. Out of scope: Chromium in the image (D02.5); portals (T08.4); lock and idle.

### T08.23 The nest of each release: artwork of the interface (ruling 1.50)
Depends: T08.21. The theme is the hive; each release line has a nest of its own, built by the animal of its codename
(ruling 1.23), and what stays the same is the palette, the calm centre, the lines and the cells. Betta: the raft of
bubbles of the fighting fish. The owner chose its calm form (rulings 1.51, 1.53): fourteen flat discs in the upper left
corner, six eggs under them, the rest the ground colour; `assets/wallpaper/generator` (Rust, no dependencies) draws the
SVG and the PNG from the palette and a seed, and `./build.sh wallpaper` checks them. It also writes the raft at the head
of the documentation (`docs/assets/raft-dark.svg`, `raft-light.svg`), which the same check covers. Done-check: in `plan/tasks.md`. Out of scope: later releases; a logo unless the owner wants one.

### T08.24 The Raft look: launcher, views, question, notifications (ruling 1.51)
Depends: T08.23, T08.19, T07.7. What the owner chose from five themes: rounded bodies that touch, pill rows, no lines.
We draw the launcher and the views, so these can be round; mako takes a radius; the terminal and the borders of sway stay
square. Done-check: in `plan/tasks.md`. Out of scope: rounded terminals; blur; a bar.

### T08.25 The lock screen of the desktop, and idleness (D08.3)
Depends: T08.3, T08.22, T03.4. `swaylock` with the password of the account, by `Mod+Ctrl+l`, by the row `lock` of the
launcher, after ten minutes without input and before every sleep; the screens go dark after fifteen. `rang lock` is the
one way that all of them take. Done-check: in `plan/tasks.md`. Out of scope: a lock of the text console.
