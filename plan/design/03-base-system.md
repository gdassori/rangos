# 3. Base system

Re-designed 2026-12-24 after rulings 1.24-1.29.

## Scope

Services and runlevels, device manager, seat management, users and privilege, networking, time,
logs, power, audio and Bluetooth, the pack contents and firmware selection, the
hardware support policy. Left to other areas: kernel flavour, UKI, pack mount and A/B (2);
/data layout, LUKS (4); software installation, boxes (5); the approval broker and agent sandbox
(6); views (7); TTY/desktop session (8); image signing (9); test harness (10); installer UI (11).

Variants used below: **core-vm** (linux-virt, QEMU harness and CI, no firmware), **core-hw**
(linux-lts + packs, TTY session), **desktop** (core-hw + sway session, audio, Bluetooth).

## Binding inputs

- 1.18: "dobbiamo supportare rete on install, o la distro non puo' lavorare, quindi supporto wifi e
  ethernet ... e vogliamo il comando 'ip'" -> Wi-Fi + Ethernet from the live image; full iproute2.
- Questionnaire: "NetworkManager + iwd"; "sway + foot + grim" (desktop variant); "Both, desktop
  variant" (audio, Bluetooth); "User + ask for root"; "LUKS2 by default"; "x86_64 laptops";
  "Installer to disk"; "English UI, i18n-ready"; "Stable, bump each release".
- Superseded by ruling 1.24 (D1 is history, see 00-cross-area X11): "root in RAM, `/etc`/`/var`
  tmpfs, only `/data` persists" described the old RAM-root UKI. New binding input below.
- Orchestrator proposal: packs (modules + firmware, mounted at boot), generalised into packs by
  X2 — superseded by ruling 1.24/X21.4, see D03.12.
- 1.24: classic Alpine install, mutable root on an encrypted disk, `apk upgrade` in place;
  supersedes the RAM-root UKI as the installed system (X21.2: ext4 on one LUKS2 partition,
  `/home` on it, zram swap, `linux-lts` + mkinitfs with cryptsetup; the live medium keeps
  running root in RAM as the installer/rescue system only, X21.1).
- 1.25/1.26: bash is the login shell and the agents' command executor; busybox `sh` stays
  `/bin/sh` for system scripts. The agent is not the login shell.
- 1.27: missing commands are resolved by an explicit lookup (area 5); bash's
  `command_not_found_handle` calls it, never an agent (X4).
- 1.28: root filesystem is ext4 on LUKS2, no snapshots; recovery is the live USB plus
  `rang backup` of user data, not an A/B slot.
- 1.29/X21.4/X21.7: `ao` keeps `/etc/apk/world` and `/etc` under git on the installed system
  (area 5); root approval stays `rang priv`/`os-privd`, the agent never gets `doas` (unchanged).
