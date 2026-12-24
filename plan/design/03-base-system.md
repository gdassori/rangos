# 3. Base system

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
- D1: busybox init + OpenRC, root in RAM (no switch_root): `/etc`, `/var` are tmpfs, only `/data`
  persists. This drives D03.9 (state) and D03.8 (logs).
- Orchestrator proposal: packs (modules + firmware, mounted at boot), generalised into packs by X2. Evaluated in D03.12.

## Decisions

### D03.1 Runlevels and service set per variant
- Decision: keep Alpine's OpenRC runlevels (`sysinit`, `boot`, `default`, `shutdown`), add none.
  `PRODUCT_ID`-specific services are prefixed `os-` and live in the overlay.

| Runlevel | core-vm | core-hw | desktop |
|---|---|---|---|
| sysinit | devfs, dmesg, mdev (QC4 b, ruling 1.23) | devfs, dmesg, udev, udev-trigger, `os-fwtrace` (live only) | as core-hw |
| boot | modules, hostname, bootmisc, seedrng, sysctl, `os-data` (area 4), `os-state` | same | same |
| default | udhcpc on eth0, chronyd, syslog, `os-netstate`, os-ready (QC4 b) | dbus, networkmanager, chronyd, syslog, elogind, greetd, `os-netstate`, os-ready | as core-hw + bluetooth, tz/regdom applied by `os-locale` |
| user session (not OpenRC) | tmux | tmux | sway, pipewire, wireplumber, pipewire-pulse, mako, dbus session |

- `hwdrivers`, `udev-settle` and `acpid` are not enabled (D03.2, D03.7); `mdev` runs on core-vm only.
- iwd is started by its own init script (`iwd` in `default`); on core-vm it exits because linux-virt
  has no cfg80211 (measured, spike S2: `iwd [stopped]`, harmless, disabled on core-vm).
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
  NetworkManager), 3 boots all 3.1 s, core-vm, KVM, q35 (spike S2). The split between udev and NM
  is not measured; T03.2 measures it and removes `udev-settle` if it dominates.
- X10 / QC4 (b), decided 2026-12-24 (ruling 1.23): eudev and elogind in core-hw and desktop; `core-vm` keeps the minimal stack (mdev, udhcpc) to hold the 2.0 s boot gate (X8); CI faithfulness comes from the core-hw tests, not from running the full stack in the fast CI variant. T03.2 measures where eudev+dbus+NM spend their 1.6 s on core-hw and desktop.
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
- Verified: elogind starts and provides sessions is NOT yet verified here; T03.4.

### D03.4 Users and privilege: doas
- Decision: `DEFAULT_USER` (recipe) is created by the installer: uid 1000, shell `/bin/sh`
  (login shell chosen by area 8), password required, groups `wheel audio video render netdev`.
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
- Verified: not yet. T03.4 checks per-tty `persist` behaviour on Alpine doas 6.8.2.

### D03.5 Networking: NetworkManager + iwd, iproute2
- Packages: networkmanager, networkmanager-wifi, networkmanager-cli, networkmanager-tui (nmtui,
  648 KiB), networkmanager-openrc, iwd, iwd-openrc, iproute2 (full `ip`, `ss`), dbus, wireless-regdb,
  rfkill (busybox applet; util-linux not needed).
- `/etc/NetworkManager/conf.d/10-os.conf`: `[main] plugins=keyfile, auth-polkit=false,
  dhcp=internal, hostname-mode=none` and `[device] wifi.backend=iwd`.