- Because the whole root (not just `/data`) is now persistent and encrypted, every `/data/...`
  path this file used under the old design (state, logs) moves to the ordinary persistent
  tree (`/etc`, `/var`, `/home`); see D03.9 (superseded) for the mapping. `/data` as a
  separate encrypted partition is retired (area 4's redesign); this file assumes a single
  root+`/home` volume per X21.2 and flags the remaining cross-area conflict in Risks.

## Decisions

### D03.1 Runlevels and service set per variant
- Decision: keep Alpine's OpenRC runlevels (`sysinit`, `boot`, `default`, `shutdown`), add none.
  `PRODUCT_ID`-specific services are prefixed `os-` and live in the overlay. This table
  describes the **live/installer medium** (X21.1), which still runs root in RAM; it is
  unaffected by ruling 1.24.

| Runlevel | core-vm | core-hw | desktop |
|---|---|---|---|
| sysinit | devfs, dmesg, mdev (QC4 b, ruling 1.23) | devfs, dmesg, udev, udev-trigger, `os-fwtrace` (live only) | as core-hw |
| boot | modules, hostname, bootmisc, seedrng, sysctl, `os-data` (area 4), `os-state` | same | same |
| default | udhcpc on eth0, chronyd, syslog, `os-netstate`, os-ready (QC4 b) | dbus, networkmanager, chronyd, syslog, elogind, greetd, `os-netstate`, os-ready | as core-hw + bluetooth, tz/regdom applied by `os-locale` |
| user session (not OpenRC) | tmux | tmux | sway, pipewire, wireplumber, pipewire-pulse, mako, dbus session |
- Amended 2026-12-26 (T03.9): core-vm stays minimal: `networking`, `os-netstate` (T08.2) and os-ready; chronyd, syslog, seedrng and sysctl of its column are not built.

- **Installed system (new, X21.2).** Boot order changes because root is no longer tmpfs: the
  initramfs built by `mkinitfs` (carries `cryptsetup` and the keymap, X21.2) prompts for the
  LUKS2 passphrase, unlocks the root partition, `fsck`s and mounts it, then `switch_root`s
  into it — a real switch_root, unlike the live medium. From there Alpine's ordinary
  `sysinit`/`boot`/`default` runlevels apply unchanged (`udev`, `udev-trigger`,
  `networkmanager`, `chronyd`, `syslog`, `elogind`, `greetd`, `os-netstate`, `os-ready`); there
  is no `os-data`/`os-state` step (D03.9, superseded) because `/etc` and `/var` are already
  the persistent root, not a RAM overlay needing bind mounts from `/data`. `zram` swap is
  started in `boot` (`os-zram`, D04.6); no hibernation, no resume cmdline.
- `udev-settle` and `acpid` are not enabled (D03.2, D03.7); `mdev` and `hwdrivers` run on core-vm only (F16).
- iwd is started by its own init script (`iwd` in `default`); on core-vm it exits because linux-virt
  has no cfg80211 (measured, spike S2: `iwd [stopped]`, harmless, disabled on core-vm).
- **As built (T03.9), core-hw and desktop, live medium.** Started: `sysinit` devfs, dmesg, udev,
  udev-trigger; `boot` modules, hwclock (D03.6; syslog needs a clock service), hostname, sysctl,
  bootmisc, seedrng, `os-data`; `default` syslog, klogd (D03.8), dbus, elogind, networkmanager, iwd,
  chronyd, `os-netstate` (T08.2), os-ready, and bluetooth on desktop. `networking` (ifupdown-ng) is not enabled there:
  NetworkManager has the interfaces alone. The wired interface is `eth0`: eudev has no rule that
  renames network interfaces. greetd is on the installed system only (T08.1), where init starts it
  after the runlevel `default` and not in it (F97, D08.1): the first console of the live medium is
  the installer's. Not in the image yet:
  `os-fwtrace` (T03.7), `os-state` and `os-locale` (no task; T04.11 reads the regulatory domain and
  the keymap). core-vm is byte for byte what it was, so it has no chronyd, syslog, seedrng or
  sysctl, which the table gives it.
- **As built (T11.21), installed system.** The paragraph "Installed system" above decides, not the
  medium: an install from core-vm gives the same system as one from core-hw. `sysinit` devfs,
  dmesg, udev, udev-trigger (eudev, D03.2: NetworkManager needs it; no mdev, no hwdrivers); `boot`
  modules, sysctl, hostname, bootmisc, seedrng, hwclock; `default` syslog, klogd, dbus, elogind,
  networkmanager, iwd, chronyd. `networking` is not enabled. The configuration is
  `overlay-hw/etc/{NetworkManager,iwd,conf.d,network}` and `overlay-hw/usr/local/share/dbus-1`: build.sh puts it in every variant's image
  under `/usr/share/os/installed`, the installer copies it from there. The one difference D03.8
  asks for is in the file itself: `conf.d/syslog` gives a ring in memory when the root is in
  memory, and `/var/log/messages` (2 MiB, 8 older files) when it is on a disk.
- Wi-Fi joined on the medium (T11.21): the installer copies NetworkManager's profile
  (`/etc/NetworkManager/system-connections`, 0600) after the install commit, and only a file that
  the `/etc` repository ignores (X22), asked of git for each one. What is at the destination
  already, or a link on the way, is left as it is and counted as not carried over, unless it is the
  same file, root's and 0600: then an earlier run carried it (F172). iwd's file in
  `/var/lib/iwd` goes with it, since T03.1 (D03.5). The program for it is `installer-wifi`, a name of
  `rang` on the medium (`cli/src/installwifi.rs`).
  Only with proof of a join: a time above 0 for the profile, from NetworkManager itself
  (`connection.timestamp`; measured with 1.58: set at once when a connection is up, and in the file
  `/var/lib/NetworkManager/timestamps` at the same moment) or, if it does not say, from that
  file. The file alone carries nothing: the name of iwd's file needs the SSID, which is asked of
  NetworkManager. If that does not answer at all, a joined network is counted as one that could not be
  carried over, instead of as never joined.
  No time means no: a mistyped passphrase leaves a profile as well. Wired profiles stay behind. How many are carried over, not carried over or could not be is said, and
  how many profiles could not be read, of whatever network; never a name; none
  of it stops the install, which is complete by then.
- iwd exits at start when the kernel lacks a cipher it uses through AF_ALG, and bluetoothd without
  the Bluetooth core: `recipe/modules-services.list` and `recipe/modules-desktop.list` carry those
  modules. The drivers of the network cards are not in the image yet (T02.17), so iwd has no device.
- None of these services waits for a connection before it returns, so the login that comes after them does
  not either (measured: networkmanager 0.1 s, chronyd 0.01 s, also with a connection on which nothing
  answers; `test/installed-network.sh` compares a start with a card and one without). One that fails has its
  line in `/var/log/messages`. `XDG_RUNTIME_DIR` comes from `pam_elogind` alone; the other module
  `base-session` would take, `pam_rundir`, is not installed.
- Nothing listens on the network, nor on the local machine only (T03.3). The sockets that are allowed are a
  list with port and reason, `test/sockets-guest.sh`, checked on the three live images and on the installed
  system. It has one line: chronyd holds a UDP socket on a random port while it looks up its NTP pool, 5 s
  at most and again at each retry without a network; it serves no time (no `allow`), and its command port
  is closed (`cmdport 0`, in the package's own file: chronyc uses the Unix socket). NetworkManager's DHCP
  client is connected to its server, so `ss -l` does not list it and it needs no line. A network with
  DHCPv6 was not seen: its client may need one (UDP 546).
- Why: one set of services in all variants keeps CI (core-vm) faithful to the product; variants
  differ by kernel, firmware and packages, not by init logic.
- Rejected: s6/dinit (Alpine and OpenRC are ruled in D1); a separate `live` runlevel (the live
  system is the installed system minus `/data`; one code path).
- Evidence: spike S2 below (service list after boot, `rc-status -a`).

### D03.2 Device manager: eudev everywhere
- Decision: eudev in all three variants. mdev is removed from the image.
- Why: NetworkManager links `libudev.so.1` and `libelogind.so.0` and sway links `libudev` and
  libinput (all `apk info -R`, facts run 2026-12-24). eudev costs 756 KiB installed (`apk info -s eudev`).
  The same manager in CI and product removes a class of "works in the VM only" bugs.
  eudev also does the module autoload by modalias (`udev-trigger`), replacing `hwdrivers`.
- Cost: boot to `OS-READY` went from 1.5 s (mdev, no network) to 3.1 s (eudev + dbus +
  NetworkManager), 3 boots all 3.1 s, core-vm, KVM, q35 (spike S2). Where a boot spends its time
  (T03.2, 2026-12-27; `test/boot-times.sh` measures it in every run of CI):
  - Before T03.2, seconds from power on under KVM, 19 runs of CI of 2026-12-27, the faster of two
    boots in each, without a network card: core-vm 2.2 to 3.1 (median 2.8), core-hw 3.4 to 4.7
    (4.1), desktop 7.9 to 11.8 (9.5). The first line of OpenRC on the console came 1.4 to 2.2 s
    (1.8) after the start of the kernel on core-hw and 5.4 to 8.1 s (6.5) on desktop: two thirds
    of the boot of desktop were over before any service.
  - Since T03.2, seconds under KVM, the median of three boots without a network card. One run of
    CI (52129815725), so no more than a first look; the runner was neither fast nor slow (core-vm
    2.7 s from power on). `test/services.sh` has core-hw at 2.8 s and desktop at 4.2 s from power
    on in the same run, 3.3 and 5.3 s with a card.

    | image | from power on | kernel to `OS-READY` | of it, up to init | udev, udev-trigger | dbus, elogind, NetworkManager | other services | OpenRC between them |
    |---|---|---|---|---|---|---|---|
    | core-vm | 2.70 | 1.37 | 1.01 | - | - | 0.28 | 0.07 |
    | core-hw | 2.81 | 1.27 | 0.54 | 0.01 | 0.04 | 0.57 | 0.09 |
    | core-hw with `udev-settle` | 3.06 | 1.56 | 0.54 | 0.60 | 0.02 | 0.29 | 0.10 |
    | desktop | 4.16 | 1.79 | 1.05 | 0.02 | 0.02 | 0.58 | 0.10 |
    | desktop with `udev-settle` | 4.46 | 2.09 | 1.06 | 0.63 | 0.03 | 0.28 | 0.10 |
  - By phase, before and after, in emulation, where the guest's clock counts instructions (1 = 10^9) and is the
    same on a busy machine. Not seconds: only the proportions hold, and a wait costs nothing.

    | image | kernel to `OS-READY` | of it, up to init | udev, udev-trigger | dbus, elogind, NetworkManager | other services | OpenRC between them |
    |---|---|---|---|---|---|---|
    | core-vm before | 7.18 | 4.78 | - | - | 1.57 | 0.83 |
    | core-vm | 6.87 | 4.78 | - | - | 1.58 | 0.51 |
    | core-hw before | 12.98 | 9.54 | 0.19 | 0.16 | 1.69 | 1.40 |
    | core-hw | 5.80 | 2.83 | 0.14 | 0.14 | 1.67 | 1.02 |
    | core-hw with `udev-settle` | 6.42 | 2.84 | 1.07 | 0.18 | 1.40 | 0.93 |
    | desktop before | 40.95 | 37.16 | 0.15 | 0.20 | 1.95 | 1.49 |
    | desktop | 11.90 | 8.49 | 0.18 | 0.16 | 2.03 | 1.04 |
    | desktop with `udev-settle` | 12.41 | 8.49 | 1.07 | 0.16 | 1.66 | 1.03 |
  - So neither udev nor NetworkManager is where the time goes: both go on in the
    background. `udev-settle` is not enabled and stays so: it would add 0.3 s to both variants.
  - `os-data` is the longest service of both, 0.3 s, and 0.04 s after `udev-settle`. Nothing in it
    waits for udev: most of it is `modprobe ext4` (measured in emulation), which with udev still
    at work takes longer; what exactly it waits for is not known. It has to have the drives before
    it looks for the disk of `/data`. Until F120 nothing but this chance saw to that; now
    `disks-wait` does, when the first look finds none (D04.7), and a machine whose drives are all
    there does not wait.
  - The time went into unpacking the image from xz: core-vm holds 43 MB, core-hw 92 MB, desktop
    401 MB. The hardware variants are packed with zstd since T03.2 (D02.6).
  - OpenRC read the 58 (core-vm) to 69 scripts of `/etc/init.d` for their dependencies at each
    boot, a tenth of what follows the kernel. The build now does it once and leaves the result
    where OpenRC looks for it (`/var/cache/rc`, what its own `savecache` does on an installed
    system); OpenRC makes a new one when a script is newer.
  - Not done: `rc_parallel`. All that it could shorten is what the services take after init, 0.7 s of
    the 1.3 of core-hw and of the 1.8 of desktop, on two or more processors; it mixes their
    messages on the console and shows every order that is missing between two services. Not
    measured.
- X10 / QC4 (b), decided 2026-12-24 (ruling 1.23): eudev and elogind in core-hw and desktop; `core-vm` keeps the minimal stack (mdev, udhcpc) to hold the 2.0 s boot gate (X8); CI faithfulness comes from the core-hw tests, not from running the full stack in the fast CI variant. T03.2 measured where eudev+dbus+NM spend their 1.6 s on core-hw and desktop: above.
- Rejected: one service stack everywhere (X20, QC4 b overrides the "otherwise one stack everywhere" fallback); systemd-udevd (not on
  Alpine without systemd); keep mdev and run NM without udev (unsupported by NM).

### D03.3 Seat management: elogind, not seatd
- Decision: elogind (desktop, core-hw and core-vm). seatd is not installed. libseat uses the
  logind backend.
- Why (evidence, `apk info -R` and `-s`):
  - NetworkManager and libseat already depend on `libelogind.so.0`, so the elogind libraries are
    in the image regardless; the daemon adds 745 KiB. seatd is 41 KiB, so the delta is under 1 MiB.
  - Boxed GUI apps (area 5) need `XDG_RUNTIME_DIR`: seatd does not set it, elogind does through
    `pam_elogind` in the greetd PAM stack. Without elogind we would carry a profile snippet that
    every other login path must repeat.
  - elogind gives the logind D-Bus API that wireplumber (`wireplumber-logind`, 17 KiB), polkit
    and xdg portals use, lid/power-key/suspend handling (D03.7), and `uaccess` ACLs on /dev/dri and
    /dev/input for the active session. Kernel has `TMPFS_POSIX_ACL=y`, `DEVTMPFS=y` (linux-lts
    7.3.11 config, spike S4), so ACLs work on devtmpfs.
- Rejected: seatd (no runtime dir, no logind API, no sleep handling: we would rebuild half of
  elogind in shell); polkit (not needed, D03.5).
- Verified (T08.1, 2026-12-26, `test/greetd.sh`): on the installed system the session greetd opens has
  `XDG_RUNTIME_DIR`, made by `pam_elogind`.
- Verified (T03.4, `test/power.sh`, installed disk in QEMU): `loginctl list-sessions` has that session;
  `loginctl poweroff` and the power key end the machine, so `acpid` stays out (R03.3 did not happen); sleep and
  waking work. The lid and a real laptop are not verified. Without polkit elogind refuses `loginctl suspend`,
  `reboot` and `poweroff` to the user ("Access denied"): the user's way is `rang power` (D03.7).

### D03.4 Users and privilege: doas
- Decision: `DEFAULT_USER` (recipe) is created by the installer: uid 1000, shell `/bin/bash`
  (ruling 1.26, superseding the earlier "chosen by area 8" placeholder and any Korn-shell
  option raised and rejected in rulings 1.25/1.26: bash is both the human's login shell and
  the agents' command executor, `bash --noprofile --norc -o pipefail -c`; see 08-session-ui.md
  D08.1/D08.2 for the session built on it), password required, groups `wheel audio video render netdev`.
  No `input` group (logind ACLs give sway its devices; `input` would let the agent read every
  keystroke). Root has no password (locked); no direct root login.
- `doas` (34 KiB) with `/etc/doas.conf`: `permit persist :wheel`. `doas-sudo-shim` (3.7 KiB) provides a
  `sudo` command for scripts and boxes. `persist` keys on the controlling tty, so a timestamp
  earned in the human's shell does not apply to the agent's own pty.
- Agent integration (interface to 6): the agent runs as `DEFAULT_USER` with no tty-shared timestamp
  and never learns the password. X13: `doas` exists for the human only; the agent has no doas rights. A root action of the agent goes through `rang priv`; the daemon `os-privd` (06 D06.8) shows the exact argv to the human on VT 12 and, after approval, runs it through the stable path
  `/usr/libexec/os/priv-run` (a thin wrapper around `doas -- argv` that logs argv and result to
  syslog facility `authpriv`). This area supplies `doas`, the shim and `priv-run`; it does not supply the prompt or the policy.
- Why doas: `apk info -s`: doas 34 KiB vs sudo 1754 KiB; the doas root delta is +8 KB xz, sudo
  +0.5 MB (size job, 2026-12-24); one-line policy file the agent and user can read.
- Honest limit: the agent has the same uid as the user, so doas stops silent escalation, not a
  malicious same-uid process. The sandbox (6) is the boundary for that.
- Rejected: sudo (size, sudoers surface); polkit (python/glib weight, JS rules); `su` only (no audit trail).
- As built (T03.4, doas 6.8.2, measured). The rules are files the installer writes in `/etc/doas.d`:
  `10-wheel.conf` (`permit persist :wheel`), `ao.conf` (D05.1), `power.conf` (D03.7). The account is in `wheel`
  only; the other groups come with what needs them.
  - `persist` is narrower than a tty: it belongs to one shell process on one terminal, for five minutes. A script
    or a second shell on the same terminal is asked again. `doas -n` fails while a password would be needed, even
    in those five minutes.
  - A program without a terminal is refused ("a tty is required") and cannot give the password on stdin.
  - Hole: for those five minutes a program of the same account that reaches the tmux socket can type
    `doas <command>` into the shell that has the timestamp (`tmux send-keys`) and is root. The sandbox of an agent
    (T06.5) must not have the tmux socket. The other way to type into a terminal, TIOCSTI, is off for everyone
    (`dev.tty.legacy_tiocsti=0`).
  - `priv-run` is in the image and on the disk; `os-privd` runs every approved command with it (T06.2, D06.8).

### D03.5 Networking: NetworkManager + iwd, iproute2
- Packages: networkmanager, networkmanager-wifi, networkmanager-cli, networkmanager-tui (nmtui,
  648 KiB), networkmanager-openrc, iwd, iwd-openrc, iproute2 (full `ip`, `ss`), dbus, wireless-regdb,
  rfkill (busybox applet; util-linux not needed).
- `/etc/NetworkManager/conf.d/10-os.conf`: `[main] plugins=keyfile, auth-polkit=false,
  dhcp=internal, hostname-mode=none` and `[device] wifi.backend=iwd`.
- Access control: without polkit a non-root `nmcli` is refused ("Not authorized to control
  networking"); with `auth-polkit=false` it works (spike S2b, user `u1`). Any local user may
  change networking: acceptable on a single-user laptop; documented.
- **Who can read a Wi-Fi passphrase (T11.21, measured 2026-12-26, NetworkManager 1.58).** The
  profile is mode 0600, root's, but with `auth-polkit=false` NetworkManager answers every local
  user who asks for it: `nmcli -s -g 802-11-wireless-security.psk connection show <network>` prints
  it to an account in no special group, on the medium and on the installed system
  (`test/installed-network.sh` checks that it is so). The mode of the file keeps it from a copy of
  the disk's files and from the history of `/etc`, not from the programs of a session, an agent
  that reaches the system bus included. `connection.permissions=user:<other>` does not change it.
  Ways to close it, none taken: (a) `auth-polkit=root-only`: the user can then no longer change
  networks at all without `doas`; (b) polkit (`polkit-elogind` and 3 packages it needs, 0.8 MiB
  beside what is there), one more daemon with rights of root, and rules to write; (c) a policy file
  for the bus, `/etc/dbus-1/system.d`, of one rule that refuses `GetSecrets` of
  `org.freedesktop.NetworkManager.Settings.Connection` to everyone but root: no package; tried in a
  container: the user gets nothing, root does, and the user still connects, disconnects and changes
  a profile, whose passphrase stays. Its price: `nmcli -s` no longer shows the user a passphrase
  they typed (`doas` is needed for it), a profile the user clones is without it, and `nmtui` and
  the desktop's tools have to be tried with it.
- Ethernet: NM auto-creates "Wired connection 1" with DHCP. Spike S2: `nmcli -t device` shows
  `eth0:ethernet:connected`, `ip -4 addr` shows `10.0.2.15/24`, default route and DNS from NM.
- Wi-Fi in the live image: `nmcli device wifi connect`, `nmtui`, and the installer's first screen
  (area 11) which drives `nmcli`. A view (area 7) can wrap the same commands. iwd keeps its
  state in `/var/lib/iwd`; NM in `/etc/NetworkManager/system-connections`. Both are RAM-only in
  live; on the installed system they are simply files under `/etc` and `/var/lib/iwd`
  (superseded path, was `/data/state`, D03.9) so the user types the passphrase once.
- Regulatory domain: `wireless-regdb` (15 KiB) is an ordinary apk package on the installed
  system (superseded: "always in the pack", D03.12). The country code is **not** on the
  kernel cmdline, now for a different reason than before (superseded: the old reason was
  "cannot be baked into a signed PE"; X21.3 instead generates the cmdline locally on every
  kernel upgrade via the Secure Boot trigger, so a per-machine value on the cmdline is
  possible but still not chosen, to keep one code path with Secure-Boot-off machines).
  Instead it is a value in `machine.conf`, which X21.3 turns into **ordinary `/etc` config**
  on the installed system (no longer an ESP file read before the kernel; was D04.5/T04.11),
  validated against ISO 3166 alpha-2 and applied at runtime by `iw reg set <CC>` (or a
  generated `/etc/modprobe.d/cfg80211.conf` option, whichever `rang hw` picks) once userspace
  is up; the live medium (X21.1) still reads it from the ESP as before, since it has no
  persistent `/etc`.
- DNS and `/etc/resolv.conf`: owned by NetworkManager (`dns=default`, it writes the file; spike S2
  shows `# Generated by NetworkManager`). No local resolver in v1. VPN split DNS is out of scope.
- Hostname: static. Live: `HOSTNAME` from the recipe. Installed: asked by the installer
  (default `PRODUCT_ID`), kept in `/etc/hostname` (superseded path, was `/data/state/hostname`,
  D03.9), `hostname-mode=none` so DHCP never renames.
- Captive portals: NM connectivity check (`[connectivity] uri=...`). State `portal` is shown in
  the status line (area 8). `rang net login` opens the portal page: Chromium on desktop, `links`
  (1.4 MiB, text mode) on TTY. Whether the periodic probe is on by default is Q03.1.
  As built (T08.5, `cli/src/netlogin.rs`): `rang net login` asks by itself and does not wait for NetworkManager to say
  `portal`. It sends one plain HTTP request, only when it is run, to the first host in `/etc/apk/repositories`, for the first
  bytes of the package list: the packages come from there, so no other party learns that this machine is there. The list means
  `open`, any other page or a redirect elsewhere `portal`, no answer `offline`, an error `unclear`. The page opens in chromium
  or firefox on the desktop or in `links` on a terminal where one is installed (none is in the image), and its address is
  printed. NetworkManager's own check, and with it the word `portal` in the status line, is not configured yet: Q03.1 says
  when it is to ask, and it is no part of T08.5.
- No listening sockets by default: no sshd, no mDNS, no firewall daemon in v1. Rule checked by
  `ss -lntu` (T03.3; core-vm has no `ss`, so the test reads `netstat` there: the Done-check's command would
  print 0 on it whatever listens).
- Why: NM + iwd is the user's ruling; measured cost (spike S1): +9.87 MB xz in the initrd for NM,
  wifi, cli, iwd, iproute2, eudev, dbus (raw +32.2 MB); built image initrd 16.9 MB vs 7.0 MB.
- Rejected: connman (ruling); wpa_supplicant backend (+11 MB raw, second Wi-Fi stack); systemd-resolved.
- Wi-Fi association is verified with simulated radios (T03.1, `test/wifi.sh`, 2026-12-27): WPA2 and
  WPA3, through `nmcli` as the user and through the installer's wizard. Not verified: a real card.
- **Who joins a network by itself (T03.1).** With NM's default (`wifi.iwd.autoconnect=yes`, kept)
  iwd does, and only a network it has a file for in `/var/lib/iwd`; NM follows it. NM writes that
  file when a profile is made or changed, not for a profile it finds at its start: a profile
  alone, which is what the installer carried over before, never joined. So the installer carries
  iwd's file too (`installer-wifi carry`): the passphrase is then in two files of the encrypted disk, both root's,
  mode 0600. A network goes over with both files or not at all, and the install says how many did
  not: an open network has a file of iwd's too, only a hotspot of the machine itself has none.
  Rejected: `wifi.iwd.autoconnect=no`, where NM joins by itself: when the first attempt
  after a lost link meets an access point that is not back yet, NM takes iwd's failure for a wrong
  passphrase and does not try again until somebody asks.
- **After a lost link (F116, measured 2027-01-02, iwd 3.12, NM 1.58.1)** iwd joins again 13 to 20 s after the network is
  back (KVM, out of range for 5 to 25 s). If the last scan was under about 30 s old, the network just joined included, the
  kernel still lists the access point, and iwd tries it at once and fails (`connect-timeout`). Then it
  puts it on its blacklist, and passes it over at every scan (`autoconnect: No suitable BSSes found`). With iwd's
  own settings that is 60 s, and with the scans at growing distances the network was joined after 86 or 87 s, in
  12 of 12 such rounds. A second failure meanwhile makes it 30 times as long, half an hour. That happens when NM is some seconds
  behind: it takes the short attempt, already over, for a new connection, asks iwd to connect once more, and calls the failure a
  wrong passphrase. In 3 of 3 rounds with NM held up for 3 s nothing had joined after 200 s.
  So `/etc/iwd/main.conf` (`overlay-hw`, on the medium and the disk) has `[Blacklist] InitialTimeout=10` and `Multiplier=1`:
  over before iwd's second scan, and no longer after a second failure. NM held up: 15 to 19 s in 9 of 9 rounds. With
  `InitialTimeout=10` alone NM held up still meant nothing after 200 s (3 of 3), 30 times ten seconds. `test/wifi.sh`
  checks the three cases, each within 60 s.
  - What it changes besides: an access point that fails is left alone for 10 s instead of 60. Of several with one name iwd
    still takes another first. A wrong passphrase is no matter of the blacklist: one that no longer fits the access point is
    tried every 8 s with and without it, and one that was refused as it was typed is not tried again.
  - Left, a defect of NM that no setting was found for: it hears of the short attempt and of its end within some
    milliseconds, before its own activation has begun, drops the activation half way and keeps it in its list. When
    iwd joins later, NM says `Connection '<network>' is already active` and asks iwd to disconnect, after
    which iwd joins nothing by itself. `nmcli connection up <network>` works, sometimes at the second try. Under KVM it was
    seen only with NM stopped for most of the time (4 of 4 rounds, with and without the setting), and in none of 6 with six
    busy loops for each processor. In emulation, where NM needs 20 ms for that step: 1 of 4 rounds before, 2 of 8 with the setting.
- **After a refused passphrase** NM keeps a profile with it, and nmcli writes the next one typed
  behind it at its prompt (`installer-wifi join` empties that line first). The installer (`installer-wifi join`) deletes the profile of its own attempt. It knows it by a random
  name it gives it (`nmcli ... connect <network> name "<network> <random>"`); when it has joined, the
  profile gets the plain name of the network (NM keeps the name of its file). "New since the attempt" was no proof: another profile of the
  same network, made meanwhile, was deleted. If the network has a profile already, nmcli would not use it
  with a name but make a second one: then it joins without a name and deletes nothing, and says that
  the user may have to (`nmcli connection delete <network>`), as in a shell.
- **The name of a network (F172, measured 2027-01-02, NM 1.58.1, iwd 3.12).** It can be any 1 to 32 bytes.
  iwd drops a network whose name is not UTF-8 from its scans: it is on the air (`iw` shows it), and
  neither `nmcli`'s list nor the wizard's has it, and `nmcli` finds no such network by any spelling.
  `nmcli` also takes a name that could be its own option `--ask` or `--show-secrets`, shortened or
  with one dash (`-a`), for that, wherever it stands. `installer-wifi join` tries neither and the
  wizard says that no network with such a name can be joined; `installer help network` says it of the
  list. Every other name that begins with a dash works. The list is asked with `-e no`: with `-t` alone
  `nmcli` writes `a\:b` for `a:b`, and a network with a colon or a backslash in its name could not be
  joined from the wizard.
- **How long joining takes (F172, measured the same day).** `installer-wifi join` sets no limit, because
  nmcli has its own: with NM hung it ended after 35 s, with iwd hung 90 s after the start, or about as long
  after the passphrase if iwd hung while it was typed. Ctrl-C ends it at any time. A limit of ours could
  not tell a hung nmcli from a person who is typing, and would end the prompt under their hands.
- **The password of a network (F174, measured the same day).** When nmcli asks (`--ask`), its 90 s count the
  typing. In 5 of 7 rounds it ended by itself about 90 s after its start, with `Timeout 90 sec expired`; in 2 the
  prompt still stood later. As it ended it wrote what had been typed so far on the screen in clear, and the rest went to
  the next program. With the echo off before nmcli starts, its prompt is not seen at all. So
  `installer-wifi join` asks itself: nmcli runs without `--ask` first, which joins an open or a saved network and
  otherwise says at once that it needs a password; then the password is read, with no limit of time (Enter alone or Ctrl-C
  leaves), and a second nmcli gets it on its stdin. The echo is off from the start to the end, and what is typed and not read is dropped.
  A time-out and a network that is not in reach have words of their own. One that has gone since the last scan
  is refused by NM in the same words as a wrong password. `nmcli --ask` in a shell is as it was.
- **NM starts first, and iwd when NM has asked for it (F126, F182, measured 2027-01-03, NM 1.58.1, GLib 2.90.2, iwd 3.12).**
  - F126: NM asks for iwd once, when it has a Wi-Fi interface. The package of iwd has a file for the bus that is for systemd
    (`Exec=/bin/false`): without an iwd NM was told an error at once, and there was no Wi-Fi until NM was started again. Our
    file of that name in `/usr/local/share/dbus-1/system-services`, which the bus reads before `/usr/share`, has
    `Exec=/bin/true`: the bus lets NM wait until iwd is there, 25 s at most.
  - F182: GLib asks for iwd's list of objects in a thread of its own (`initable_init`, `gio/gdbusobjectmanagerclient.c`), and
    the main thread of NM takes the signals meanwhile. `signal_cb` drops a change of an object that the thread has not put into
    its table yet. So if iwd goes to `connected` after it has sent the list and before the thread has read it, NM
    keeps `connecting`, and `act_stage2_config` (`nm-device-iwd.c`) waits for the change without a limit of time. With iwd started first,
    and NM after a delay of about 80 ms, aimed at the moment: 7 of 259 starts stayed there. In all seven the list was sent 0.4 to 2.4 ms
    before `connected`. With the two services just started one after the other: 2 of 85, and with
    the processors busy 0 of 25, iwd being connected long before NM asked.
  - So `/etc/conf.d/iwd` puts iwd after NM (its package has it before), and its `start_pre` runs `iwd-wait`, another name of
    `rang`, until NM has its name on the bus: NM takes that after it has asked for iwd. Then the list is sent as soon as iwd
    is on the bus, before iwd has looked for a network: about 90 ms or more before `connected` in 140 of 140 starts, also with the
    processors busy, and none of them was lost. The wait ends after 10 s, with a line in the log; without a radio there is none.
  - Left: NM restarted by hand while iwd is joining can still miss it (read in the source, not tried). The place
    to close it is GLib, or NM, which could ask for the state once more when it has the list. And whatever asks for iwd on the bus while it
    does not run waits up to 25 s for the error.
  - iwd that dies and is started again is found by NM itself. Not covered: iwd comes later than 25 s after NM first asked; then NM has to
    be started again (`rc-service networkmanager restart`). To close it, iwd's service would have to restart NM, which
    takes the wired link down as well; not done.
- **Two radios** (open, F122, iwd 3.12): iwd deletes the interface the driver made for a new radio and makes
  `wlan<number of the radio>` itself. If a second radio is registered between the two and gets that name,
  iwd fails ("NEW_INTERFACE failed") and the first radio has no interface until iwd is started again.
  Seen with two simulated radios, registered one right after the other: 4 of 28 loads with a slowed kernel;
  with one radio in none of 31. Radios that are there before iwd starts are safe, whatever their names.
  - Why iwd does so (its source, `src/manager.c`): it wants one interface of a known kind for each radio, owned
    by its own socket, so that the kernel removes it when iwd ends. It keeps the driver's for a list of
    drivers (rtl81*, rtl87*, rtl88*, rtw_*, brcmfmac, bcmsdh_sdmmc), because one of them crashes the kernel when
    it is deleted. The source names no driver for which keeping it is bad.
  - `[DriverQuirks] DefaultInterface=*` closes it (0 of 30), and is not set. It would change the way of every
    machine, for drivers with which nobody here has tried it, to close a gap between two messages to the
    kernel in machines whose radios come at the same moment. And iwd restarted with it on a running
    system finds no interface at all: its own went with the old process.
- `test/wifi.sh` moves its second radio away before iwd starts, so it does not meet F122.

### D03.6 Time
- Decision: chrony (300 KiB; root delta +0.16 MB xz) with `makestep 1 3`, `rtcsync`, `pool pool.ntp.org iburst`.
  Hardware clock is UTC. `hwclock` runs at boot and shutdown.
- Floor: if the RTC is older than the image build time (`BUILD_DATE` in os-release, area 2), the clock
  is set to the build time first, so TLS and `apk` work on a machine with a dead RTC battery.
- As built (T03.5, `test/clock.sh`):
  - `BUILD_DATE` is the build's one timestamp (`SOURCE_DATE_EPOCH`, else the time of the commit, D02.6), in
    seconds, so the image stays reproducible.
  - Live medium, all variants: `/init` sets the floor before it mounts anything.
  - Installed system: its os-release is not ours and its `/init` is not either, so the number is in
    `/etc/conf.d/hwclock` (`templates/hwclock.in`), which the installer copies with the rest of
    `/usr/share/os/installed`. The service hwclock applies it, and all that asks for the clock comes after
    it; udev, before it, does not. It is the time of the medium, not of the install or of the last
    shutdown: an install made with a clock in the future must not keep the machine there.
  - The kernel sets the system's clock from the RTC by itself (`CONFIG_RTC_HCTOSYS`, both kernels). The
    service no longer does it again (`clock_hctosys="NO"`): on the live medium that put the clock back
    behind the floor for a moment.
  - core-hw, desktop, installed: chronyd then steps the clock as soon as a server answers. `makestep`,
    `rtcsync` and the pool are in the package's own `chrony.conf`, which is left as it is. The kernel writes
    the right time to the RTC seconds later, so the next start is right without a network too.
  - core-vm has no chronyd: the clock runs on from the RTC or from the floor, and nothing corrects it.
  - Limit: a certificate younger than the build is refused until chronyd has a server.
- Timezone, as built (F153, 2026-12-28; `test/timezone.sh`, `test/installer-views.sh`): `/etc/localtime`, a link
  into `/usr/share/zoneinfo`, and `/etc/timezone`, the name; both are in the `/etc` repository. The live medium is
  on UTC, and so is an installed system whose installer was given no zone: then neither file is there.
  - Asked in the step "user": a city or a country is typed, in any case (`rome`, `new york`, `italy`), and there is
    no list to scroll. One zone is taken, of several the names are shown, a place that is not known is refused.
    `timezone` of the answers file and `--timezone` take the same words, and refuse before the disk is touched. The
    last step and the output of `installer run` name the zone.
  - Suggested is the main zone of the country the keyboard layout is called after, and one button takes it. It is
    never taken by itself: the time zone of a layout is a guess. Nothing is suggested for `us`, `ca` and `latam`. That
    layout is all the machine knows of its place by itself: the hardware clock says no zone, and nothing is asked
    for this, of a server or of the networks in the air.
  - The medium has the names only, with the country of each: 597 lines, 15 kB, made by the build from the pinned
    package. The core-vm UKI grew by 15 kB, to 24.19 MB of the 25 allowed; all the data would be 79 kB of xz more.
    The data is the package `tzdata` in the base set of the installed system (441 KiB; 1.5 MiB on the disk), with
    or without a zone, so that it can be changed later (`docs/administration.md`). No `rang` verb for that: there
    is none for the settings of the system.
  - Whoever asks the C library for the time has it: `date`, the status line, cron, the login screen. In a box
    distrobox puts the file over the box's own `/etc/localtime`. The sandboxes of `ao --sandbox` have an
    `/etc` of their own and stay on UTC.
- Why chrony over busybox ntpd: steps and slews, tracks RTC drift, NTS available later
  (`chrony-nts`, +33 KiB). Busybox ntpd has no `makestep` equivalent in a daemon and no RTC support.
- Rejected: systemd-timesyncd (n/a); ntpd busybox (above).
- Evidence: sizes from `apk info -s` and the xz size job; behaviour: `test/clock.sh`.

### D03.7 Power, lid, battery, brightness
- Decision: elogind handles power key, lid and sleep (`/etc/elogind/logind.conf`:
  `HandlePowerKey=poweroff`, `HandleLidSwitch=suspend`, `HandleLidSwitchExternalPower=suspend`,
  `HandleLidSwitchDocked=ignore`). `loginctl suspend` is the user command; `rang power suspend` wraps it.
- Suspend mode: follow firmware (`/sys/power/mem_sleep`); Intel Arrow Lake laptops are s2idle only,
  so no `deep` is forced. No hibernate: the root is RAM (D1), `HIBERNATION=y` exists in the kernel
  but resume would need a swap partition and cmdline we do not manage. Documented non-goal.
- Power profiles: no daemon. `power-profiles-daemon` needs polkit, glib and python (py3-gobject3);
  `tlp` needs perl (`apk info -R`). `rang power profile {saver|balanced|performance}` writes
  `/sys/firmware/acpi/platform_profile` (`ACPI_PLATFORM_PROFILE=y`) and cpufreq EPP (`X86_INTEL_PSTATE=y`);
  a udev rule on AC change sets `balanced` on AC, `saver` on battery below 30 %.
- Battery: status line reads `/sys/class/power_supply/BAT*`; low-battery notification at 10 %
  and clean suspend at 4 % by a small `os-battery` loop in the session.
- Brightness and keyboard backlight: `brightnessctl` (21 KiB, ships its udev rules, group `video`).
  Desktop binds XF86 keys (area 8); TTY uses `rang brightness`.
- Console: `kbd` + `font-terminus` (2.2 MiB) via `os-locale`: `ter-v28n` when the framebuffer
  is 2000 px wide or more, else `ter-v16n`. Keymap chosen at install, applied to console and sway (D03.15).
- Why no acpid: elogind reads the power button and lid as input events, so acpid has nothing left
  to do; `acpid` is 86 KiB but a second owner of the same events. If T03.4 shows elogind cannot
  power off cleanly under OpenRC, acpid is the fallback (core-vm only needs the QEMU power button).
- Rejected: tlp, power-profiles-daemon (dependencies above); `s2idle` forced off (no evidence).
- As built (T03.4); this replaces what differs above.
  - Verbs: `rang power [profile <saver|balanced|performance>|suspend|off|reboot]` and
    `rang brightness [--keyboard] [<n>%|+<n>%|-<n>%]`. Sleep is `rang power suspend`; there is no `rang suspend`.
  - What the machine does not have is an answer, not an error: exit 0, `"available":false` and a `reason` in words
    (`rang power --json` has `null` for it, `suspend` false). Failing at something the machine has is an error. A
    caller reads `done` or `available`, not the exit status alone.
  - Root: `/usr/libexec/os/power-priv` behind `permit nopass`, because the keys of the machine do the same without a
    password. It knows these words and nothing else. So any program of the account can turn the machine off, an
    agent too, until its sandbox (T06.5: no new privileges) stops doas; the text for agents says not to.
  - The udev rule runs `rang power auto`: it sets a profile only when the source of the power changes, so the
    choice of the person stays until then. A change whose profile was refused is tried again at the next event.
  - The first control that has a profile (the firmware's, then each processor's) decides on it: when that one
    refuses, nothing is changed and `rang` fails. A processor that refuses beside it is tolerated.
  - No `brightnessctl`: `rang` writes the value itself, needs no group `video`, and never sets a screen below its
    lowest step.
  - On the first console the rows `suspend`, `reboot` and `power off` of the launcher ask `y/N`, then hand the screen
    to `rang power`: what it says stays there until a key, so that the box is not under the lines of the shutdown.
  - The battery (F106): `os-battery` is a name of `rang` that cron starts every minute, as root, and no loop in the
    session: it has to work when nobody is logged in, or when the session hangs. From 10 % down it writes
    `/run/os/battery.notice`, which a login shell and the launcher show (`--notice`, D08.10), and sends it once to a
    running desktop (`notify-send`). At 4 % it asks the login manager for the sleep. Woken without a charger,
    the machine sleeps again at 3, 2 and 1 %, so that there is time to save. The udev rule takes the notice away
    when the charger comes. A charger that is too weak counts as none: what decides is that the battery loses power.
  - Not built: a lock when the machine wakes on the console. The live medium has no cron and so no `os-battery`.

### D03.8 Logs
- Decision: busybox `syslogd` + `klogd` (Alpine `syslog` service). Live medium (X21.1):
  circular buffer in RAM (`syslogd -C256`, read with `logread`), unchanged. **Installed
  system, superseded by ruling 1.24/1.28 (D03.9)**: `/var/log` is simply the persistent root's
  own `/var/log`, no bind mount from `/data/logs` — `syslogd -s 2048 -b 8` (2 MiB x 8
  rotations, 18 MiB cap) writes there directly, `dmesg` saved at boot to
  `/var/log/boot/<n>.dmesg`, keep 10. OpenRC `rc_logger=YES` writes `/var/log/rc.log`.
- No persistent log before the LUKS2 root is unlocked: the early boot log stays in the ring
  buffer and is flushed into `/var/log` right after `switch_root` (D03.1), once `syslog`
  starts in the `default` runlevel on the real root.
- pstore is not used: `CONFIG_EFI_PSTORE` is unset and `PSTORE_RAM=m` needs reserved memory
  (linux-lts config, spike S4).
- Rejected: rsyslog/syslog-ng (size, no need), journald (n/a), logging directly to the ESP.
- `rang logs` (area 7 can wrap it) = `logread` live, `cat /var/log/messages*` installed
  (superseded path, was `/data/logs/messages*`, D03.9).

### D03.9 Persistent system state: retired on the installed system (ruling 1.24/1.28, X21.2)
- Superseded. The whole decision (bind-mounting a `state.list` of paths from `/data/state`
  over a RAM root) described the old UKI design and no longer applies to the **installed
  system**: once `/etc` and `/var` are the persistent, encrypted root (X21.2) there is nothing
  to bind-mount — a file written to `/etc/NetworkManager/system-connections` or
  `/var/lib/iwd` simply survives a reboot like on any classic Alpine install. `os-state` and
  `os-data` (area 4) are dropped from the boot sequence (D03.1).
- New decision: the **live/installer medium** (X21.1) keeps exactly this mechanism — it still
  boots root in RAM and needs to recover Wi-Fi/Bluetooth state and the installer's own
  progress across a reboot during the install; `state.list` and `os-state` stay, scoped to
  that medium only, and are owned by area 2 (boot/image) rather than renamed here.
- Path mapping for anything in this file or its Interfaces that used to read `/data/state/*`
  or `/data/logs/*` on an installed system: `/data` as a separate encrypted partition is
  retired (area 4's redesign, flagged as a cross-area conflict in Risks below, since area 4 is
  not owned by this file). This file assumes the X21.2 layout (one LUKS2 root with `/home` on
  it) and reads its old `/data/state/<x>` paths as `/etc/<x>` or `/var/lib/<x>` (whichever
  Alpine uses upstream) and `/data/logs` as `/var/log`, i.e. exactly where they already are
  on a classic Alpine install. `~/.claude`, `/data/recipe`, `/data/models`, `/data/apps` (areas
  5/6) are that area's business, not restated here.
- Why: a mutable, persistent root is simpler and more standard than a RAM root with
  bind-mount plumbing; it is also what every other classic Linux distro does, so there is
  nothing bespoke left to document or test here beyond the usual `/etc` permissions.
- Rejected: keeping the bind-mount scheme for the installed system out of inertia (adds
  complexity ruling 1.24 explicitly removed); an overlayfs on `/etc` (was already rejected,
  doubly so now that `/etc` is simply writable).

### D03.10 Audio and Bluetooth (desktop variant)
- Decision: `bluetoothd` as an OpenRC service (`bluetooth`, bluez 2.7 MiB; D-Bus policy allows any
  local user, so no group is needed, read from `bluetooth.conf`). PipeWire, WirePlumber and
  `pipewire-pulse` start from the sway session (`os-session-audio`, restart loop capped at 3/min), not from
  OpenRC: they are per-user and need the user's `XDG_RUNTIME_DIR` and session bus.
- Why: OpenRC user services need a session-start hook we do not have; the audio server lives
  exactly as long as the seat session. `pipewire-pulse` is required by boxed apps that expect
  PulseAudio. BlueZ A2DP goes through WirePlumber's bluez monitor.
- Sizes (xz root delta, size job): audio set +8.6 MB, bluez +3.3 MB (raw 47 MB and 25 MB incl. libs).
- Core-hw/TTY has bluez only if the user adds it (`ao`, area 5); no audio server.
- Rejected: PulseAudio (older, no video/Bluetooth future), ALSA-only (no mixing), OpenRC user services (above).

### D03.11 Desktop graphics weight, and where it lives
- Measurement (spike S1, alpine:3.25, xz of the root delta over the core base 3.92 MB):
  sway + foot + grim + slurp + wl-clipboard + mako + swaylock + swayidle = +74.8 MB xz (raw 293 MB).
  The weight is Mesa: `mesa-dri-gallium + mesa-egl + mesa-gbm` alone is +59.1 MB xz (raw 246 MB); `du` of that root: `usr/lib/libLLVM.so.23.1` 185 MB, `libgallium-26.3.2.so` 44 MB.
  greetd + tuigreet +1.2 MB xz; elogind + greetd + doas + chrony + tzdata set +2.7 MB xz.
- Consequence, superseded by ruling 1.24 (X21.4): the old decision put the desktop userland
  in a dm-verity `desktop` pack on the ESP to keep it out of the RAM root (X2). On the
  **installed system** this reasoning is gone: the desktop userland (sway, mesa, pipewire,
  bluez, fonts) is the `${PRODUCT_ID}-desktop` meta package, installed with plain `apk add`
  into the root like any other package (X21.4), sized by disk space, not by a RAM/pack
  budget. The **live medium** (X21.1) still boots root in RAM and may keep the pack
  mechanism for its own `desktop` variant image; that is area 2's call, unaffected here.
- Measured by T03.6 (2026-12-27, the packages of `recipe/desktop.lock`, disk space as apk counts it, without the
  kernel). There is no `${PRODUCT_ID}-desktop` package yet: what is measured is the closure of `PACKAGES` and
  `PACKAGES_desktop` of `recipe.conf`, which is what that package has to depend on.

  | Set | Installed | Packages |
  |---|---|---|
  | core-hw | 56.2 MiB | 114 |
  | desktop | 355.3 MiB | 204 |
  | desktop, nothing of it needing LLVM (no llvmpipe, no radeonsi) | 174.9 MiB | 204 (a stub for `llvm23-libs`) |
  | desktop, without `mesa-dri-gallium` in the list | 355.2 MiB | 203 |

  The desktop is 299.1 MiB over core-hw, and **180.4 MiB of that is LLVM**. `apk info -s`: `llvm23-libs` 180.0 MiB,
  `mesa` 43.0, `pipewire-libs` 5.5, `spirv-tools` 5.1, `sway-wallpapers` 4.8.
  On an installation (T08.22, 2026-12-28, `installer plan` in a machine without firmware of its own): 314.9 MiB in 173
  packages without the desktop, 613.3 MiB in 260 with it, 298.4 MiB and 87 packages more.
- So llvmpipe and radeonsi **cannot be split off by the package set**. `mesa-dri-gallium` is links only; every gallium
  driver is in the one `libgallium` of `mesa`, which wlroots needs and which is linked to LLVM. Saving the 180.4 MiB
  takes a Mesa of our own, built without the two (what they weigh inside `libgallium` is not measured); a Radeon card
  and a machine without a GPU driver then have no OpenGL. Not done: it is a package to maintain, for disk space.
- The command, in a checkout after `VARIANT=desktop ./build.sh all` (which leaves the locked packages in
  `out/.cache/apk`); a line `OK: <size> in <n> packages` for each row of the table, in its order:

  ```sh
  docker run --rm -i -v "$PWD:/src:ro" alpine:3.25 sh -eu <<'EOF'
  . /src/recipe.conf
  mkdir /repo && cd /repo
  grep -v '^#' /src/recipe/desktop.lock | while read -r n v sum; do
    echo "$sum  /src/out/.cache/apk/$n-$v.apk" | sha256sum -c -s && cp "/src/out/.cache/apk/$n-$v.apk" .
  done
  apk mkndx --allow-untrusted -o Packages.adb ./*.apk > /dev/null 2>&1
  apk mkpkg -o /stub-1.apk --info name:stub --info version:1 --info arch:x86_64 --info provides:so:libLLVM.so.23.1=23.1
  root="apk --root /r --arch x86_64 --allow-untrusted --no-cache --repositories-file /dev/null"
  size() { rm -rf /r; mkdir /r; $root add --initdb > /dev/null; $root --repository /repo/Packages.adb add --simulate "$@" | tail -n 1; }
  size $PACKAGES $PACKAGES_core_hw
  size $PACKAGES $PACKAGES_desktop
  size /stub-1.apk $PACKAGES $PACKAGES_desktop
  size $PACKAGES $(echo "$PACKAGES_desktop" | sed 's/mesa-dri-gallium//')
  apk --root /src/out/desktop/rootfs --no-network info -s llvm23-libs mesa pipewire-libs spirv-tools sway-wallpapers
  EOF
  ```

### D03.12 Hardware: modules and firmware selection (superseded mechanism, same facts)
- Superseded by ruling 1.24 (X21.4): the `mod`/`fw-*` dm-verity squashfs packs (old X2) are
  retired for the installed system — there is no A/B slot to pin pack hashes into, and a
  mutable root can simply hold the files it needs like any classic Alpine install. The
  **live/installer medium** (X21.1) still boots a RAM root and may keep a pack-like mechanism
  for the full firmware set it carries (area 2's call); this file's decision below is about
  the installed system only. All size measurements below stay valid evidence; only the
  mechanism changes.
- New decision. On the installed system, kernel modules for `linux-lts` and the firmware
  this machine uses are ordinary files under `/lib/modules/<kver>` and `/lib/firmware`,
  owned by the `linux-lts` apk package and by `linux-firmware-<vendor>` apk packages (X21.4)
  that the installer selects and `apk add`s into the root, exactly like Alpine's own
  installer. `linux-firmware-none` is still installed first so `linux-lts` does not pull
  every firmware subpackage (same reasoning as the old decision). `mkinitfs` (X21.2) builds
  the installed system's initramfs (with `cryptsetup` and the keymap) from the modules that
  are actually present on disk, not from a separate pack.
- Selection algorithm, unchanged in spirit, simplified in mechanism: the installer still runs
  `os-hwfw`'s probe (opened-firmware trace plus modalias match, same two methods and the same
  open point about inotify-on-squashfs, now moot since firmware lives on ext4) to decide
  *which* `linux-firmware-<vendor>` packages and files to keep; what changed is that the
  result is `apk add linux-firmware-intel` (etc., or a package built to carry only the
  selected files, T03.6-equivalent work for area 2/11) rather than a pack root-hash pinned in
  a signed UKI. Later hardware: `rang hw add-firmware` still works, now as a plain `apk add`
  of the missing vendor package (or `rang hw add-firmware <module|device>` downloading a
  single file as before, if the installer chose a trimmed custom package over the whole
  vendor one — that trade-off is T03.6's to re-measure).
- Why. The pack/dm-verity machinery existed to let a signed, read-only RAM root carry a small
  firmware subset without rebuilding; on a mutable installed system that reason is gone, and
  `apk` already does deterministic, signed (Alpine's own keys), reproducible package
  management for exactly this.
- Rejected: keeping the pack mechanism just for firmware pinning on an otherwise mutable
  root (two trust/update mechanisms for one concern); shipping all firmware unconditionally
  (still rejected, same evidence below).
- Content measured below is retained as evidence for sizing, now read as "apk package sizes"
  rather than "pack sizes":
  - **Live media**: all `linux-lts` modules (3728 modules; the pruned set kept by the current
    `modules.list` is 158 modules / 29 MB), plus firmware for the supported families (D03.13), plus
    `wireless-regdb`. Alpine firmware files are already `.zst` (kernel `FW_LOADER_COMPRESS_ZSTD=y`), so
    squashfs adds little on them.
  - **Installed system**: modules (small, kept whole) and only the firmware this machine used.
- Measured firmware sizes (`tar -tvzf` of the Alpine 3.25 apks, 2026-12-24, compressed files): intel 132.4 MiB
  (of which `intel/iwlwifi` 102.6 MiB in 211 files, `ibt-*` Bluetooth about 15 MiB, vsc 4.3, ipu 4.1, ish 2.1),
  mediatek 37.0, ath12k 15.9, rtw89 6.8. One Intel Wi-Fi 7 chip needs one `iwlwifi-<cfg>-NN.ucode.zst`
  (about 0.7 MB) plus `.pnvm`: for Arrow Lake candidates the packages carry `iwlwifi-bz-b0-fm-c0-*`
  (13 API versions) and `iwlwifi-gl-c0-fm-c0-*` (about 15). So 130 MiB of Intel firmware shrinks
  to a few MB per machine.
- Selection algorithm run by the installer (`os-hwfw`), union of:
  1. **Opened firmware**: `os-fwtrace` (live only, started in sysinit before `udev-trigger`) runs
     `inotifywait -m -r -e open /lib/firmware` (inotify-tools 55 KiB; `INOTIFY_USER=y`) and logs
     the paths opened, including unsuccessful API-version probes. An open is a request, not by
     itself proof of a successful load. T03.7 (2026-12-28): in a QEMU/TCG linux-lts 7.3.11-r0
     initramfs, kernel requests did raise IN_OPEN, including compressed firmware
     (`e100/d101s_ucode.bin.zst` for i82559er, `e100/d102e_ucode.bin.zst` for i82551;
     cfg80211 opened regulatory.db and its signature). See
     [the review evidence and reproduction](../notes/firmware-trace.md). Not verified on
     squashfs, iwlwifi or physical hardware. Keep (2) plus dmesg lines as the fallback
     for an inconclusive trace; the implemented T11.20 package picker uses modaliases
     and driver firmware names independently of this proposed watcher.
  2. **Modalias match**: for every device present, `modinfo -F firmware <bound module>` intersected with
     files in the pack, restricted to the same family prefix as an opened file when one exists
     (so `iwlwifi-bz-b0-fm-c0-*` is kept in full, other `iwlwifi-*` cfgs are not). This covers firmware
     requested late (Bluetooth `ibt-*` at first power-on, GPU, audio DSP).
  3. **Always**: `regulatory.db` and `.p7s`, CPU microcode (early initrd, area 2).
- The probe step of the installer powers on Wi-Fi, Bluetooth and the GPU, plays a short audio
  stream to the DSP, and then freezes the list, shown to the user for approval (`rang hw report`).
- Later hardware (new dongle, eGPU): `rang hw add-firmware <module|device>` downloads from the
  Alpine firmware apk and stores under `/var/lib/PRODUCT_ID/firmware` (superseded path, was
  `/data/state/firmware`), mounted at `/lib/firmware/updates`,
  which the kernel searches first. Needs network, which is why the Ethernet/tether support below exists.
- Rejected: shipping all firmware on the installed system (several hundred MB, no value);
  `linux-firmware` as a hard dependency of `linux-lts`: measured, installing `linux-lts` without a
  provider pulls every firmware subpackage (spike S3 first build installed `linux-firmware-qed`,
  `-ath10k`, ... until we stopped it); the recipe must install `linux-firmware-none` first.
- Kernel requirements for this area (linux-lts 7.3.11 config checked, spike S4): present as `=y` or `=m`:
  `FW_LOADER_COMPRESS_ZSTD=y`, `CFG80211`, `MAC80211`, `MAC80211_HWSIM`, `IWLWIFI`, `IWLMVM`, `IWLMLD`,
  `RFKILL`, `BT`, `BT_INTEL`, `BT_HCIBTUSB`, `BT_INTEL_PCIE`, `DRM_XE`, `DRM_I915`, `SND_SOC_SOF_PCI`,
  `SND_HDA_INTEL`, `I2C_HID_ACPI`, `HID_MULTITOUCH`, `RTW89`, `MT7925E`, `ATH12K`, `ATH11K_PCI`, `BRCMFMAC`,
  `IGC`, `E1000E`, `R8169`, `USB_RTL8152`, `USB_NET_CDCETHER`, `USB_NET_RNDIS_HOST`, `CRYPTO_USER_API_HASH=y`,
  `CRYPTO_USER_API_SKCIPHER=m`, `KEY_DH_OPERATIONS=y`, `INOTIFY_USER=y`.
  Present as modules, needed in the **installed system's** `mkinitfs` image to unlock and
  mount the root (X21.2; superseded reason, was "before the pack"): `EXT4_FS=m`, `VFAT_FS=m`,
  `DM_CRYPT=m`, `BLK_DEV_DM=m`, storage and USB host drivers. `SQUASHFS=m` and
  `BLK_DEV_LOOP=m` stay needed only by the live medium (X21.1), which may still mount a
  squashfs-based image; area 2 must carry the installed system's subset in the UKI
  initrd (list in Interfaces). Minimum kernel for Arrow Lake: the linux-lts line, 7.3.x, satisfies it.

### D03.13 Hardware support policy
| Tier | Meaning | Families |
|---|---|---|
| 1 reference | tested on real hardware each release | Intel Arrow Lake laptop, Intel Wi-Fi 7 (iwlwifi `bz`/`gl`, `iwlmld`), Intel Bluetooth (`btintel`, `btintel_pcie`), Xe graphics, SOF audio (`sof-firmware` is 54 MiB; installed set is the DSP file for this machine) |
| 2 supported | module present in `linux-lts` and firmware in an installed `linux-firmware-<vendor>` package (superseded: was "the live pack"), CI checks the files exist; fixed on report | Intel AX200/AX210/AX211 and BE200, Realtek rtw88/rtw89, MediaTek mt7921/mt7922/mt7925, Qualcomm ath10k/ath11k/ath12k; Ethernet e1000e, igc, r8169, r8152 USB, cdc_ether/rndis/ipheth/cdc_ncm (USB tethering); NVMe/AHCI/USB storage; AMD and Intel GPUs (mesa) |
| 3 best effort | works if the module and firmware exist, no promise | Broadcom `brcmfmac`, `rtl8xxxu` USB, NVIDIA through nouveau/nova |
| not supported | | Broadcom `wl`/`b43`, out-of-tree Wi-Fi drivers, NVIDIA proprietary |
- The exact Wi-Fi chip of the reference laptop is not known here (Arrow Lake ships BE200, BE201 or
  AX211 depending on the SKU, an estimate); `rang hw report` (T03.8) on the real machine fixes the
  tier-1 firmware list and a T-task re-measures.
- USB tethering and wired Ethernet are tier 2 on purpose: they are the way in when Wi-Fi firmware is
  missing on a new machine.

### D03.15 The keyboard layout (F95)
- Decision. The installer asks for the layout on its first screen, before any secret is typed; Enter alone keeps
  US. `installer keyboard <name>`, `run --keyboard <name>` and `keyboard = "<name>"` in the answers file say the
  same. A name that is not in the table is refused before the disk is touched. The layout is in force from the
  next key on, and a line can be typed to try it. Changing it later in the wizard forgets the secrets typed with
  the old one: they are asked again. The secrets go first, then the layout is changed, then it is recorded, so a
  change that fails halfway never leaves a secret of one layout beside the record of another.
- On a text console a layout that cannot be loaded is refused, and the console is given the one it had. If that
  fails too, which layout it has is "not known", and it is said. Enter does not leave the first screen while the
  console has another layout than the one named there, or one that is not known (`installer keyboard-ready`). On
  any other terminal it is taken for the installed system, and said that the screen could not be given it.
- One place says it: the one file `/etc/keymap/<name>.bmap.gz`; none means US. `mkinitfs` copies it into the
  boot image (D02.10), the service `loadkmap` loads it on the consoles, and `/etc/profile.d/keyboard.sh` exports
  `XKB_DEFAULT_LAYOUT` and `XKB_DEFAULT_VARIANT` for sway. An install without a layout writes none of this.
- One table, `/usr/share/PRODUCT_ID/keyboard/layouts`, has the two names of each layout, the console's and xkb's.
  `test/keyboard-table.sh` checks that both exist, that all of ASCII is typed with the same keys on both sides,
  and that what is offered can type it at all: layouts that cannot (Russian, Greek, ...) are not offered, for a
  passphrase or a command could not be typed.
- Signs on dead keys (`^`, `` ` ``, `~` on some layouts) take the key and then Space, on the console as in sway.
- The recovery key has letters and digits only, no separators, and all of them are on every layout offered
  without a dead key. On Lithuanian the digits 2 to 9 need AltGr.
- Terminals that are not the console (a serial line, tmux, a terminal of sway, ssh) keep the layout of the
  machine or program in front of them. The installer sets the layout all the same, for the console and the
  installed system, and says so in a NOTE.
- The live medium stays US until the installer's first screen; T04.11 (a file on the ESP) is another matter.
- After the installation: `/usr/libexec/os/keyboard set <name>`, as root (`doas`, D03.4); it makes the boot image again. No
  `rang` verb yet. The previous kernel's image keeps the layout it was made with.
  Then it looks into the image the system starts from: `boot-image` can fail after the image was replaced, and end
  well without having made one. Unless the image has the layout and `boot-image` ended well, it ends with status 1
  and names both layouts the passphrase may be asked with, and the command to type again. Looking in was chosen
  over comparing the image before and after: an image made again can be the same, and a changed one says nothing
  about its layout.
- Rejected: `setup-keymap` (asks on the terminal, one of two names, nothing for sway); a second file with the
  xkb name (two places that can disagree); all 200 maps of the package on the disk.

### D03.14 `rang` and `ao` dispatcher skeleton (00-conflicts C14)
- Decision. Every verb of `rang` (`status`, `doctor`, `hw`, `priv`, `backup`, `usb`, `agent`, `channel`, ...)
  and of `ao` (`add`, `try`, `rm`, `--deb`, `--app`, `--mise`, `search`, `list`, `info`, ...) is spread across
  areas 02-09 and 11 (00-conflicts C14), but no task shipped the two binaries themselves: the dispatcher,
  not a verb's logic, is owned here (area 3, the base-system area, since both are system commands with no
  single owning feature area). It is a thin static Rust (or shell, if that proves lighter) binary: a static
  subcommand table (name -> one-line summary -> handler), `--json` on every subcommand (machine-readable
  output or `{}` for a stub), `--help` at most 25 lines total (`rang --help` / `ao --help`; its form is
  in the amendment below), one man page per binary generated from the same table (`docs/man/rang.1`,
  `docs/man/ao.1`), and closed exit codes: `0` ok,
  `1` the verb's own failure, `2` unknown subcommand or bad flags, `3` denied (used by `rang priv`, D06.8).
  A verb not yet implemented by its owning task is a stub: parses its own flags, prints `{}` for `--json`,
  exits 0. Every task that adds a `rang` or `ao` verb depends on this one and fills in its row of the table
  (T05.2 and the other verb tasks: T05.1, T05.3, T05.6, T05.7, T05.8, T06.1, T06.2, T06.4, T06.7, T06.8,
  T02.13, T03.4, T03.8, T04.3, T04.5, T08.5, T08.6, T08.7, T09.6, T09.10, T10.9, T11.6, T11.7, T11.9).
  This closes R5: `rang theme`, `rang theme contrast`, `rang ui scale` (T08.6), `rang power profile`,
  `rang power suspend`, `rang brightness` (T03.4), `rang net login`, `rang clip read`/`clip write`,
  `rang win list`/`win act`/`win agent` (T08.5) are every verb named in D03.7, D08.4 and D08.5; each is
  now an owning task's row, each task depends on this skeleton, and each Done-check runs the verb with
  `--json` (below).
- Amendment (2026-12-26, T04.6, T05.12): 0 to 3 mean the same for every verb. A verb may add statuses from 4 on for
  outcomes a script has to tell apart; they belong to that verb and are listed in the man page. `ao`, `rang apply`,
  `rang rollback`: 5, done and recorded, but the boot image is not that of the installed kernel. `rang repair`: 4,
  damage is left; 5, repaired and clean now.
- Amendment (decided 2026-12-25 by the orchestrator, finding F73; the owner may overrule): the form of
  `--help`. The bound stays: at most 25 lines, and no line over 80 columns. A binary whose usage line and
  one line per verb (name and summary) fit in 25 lines prints exactly that, the full form: up to 24 verbs.
  A binary with more verbs prints the compact form: the usage line; then one entry per group, the
  group's name and the names of its verbs in the table's order, wrapped at 78 columns with a hanging
  indent; then one line saying that `<binary> <verb> --help` says what a verb does and that the man page
  (`<binary> --man`) lists them all. Every row of the table names its group: one of at most eight short
  lowercase words taken from the areas of this design, in an order fixed in one place (`GROUPS` in
  `cli/src/lib.rs`: system, software, agent, session, hardware, data, network); a group with no verb in
  a table is not printed. `<binary> <verb> --help` prints the verb's row, `<binary> <verb>: <summary>`,
  for every verb, a stub too, and exits 0; a verb with a longer help of its own prints it below that
  line, unchanged. The man page keeps every verb with its summary. A unit test fails when the compact
  form itself passes 25 lines: the groups must then be rebalanced, not the bound raised.
- Why. Without a shared skeleton, each verb task would invent its own argv parsing, help text and exit
  codes, and `rang --help`/`ao --help` would not exist until whichever verb task happened to touch the
  binary first; one row per verb in one table keeps the help, `<verb> --help` and the man page in step
  as verbs are added over six milestones. Amended with the above (F73): this read "a one-line table
  keeps `--help` under budget", which holds for 24 verbs only (the usage line is the 25th line), and
  this design names more than that for `rang` alone. Past 24 verbs the summaries move to
  `<verb> --help` and the man page, and the help lists every verb's name by area, which is what a reader
  of 25 lines can still take in.
- Rejected: one binary per verb (PATH pollution, no shared `--help`); deferring the skeleton to the first
  verb task (no single place to keep `--help` within 25 lines once a dozen tasks have added to it).

## Interfaces

- To 2 (boot/image): for the installed system (superseded: "pack mount point and ordering",
  D03.12), `mkinitfs`'s module list must carry ext4, vfat, dm_crypt/dm_mod and their crypto,
  nvme, ahci, xhci/usb-storage, i8042/atkbd/hid keyboards (X21.2); the live medium's UKI
  initrd keeps squashfs and loop on top of that same list; `linux-firmware-none` before the
  kernel package either way (D03.12); kernel cmdline carries `os.test=1` on the live/test
  medium (enables serial autologin, F4); `BUILD_DATE` in os-release (D03.6). The regulatory
  domain and keymap are ordinary `/etc` config on the installed system, read by `os-locale`
  after boot (superseded: "come from `machine.conf` on the ESP... before the LUKS prompt",
  X21.3); the live medium still reads `machine.conf` off the ESP as before, applied at
  runtime by this area (D03.5). Area 2 also owns the Secure Boot trigger that rebuilds a
  signed UKI on every kernel upgrade (X21.3) and the systemd-boot ESP entries.
- To 4 (storage): on the installed system there is no `/data/state`/`/data/logs` split to
  hand off (superseded, D03.9): state and logs are simply `/etc` and `/var/log` on the one
  encrypted root; area 4 instead owns `/home` layout, backup and LUKS2 passphrase/recovery
  key handling on that same root (X21.2, ruling 1.28). The live medium keeps its own
  `/data`-on-RAM test-persistence scheme (X21.9, T04.10), unrelated to the installed system.
- To 5 (software/boxes): boxed GUI apps need `XDG_RUNTIME_DIR` (elogind, D03.3), a session bus at
  `$XDG_RUNTIME_DIR/bus` (area 8, D08.3), PipeWire plus `pipewire-pulse` (D03.10),
  `/dev/dri` access through groups `video` and `render` (D03.4), portals (D08.6).
- To 6 (agent): `doas` and `/usr/libexec/os/priv-run` (D03.4); the agent sandbox gets none of
  `SWAYSOCK`, `WAYLAND_DISPLAY`, the session bus or `/dev/dri` unless granted (D08.5).
- To 8 (session): `os-netstate` writes `/run/os/net.state`; battery sysfs; greetd and PAM with elogind.
- To 9 (security): firmware is covered by Alpine's own apk package signatures on the installed
  system (superseded: "covered by the pack hash", D03.12); user-added firmware under
  `/var/lib/PRODUCT_ID/firmware` (superseded path, was `/data/state/firmware`) is still not
  Alpine-signed by construction and stays documented risk R03.4.
- To 10 (quality): T03.1 Wi-Fi test with `mac80211_hwsim`; boot-time budget; `ss -lntu` empty.
- To 11 (distribution): installer steps: network, hostname, timezone, keymap, user, hardware probe (D03.12).

## Risks

- R03.1: iwd or NM fail on a real Intel BE200 (likelihood medium, impact high: no network, no install).
  Mitigation: T03.8 on the reference laptop before v0.4; tethering and Ethernet as the way out.
- R03.2: boot time doubled (1.5 s to 3.1 s) with eudev + dbus + NM (likelihood certain, impact low). Measured by T03.2 (D03.2): the image that carries them takes longer to unpack, the services themselves take little. Held since by a budget for each variant (X8, D10.8).
  Mitigation: zstd for the hardware variants, OpenRC's dependencies in the image, and `test/boot-times.sh`, which holds core-vm to X8 and measures the others in every run of CI.
- R03.3: elogind cannot power off or suspend under OpenRC with busybox init (medium, medium).
  Mitigation: T03.4; fallback acpid.
- R03.4: user-added firmware is unsigned (low, medium). Mitigation: path is root-only, `rang hw add-firmware`
  verifies the Alpine package signature and logs hashes.
- R03.5: kernel-opens may not raise inotify events on every target filesystem (medium, medium).
  T03.7 observed them for compressed e100 firmware and regulatory data on a linux-lts
  initramfs in QEMU/TCG; squashfs, iwlwifi and physical hardware remain unverified.
  Mitigation: modalias and driver-name package mapping (T11.20), supplementary dmesg
  evidence where available, and do not infer a successful load from an open alone.
- R03.6: the desktop meta package is 75+ MB (certain, medium): disk space, download/update
  time on `apk upgrade` (superseded framing: was "desktop pack is 75+ MB xz" under the pack
  mechanism; same weight, now paid as a normal package install). Mitigation: D03.11, T03.6.
- R03.7: `auth-polkit=false` lets any local user change networking (low, low). Single-user device.

## Open questions

- Q03.1: Decided 2026-12-24 (ruling 1.23): (b) probe only when a new Wi-Fi SSID is joined, against a
  static file on the project site, on installed systems; the live image uses (a), a periodic probe,
  so installs behind a portal work.

## Tasks

### T03.11 Collision check of the `rang` command (01a-name.md, mirrors T05.10/T06.12)
Depends: none. Done-check: `apk search -e cmd:rang` in alpine:3.25 prints nothing (true on 2026-12-24);
`zgrep -E '(^|/)s?bin/rang[[:space:]]' Contents-amd64.gz` for Debian trixie prints nothing, or the match
(Debian's `rang` terminal-colour library, flagged in 01a-name.md) is checked for a shipped `/usr/bin/rang`
and the result recorded in 01a-name.md with its resolution. Out of scope: trademark.

### T03.12 core-vm network: udhcpc on eth0 and a user-mode NIC in the test harness (F14, QC4 b)
Depends: T10.2. Done-check: `NET=1 test/run.sh 'ip -4 addr show eth0; wget -qO- https://dl-cdn.alpinelinux.org/alpine/ >/dev/null && echo NET-OK'` prints an address and `NET-OK`;
without `NET=1` the guest has no NIC and still reaches `OS-READY` (unchanged); `NET=1 test/vm start` gives the persistent VM the same network; boot time recorded (narrowed 2026-12-24: the T05.9 checks follow T05.9's own Done-check; done, see tasks.md). Out of scope: NetworkManager and iwd (core-hw, T03.9), Wi-Fi (T03.1).

### T03.1 Wi-Fi test with mac80211_hwsim
Depends: kernel flavour lts in the recipe (area 2), T03.9. Done-check: `test/run.sh` boots core-hw
with `modprobe mac80211_hwsim radios=2`; hostapd on one radio inside a network namespace
(`iw phy phy1 set netns`), iwd/NM on the other; `nmcli -t device` shows `wlan0:wifi:connected` and
`ip -4 addr show wlan0` shows an address (dnsmasq in the namespace). Out of scope: real hardware.
Note from spike S3: running iwd and hostapd in one namespace failed (iwd takes all phys).
As built: `test/wifi.sh`, with an access point of both kinds and what D03.5 says of T03.1. hostapd, dnsmasq
and iw are pinned in `test/wifi.lock` and reach the guest on a second disk, with the modules the
image does not have, from the package of its own kernel: mac80211_hwsim, mac80211, libarc4, ccm and gcm. T02.17
does not change that: it puts the wireless drivers into a pack of their own, not into the image. It covers T10.5 too.

### T03.2 Boot time budget
Depends: T03.9. Done-check: 3 boots of each variant, median `OS-READY` time recorded per variant with and
without `udev-settle` and with the udev/NM split (X8: core-vm gate <= 2.0 s; core-hw <= 1.7 s and desktop <= 2.6 s, from this measurement by the rule of D10.8). Out of scope: other services.

### T03.3 No listening sockets
Depends: T03.9. Done-check: `test/run.sh 'ss -lntu | tail -n +2 | wc -l'` prints 0 (or only NM's DHCP client port, listed).

### T03.4 elogind, doas, power
Depends: T03.9, T03.10 (dispatcher skeleton). Done-check: `loginctl list-sessions` shows the greetd session with `XDG_RUNTIME_DIR` set;
`loginctl poweroff` in QEMU ends the VM; non-tty `doas -n true` fails, tty `doas true` with `persist` does not prompt twice in one tty;
`rang power profile saver --json`, `rang power suspend --json` and `rang brightness --json` each exit 0 with the documented fields
(`test/run.sh` where possible).
Out of scope: suspend on real hardware.

### T03.5 Time
Depends: T03.9. Done-check: with RTC set to 2000-01-01, boot gives a date at or after `BUILD_DATE`;
`chronyc tracking` shows a source when online.

### T03.6 Desktop package set size (was "Desktop pack size", superseded mechanism, D03.11/D03.12)
Depends: T01.3 (the live-medium variant switch; the pack container itself, X2, is retired for the
installed system). Done-check: `apk add --simulate` and `apk info -s` of the `${PRODUCT_ID}-desktop`
meta package's closure, with and without llvmpipe/radeonsi; installed-size delta recorded in this file
(D03.11) as disk space, not xz pack size.

### T03.7 Firmware trace spike
Depends: T03.9. Done-check: on the lts image with a real iwlwifi device (or a driver that calls
`request_firmware`), `inotifywait -m -e open /lib/firmware` lists the loaded `.ucode.zst`; else document the
fallback. Out of scope: installer integration.

### T03.8 Reference-laptop report
Depends: a live image. Done-check: `rang hw report` output on the Arrow Lake laptop attached to the issue;
Wi-Fi and Bluetooth reach `connected`; the firmware list is under 15 MB.

### T03.9 core-hw/desktop service overlay
Depends: area 2 recipe format. Done-check: `./build.sh all` with the packages and services of D03.1 produces
an image where `rc-status -a` lists the table's services as started and `nmcli -t device` shows
`eth0:ethernet:connected`. One repository, one branch.

### T03.10 `rang` and `ao` dispatcher skeleton (D03.14, 00-conflicts C14)
Depends: T01.6 (the CLI names and `recipe.conf` are settled first). Done-check: `rang --help` and
`ao --help` each print at most 25 lines and exit 0; `rang nosuchcmd` exits 2 with a one-line error naming the unknown
subcommand, and `ao --nosuchflag` exits 2 (a bare `ao <word>` is the package shorthand of X16); every subcommand in the dispatch table runs as a stub
that exits 0 and prints `{}` for `--json` when its owning task has not landed yet; `man -l docs/man/rang.1`
and `man -l docs/man/ao.1` render; exit codes 0/1/2/3 are documented and match D03.14. Out of scope: the
logic of any individual verb (owned by the tasks listed in D03.14); a GUI.

## Spikes (commands and results)

- **S1 sizes**: docker `alpine:3.25`, `apk add --root R --initdb --no-scripts ...`, then
  `find . | cpio -H newc | xz -9e --check=crc32`. Base (11 packages of recipe.conf): raw 13,600 KB,
  xz 3,922,752 B. Results (raw KB / xz bytes): NM+wifi+cli+iwd+iproute2+dbus without eudev 44,528 / 13,492,016;
  with eudev+openrc scripts+dbus-openrc 45,760 / 13,791,128 (delta +9.87 MB xz); iproute2 alone 16,300 / 4,778,492;
  sway set 306,648 / 78,699,156; mesa 260,036 / 63,051,028; audio 47,060 / 12,529,256; bluez 24,600 / 7,224,120;
  elogind(+polkit) 27,476 / 7,636,124; doas 13,648 / 3,930,848; sudo 15,416 / 4,448,484; chrony 14,116 / 4,081,856;
  acpid 13,728 / 3,941,652; greetd+tuigreet 17,696 / 5,086,276; chromium 905,708 / 263,239,196. The full desktop
  set as one run failed twice on transient mirror errors (`Refusing to use untrusted repository indexes`);
  the parts above are the evidence.
- **S2 Ethernet DHCP**: scratch copy of the repo, `PACKAGES += dbus eudev networkmanager(+wifi,cli,openrc) iwd iproute2 kmod`,
  services udev, udev-trigger, udev-settle, dbus, networkmanager, iwd; `qemu -netdev user`. `./build.sh all`
  gave a 30.6 MB UKI (was 20.6), initrd 16.9 MB. `test/run.sh`: `nmcli -t device` ->
  `eth0:ethernet:connected:Wired connection 1`; `ip -4 addr` -> `inet 10.0.2.15/24 ... dynamic`;
  `ip route` default via 10.0.2.2; `/etc/resolv.conf` `nameserver 10.0.2.3` generated by NM;
  `free -m` used 89 MB; boot to `OS-READY` 3.1 s (3 runs) vs 1.5 s baseline. PASS.
  S2b: non-root `nmcli` was "Not authorized" until `[main] auth-polkit=false`, then `Connection successfully activated`.
- **S3 Wi-Fi hwsim**: linux-virt has no cfg80211 (`grep -c wireless modules.builtin` 0, no module): not usable.
  linux-lts 7.3.11 has `mac80211_hwsim`, `cfg80211`, `mac80211`. Built an lts variant (`modules.list` + crypto, `hostapd iw`):
  initrd 19.8 MB, 158 modules kept. `modprobe mac80211_hwsim radios=2` gave wlan0, wlan1; hostapd brought wlan0 up as AP.
  NM+iwd association FAILED (iwd restarts took both phys, "No default interface for wiphy"; three
  attempts, budget spent). Recorded as T03.1 with a netns design. Verified there: the cause was the
  arrangement of the spike, not the product.
- **S4 kernel config**: `tar -xzf linux-lts-7.3.11-r0.apk boot/config-7.3.11-0-lts` and grep (values in D03.12).
- **S5 firmware lists**: `apk fetch` of linux-firmware-intel/-mediatek/-rtw89/-ath12k, `tar -tvzf`: numbers in D03.12.
- **S6 facts**: `apk info -s/-R` for installed sizes and dependencies (cited per decision).