- Access control: without polkit a non-root `nmcli` is refused ("Not authorized to control
  networking"); with `auth-polkit=false` it works (spike S2b, user `u1`). Any local user may
  change networking: acceptable on a single-user laptop; documented.
- Ethernet: NM auto-creates "Wired connection 1" with DHCP. Spike S2: `nmcli -t device` shows
  `eth0:ethernet:connected`, `ip -4 addr` shows `10.0.2.15/24`, default route and DNS from NM.
- Wi-Fi in the live image: `nmcli device wifi connect`, `nmtui`, and the installer's first screen
  (area 11) which drives `nmcli`. A view (area 7) can wrap the same commands. iwd keeps its
  state in `/var/lib/iwd`; NM in `/etc/NetworkManager/system-connections`. Both are RAM-only in
  live; the installer copies them to the target's `/data/state` so the user types the passphrase once.
- Regulatory domain: `wireless-regdb` (15 KiB) is always in the pack. The country code is **not**
  on the kernel cmdline (R1: per-machine values cannot be baked into a signed PE without
  invalidating the signature, and the installer never re-signs a release UKI). Instead it is a
  value in `machine.conf` on the ESP (D04.5, T04.11), validated against ISO 3166 alpha-2 and
  applied at runtime by `iw reg set <CC>` (or a generated `/etc/modprobe.d/cfg80211.conf` option,
  whichever `rang hw` picks) once userspace is up; live media use the shipped default (or the
  installer's live-session choice, held in RAM, never written back to a signed image).
- DNS and `/etc/resolv.conf`: owned by NetworkManager (`dns=default`, it writes the file; spike S2
  shows `# Generated by NetworkManager`). No local resolver in v1. VPN split DNS is out of scope.
- Hostname: static. Live: `HOSTNAME` from the recipe. Installed: asked by the installer
  (default `PRODUCT_ID`), kept in `/data/state/hostname`, `hostname-mode=none` so DHCP never renames.
- Captive portals: NM connectivity check (`[connectivity] uri=...`). State `portal` is shown in
  the status line (area 8). `rang net login` opens the portal page: Chromium on desktop, `links`
  (1.4 MiB, text mode) on TTY. Whether the periodic probe is on by default is Q03.1.
- No listening sockets by default: no sshd, no mDNS, no firewall daemon in v1. Rule checked by
  `ss -lntu` in the quality area (T03.3).
- Why: NM + iwd is the user's ruling; measured cost (spike S1): +9.87 MB xz in the initrd for NM,
  wifi, cli, iwd, iproute2, eudev, dbus (raw +32.2 MB); built image initrd 16.9 MB vs 7.0 MB.
- Rejected: connman (ruling); wpa_supplicant backend (+11 MB raw, second Wi-Fi stack); systemd-resolved.
- Wi-Fi association is NOT yet verified: spike S3 reached hostapd up on hwsim but iwd/NM did not
  associate (D03.12, T03.1).

### D03.6 Time
- Decision: chrony (300 KiB; root delta +0.16 MB xz) with `makestep 1 3`, `rtcsync`, `pool pool.ntp.org iburst`.
  Hardware clock is UTC. `hwclock` runs at boot and shutdown.
- Floor: if the RTC is older than the image build time (`BUILD_DATE` in os-release, area 2), the clock
  is set to the build time first, so TLS and `apk` work on a machine with a dead RTC battery.
- Timezone: asked by the installer, stored as `/data/state/localtime` (symlink target into `tzdata`,
  441 KiB). Live default UTC.
- Why chrony over busybox ntpd: steps and slews, tracks RTC drift, NTS available later
  (`chrony-nts`, +33 KiB). Busybox ntpd has no `makestep` equivalent in a daemon and no RTC support.
- Rejected: systemd-timesyncd (n/a); ntpd busybox (above).
- Evidence: sizes from `apk info -s` and the xz size job; behaviour NOT verified (T03.5).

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
  is 2000 px wide or more, else `ter-v16n`. Keymap chosen at install, applied to console and sway.
- Why no acpid: elogind reads the power button and lid as input events, so acpid has nothing left
  to do; `acpid` is 86 KiB but a second owner of the same events. If T03.4 shows elogind cannot
  power off cleanly under OpenRC, acpid is the fallback (core-vm only needs the QEMU power button).
- Rejected: tlp, power-profiles-daemon (dependencies above); `s2idle` forced off (no evidence).

### D03.8 Logs
- Decision: busybox `syslogd` + `klogd` (Alpine `syslog` service). Live: circular buffer in RAM
  (`syslogd -C256`, read with `logread`). Installed: `/var/log` is a bind mount of `/data/logs`
  (after `os-state`), `syslogd -s 2048 -b 8` (2 MiB x 8 rotations, 18 MiB cap), plus
  `dmesg` saved at boot to `/data/logs/boot/<n>.dmesg`, keep 10. OpenRC `rc_logger=YES` writes `/var/log/rc.log`.
- No persistent log before `/data` is unlocked: the early boot log stays in the ring buffer and
  is flushed into `/data/logs` right after `os-data`.
- pstore is not used: `CONFIG_EFI_PSTORE` is unset and `PSTORE_RAM=m` needs reserved memory
  (linux-lts config, spike S4).
- Rejected: rsyslog/syslog-ng (size, no need), journald (n/a), logging directly to the ESP.
- `rang logs` (area 7 can wrap it) = `logread` live, `cat /data/logs/messages*` installed.

### D03.9 Persistent system state on a RAM root
- Decision: a declarative list `/usr/share/PRODUCT_ID/state.list` of paths, bind-mounted by `os-state`
  from `/data/state/<path>` over the RAM root, before NetworkManager starts. v1 list:
  `/etc/NetworkManager/system-connections`, `/var/lib/NetworkManager`, `/var/lib/iwd`,
  `/var/lib/bluetooth`, `/etc/machine-id`, `/etc/hostname`, `/etc/localtime`, `/etc/ssh` (host keys, if installed),
  `/etc/doas.conf` overrides in `/etc/doas.d`, `/var/lib/chrony`, `/var/log`.
- Live (no `/data`): nothing is bound; the installer copies the same list to the target.
- Interface to 4: `/data/state` is owned by this area's list; 4 decides the dataset/permissions and
  the LUKS ordering (`os-data` before `os-state`).
- Why: a RAM root with a few bind mounts is simpler and safer than an overlay of /etc; the agent
  changes system config by editing the recipe (D5), not by editing the live /etc.
- Rejected: overlayfs on `/etc` (hidden drift vs the recipe); persisting all of `/etc`.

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
- Consequence (decided by X2): the desktop userland (sway, mesa, pipewire, bluez, fonts) lives in the `desktop` pack, a dm-verity squashfs on the ESP read from disk, not in the RAM root. Core-hw stays near the core-vm
  size plus NM (about 17 MB xz initrd).
- Not measured: mesa size with only the Intel drivers; Alpine ships one mesa-dri-gallium. T03.6 measures
  whether `mesa-dri-gallium` without llvmpipe/radeon can be split by the recipe (package set is a recipe knob).

### D03.12 Hardware packs: contents and firmware selection
- Decision: the `mod` and `fw-*` packs are read-only squashfs images mounted on `/lib/modules/<kver>` and
  `/lib/firmware` before `sysinit` (mount owned by area 2). Content:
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
     every path the kernel opens, including failed API-version probes. This is exact for what loaded
     during the live session. NOT yet verified that kernel-initiated opens raise inotify events on
     squashfs: spike T03.7 decides; the fallback is (2) plus dmesg lines.
  2. **Modalias match**: for every device present, `modinfo -F firmware <bound module>` intersected with
     files in the pack, restricted to the same family prefix as an opened file when one exists
     (so `iwlwifi-bz-b0-fm-c0-*` is kept in full, other `iwlwifi-*` cfgs are not). This covers firmware
     requested late (Bluetooth `ibt-*` at first power-on, GPU, audio DSP).
  3. **Always**: `regulatory.db` and `.p7s`, CPU microcode (early initrd, area 2).
- The probe step of the installer powers on Wi-Fi, Bluetooth and the GPU, plays a short audio
  stream to the DSP, and then freezes the list, shown to the user for approval (`rang hw report`).
- Later hardware (new dongle, eGPU): `rang hw add-firmware <module|device>` downloads from the
  Alpine firmware apk and stores under `/data/state/firmware`, mounted at `/lib/firmware/updates`,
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
  Present as modules but needed before the pack: `SQUASHFS=m`, `BLK_DEV_LOOP=m`, `EXT4_FS=m`, `VFAT_FS=m`,
  `DM_CRYPT=m`, `BLK_DEV_DM=m`, storage and USB host drivers: area 2 must carry them in the UKI
  initrd (list in Interfaces). Minimum kernel for Arrow Lake: the linux-lts line, 7.3.x, satisfies it.

### D03.13 Hardware support policy
| Tier | Meaning | Families |
|---|---|---|
| 1 reference | tested on real hardware each release | Intel Arrow Lake laptop, Intel Wi-Fi 7 (iwlwifi `bz`/`gl`, `iwlmld`), Intel Bluetooth (`btintel`, `btintel_pcie`), Xe graphics, SOF audio (`sof-firmware` is 54 MiB; installed set is the DSP file for this machine) |
| 2 supported | module and firmware present in the live pack, CI checks the files exist; fixed on report | Intel AX200/AX210/AX211 and BE200, Realtek rtw88/rtw89, MediaTek mt7921/mt7922/mt7925, Qualcomm ath10k/ath11k/ath12k; Ethernet e1000e, igc, r8169, r8152 USB, cdc_ether/rndis/ipheth/cdc_ncm (USB tethering); NVMe/AHCI/USB storage; AMD and Intel GPUs (mesa) |
| 3 best effort | works if the module and firmware exist, no promise | Broadcom `brcmfmac`, `rtl8xxxu` USB, NVIDIA through nouveau/nova |
| not supported | | Broadcom `wl`/`b43`, out-of-tree Wi-Fi drivers, NVIDIA proprietary |
- The exact Wi-Fi chip of the reference laptop is not known here (Arrow Lake ships BE200, BE201 or
  AX211 depending on the SKU, an estimate); `rang hw report` (T03.8) on the real machine fixes the
  tier-1 firmware list and a T-task re-measures.
- USB tethering and wired Ethernet are tier 2 on purpose: they are the way in when Wi-Fi firmware is
  missing on a new machine.

### D03.14 `rang` and `ao` dispatcher skeleton (00-conflicts C14)
- Decision. Every verb of `rang` (`status`, `doctor`, `hw`, `priv`, `backup`, `usb`, `agent`, `channel`, ...)
  and of `ao` (`add`, `try`, `rm`, `--deb`, `--app`, `--mise`, `search`, `list`, `info`, ...) is spread across
  areas 02-09 and 11 (00-conflicts C14), but no task shipped the two binaries themselves: the dispatcher,
  not a verb's logic, is owned here (area 3, the base-system area, since both are system commands with no
  single owning feature area). It is a thin static Rust (or shell, if that proves lighter) binary: a static
  subcommand table (name -> one-line summary -> handler), `--json` on every subcommand (machine-readable
  output or `{}` for a stub), `--help` at most 25 lines total (`rang --help` / `ao --help`), one man page per
  binary generated from the same table (`docs/man/rang.1`, `docs/man/ao.1`), and closed exit codes: `0` ok,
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
- Why. Without a shared skeleton, each verb task would invent its own argv parsing, help text and exit
  codes, and `rang --help`/`ao --help` would not exist until whichever verb task happened to touch the
  binary first; a one-line table keeps `--help` under budget as verbs are added over six milestones.
- Rejected: one binary per verb (PATH pollution, no shared `--help`); deferring the skeleton to the first
  verb task (no single place to keep `--help` within 25 lines once a dozen tasks have added to it).

## Interfaces

- To 2 (boot/image): pack mount point and ordering (D03.12); UKI initrd must carry: squashfs, loop,
  ext4, vfat, dm_crypt/dm_mod and their crypto, nvme, ahci, xhci/usb-storage, i8042/atkbd/hid keyboards;
  `linux-firmware-none` before the kernel package (D03.12); kernel cmdline carries
  `os.test=1` (enables serial autologin, F4); `BUILD_DATE` in os-release (D03.6). The regulatory domain and
  keymap are **not** on the cmdline (R1): they come from `machine.conf` on the ESP, read by init before
  the LUKS prompt (D04.5, T04.11) and applied at runtime by this area (D03.5).
- To 4 (storage): `/data/state` and `/data/logs` trees; order `os-data` then `os-state` (D03.9).
- To 5 (software/boxes): boxed GUI apps need `XDG_RUNTIME_DIR` (elogind, D03.3), a session bus at
  `$XDG_RUNTIME_DIR/bus` (area 8, D08.3), PipeWire plus `pipewire-pulse` (D03.10),
  `/dev/dri` access through groups `video` and `render` (D03.4), portals (D08.6).
- To 6 (agent): `doas` and `/usr/libexec/os/priv-run` (D03.4); the agent sandbox gets none of
  `SWAYSOCK`, `WAYLAND_DISPLAY`, the session bus or `/dev/dri` unless granted (D08.5).
- To 8 (session): `os-netstate` writes `/run/os/net.state`; battery sysfs; greetd and PAM with elogind.
- To 9 (security): firmware in the pack is covered by the pack hash; user-added firmware under
  `/data/state/firmware` is not signed (documented risk R03.4).
- To 10 (quality): T03.1 Wi-Fi test with `mac80211_hwsim`; boot-time budget; `ss -lntu` empty.
- To 11 (distribution): installer steps: network, hostname, timezone, keymap, user, hardware probe (D03.12).

## Risks

- R03.1: iwd or NM fail on a real Intel BE200 (likelihood medium, impact high: no network, no install).
  Mitigation: T03.8 on the reference laptop before v0.4; tethering and Ethernet as the way out.
- R03.2: boot time doubled (1.5 s to 3.1 s) by eudev + dbus + NM (likelihood certain, impact low). X8: core-vm stays <= 2.0 s; core-hw and desktop budgets are set after T03.2.
  Mitigation: T03.2 measures and trims `udev-settle`.
- R03.3: elogind cannot power off or suspend under OpenRC with busybox init (medium, medium).
  Mitigation: T03.4; fallback acpid.
- R03.4: user-added firmware is unsigned (low, medium). Mitigation: path is root-only, `rang hw add-firmware`
  verifies the Alpine package signature and logs hashes.
- R03.5: kernel-opens do not raise inotify events (medium, medium). Mitigation: modalias fallback, T03.7.
- R03.6: desktop pack is 75+ MB xz (certain, medium): size, update time. Mitigation: D03.11, T03.6.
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
without `NET=1` the guest has no NIC and still reaches `OS-READY` (unchanged); the T05.9 checks run in QEMU with `NET=1`
(`ao --app jq`, `os-app jq --version`, a second boot without reinstall); boot time recorded. Out of scope: NetworkManager and iwd (core-hw, T03.9), Wi-Fi (T03.1).

### T03.1 Wi-Fi test with mac80211_hwsim
Depends: kernel flavour lts in the recipe (area 2), T03.9. Done-check: `test/run.sh` boots core-hw
with `modprobe mac80211_hwsim radios=2`; hostapd on one radio inside a network namespace
(`iw phy phy1 set netns`), iwd/NM on the other; `nmcli -t device` shows `wlan0:wifi:connected` and
`ip -4 addr show wlan0` shows an address (dnsmasq in the namespace). Out of scope: real hardware.
Note from spike S3: running iwd and hostapd in one namespace failed (iwd takes all phys).

### T03.2 Boot time budget
Depends: T03.9. Done-check: 3 boots of each variant, median `OS-READY` time recorded per variant with and
without `udev-settle` and with the udev/NM split (X8: core-vm gate <= 2.0 s; core-hw and desktop get their budget from this measurement). Out of scope: other services.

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

### T03.6 Desktop pack size
Depends: T02.4 (the pack container is decided, X2). Done-check: `du` and xz size of the desktop set, with and without
llvmpipe/radeonsi; record the table in this file.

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
  attempts, budget spent). Recorded as T03.1 with a netns design. Not verified.
- **S4 kernel config**: `tar -xzf linux-lts-7.3.11-r0.apk boot/config-7.3.11-0-lts` and grep (values in D03.12).
- **S5 firmware lists**: `apk fetch` of linux-firmware-intel/-mediatek/-rtw89/-ath12k, `tar -tvzf`: numbers in D03.12.
- **S6 facts**: `apk info -s/-R` for installed sizes and dependencies (cited per decision).
