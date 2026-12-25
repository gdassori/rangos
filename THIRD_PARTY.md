# Third-party components

Rang OS's own code is licensed under Apache-2.0 (see [`LICENSE`](LICENSE) and
[`NOTICE`](NOTICE)). This file lists what is not ours: the software an image built from this
repository contains, the software the installer puts on a disk, and the tools the build and the
tests use. Each component keeps its own licence; none of them is covered by `LICENSE`.

The tables are generated. Refresh them after any change to `recipe.conf`, `recipe.lock`, the
`apk add` lines of `build.sh` or `test/Dockerfile`, `BASE_PACKAGES` in
`overlay/usr/sbin/installer`, or a `Cargo.lock`:

```sh
scripts/third-party           # rewrites the tables below in place
scripts/third-party --check   # writes nothing, exits 1 if a table is stale
```

The script reads licence, upstream URL and source package of every Alpine package from the
package index of the mirror and branch pinned in `recipe.conf`, so it needs network access to
that mirror; licences are shown as Alpine declares them. It needs `cargo` only once a
`Cargo.lock` names a crate from outside this repository. Edit the prose here by hand; never edit
between a `generated:` marker pair.

## In the live image

### Alpine Linux packages

`./build.sh rootfs` installs exactly the packages pinned in `recipe.lock` (name, version,
sha256), unmodified, from [Alpine Linux](https://alpinelinux.org/). The build then removes
manual pages, documentation and headers, and keeps only the kernel modules allowed by
`recipe/modules.list`. The `aports` column is the directory of the package's build recipe in
Alpine's package tree, https://gitlab.alpinelinux.org/alpine/aports, which names the upstream
source archive and Alpine's patches.

<!-- generated:alpine-image -->
| Package | Version | Licence | aports | Upstream |
|---|---|---|---|---|
| `alpine-baselayout` | 3.8.0-r0 | GPL-2.0-only | main/alpine-baselayout | https://gitlab.alpinelinux.org/alpine/aports/-/tree/master/main/alpine-baselayout |
| `alpine-baselayout-data` | 3.8.0-r0 | GPL-2.0-only | main/alpine-baselayout | https://gitlab.alpinelinux.org/alpine/aports/-/tree/master/main/alpine-baselayout |
| `alpine-conf` | 3.23.0-r0 | MIT | main/alpine-conf | https://gitlab.alpinelinux.org/alpine/alpine-conf |
| `alpine-keys` | 2.6-r0 | MIT | main/alpine-keys | https://alpinelinux.org |
| `apk-tools` | 3.0.15-r0 | GPL-2.0-only | main/apk-tools | https://gitlab.alpinelinux.org/alpine/apk-tools |
| `bridge` | 1.5-r5 | GPL-2.0-or-later | main/bridge | https://wiki.alpinelinux.org/wiki/Bridge |
| `bubblewrap` | 0.13.1-r1 | LGPL-2.1-or-later | main/bubblewrap | https://github.com/containers/bubblewrap |
| `busybox` | 1.38.0-r13 | GPL-2.0-only | main/busybox | https://busybox.net/ |
| `busybox-binsh` | 1.38.0-r13 | GPL-2.0-only | main/busybox | https://busybox.net/ |
| `busybox-mdev-openrc` | 1.38.0-r13 | GPL-2.0-only | main/busybox | https://busybox.net/ |
| `busybox-openrc` | 1.38.0-r13 | GPL-2.0-only | main/busybox | https://busybox.net/ |
| `ca-certificates-bundle` | 20261020-r0 | MPL-2.0 AND MIT | main/ca-certificates | https://www.mozilla.org/en-US/about/governance/policies/security-group/certs/ |
| `cryptsetup` | 2.8.8-r0 | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | main/cryptsetup | https://gitlab.com/cryptsetup/cryptsetup |
| `cryptsetup-libs` | 2.8.8-r0 | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | main/cryptsetup | https://gitlab.com/cryptsetup/cryptsetup |
| `cryptsetup-openrc` | 2.8.8-r0 | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | main/cryptsetup | https://gitlab.com/cryptsetup/cryptsetup |
| `device-mapper-libs` | 2.03.44-r1 | GPL-2.0-or-later AND LGPL-2.1-or-later | main/device-mapper | https://sourceware.org/lvm2/ |
| `dosfstools` | 4.2-r2 | GPL-3.0-or-later | main/dosfstools | https://github.com/dosfstools/dosfstools |
| `e2fsprogs` | 1.47.4-r0 | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | main/e2fsprogs | https://e2fsprogs.sourceforge.net/ |
| `e2fsprogs-libs` | 1.47.4-r0 | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | main/e2fsprogs | https://e2fsprogs.sourceforge.net/ |
| `ifupdown-ng` | 0.13.0-r0 | ISC | main/ifupdown-ng | https://github.com/ifupdown-ng/ifupdown-ng |
| `json-c` | 0.19-r1 | MIT | main/json-c | https://github.com/json-c/json-c/wiki |
| `libapk` | 3.0.15-r0 | GPL-2.0-only | main/apk-tools | https://gitlab.alpinelinux.org/alpine/apk-tools |
| `libblkid` | 2.42.4-r3 | LGPL-2.1-or-later | main/util-linux | https://git.kernel.org/cgit/utils/util-linux/util-linux.git |
| `libcap2` | 2.78-r1 | BSD-3-Clause OR GPL-2.0-only | main/libcap | https://sites.google.com/site/fullycapable/ |
| `libcom_err` | 1.47.4-r0 | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | main/e2fsprogs | https://e2fsprogs.sourceforge.net/ |
| `libcrypto3` | 3.5.10-r0 | Apache-2.0 | main/openssl | https://www.openssl.org/ |
| `libeconf` | 0.8.8-r0 | MIT | main/libeconf | https://github.com/openSUSE/libeconf |
| `libevent` | 2.1.13-r0 | BSD-3-Clause | main/libevent | https://libevent.org/ |
| `libgcc` | 15.2.0-r9 | GPL-2.0-or-later AND LGPL-2.1-or-later | main/gcc | https://gcc.gnu.org |
| `libncursesw` | 6.6_p20261114-r0 | X11 | main/ncurses | https://invisible-island.net/ncurses/ |
| `libssl3` | 3.5.10-r0 | Apache-2.0 | main/openssl | https://www.openssl.org/ |
| `libstdc++` | 15.2.0-r9 | GPL-2.0-or-later AND LGPL-2.1-or-later | main/gcc | https://gcc.gnu.org |
| `libuuid` | 2.42.4-r3 | BSD-3-Clause | main/util-linux | https://git.kernel.org/cgit/utils/util-linux/util-linux.git |
| `linux-virt` | 7.3.11-r0 | GPL-2.0-only | main/linux-lts | https://www.kernel.org |
| `mdev-conf` | 4.11.2-r0 | MIT | main/mdev-conf | https://gitlab.alpinelinux.org/alpine/mdev-conf |
| `musl` | 1.2.6-r7 | MIT | main/musl | https://musl.libc.org/ |
| `musl-utils` | 1.2.6-r7 | MIT AND BSD-2-Clause AND GPL-2.0-or-later | main/musl | https://musl.libc.org/ |
| `ncurses-terminfo-base` | 6.6_p20261114-r0 | X11 | main/ncurses | https://invisible-island.net/ncurses/ |
| `openrc` | 0.64.3-r1 | BSD-2-Clause | main/openrc | https://github.com/OpenRC/openrc |
| `openrc-user` | 0.64.3-r1 | BSD-2-Clause | main/openrc | https://github.com/OpenRC/openrc |
| `popt` | 1.19-r4 | MIT | main/popt | https://github.com/rpm-software-management/popt |
| `scanelf` | 1.3.11-r0 | GPL-2.0-only | main/pax-utils | https://wiki.gentoo.org/wiki/Hardened/PaX_Utilities |
| `sgdisk` | 1.0.10-r1 | GPL-2.0-or-later | main/gptfdisk | https://www.rodsbooks.com/gdisk |
| `ssl_client` | 1.38.0-r13 | GPL-2.0-only | main/busybox | https://busybox.net/ |
| `tmux` | 3.8a-r0 | ISC | main/tmux | https://tmux.github.io |
| `zlib` | 1.4-r0 | Zlib | main/zlib | https://zlib.net/ |
<!-- /generated:alpine-image -->

The image contains software under the GPL and the LGPL (the Linux kernel, busybox and others
above). No release has been published yet; the design (`plan/design/01-product.md`, D01.7) has
each release publish its recipe, the package versions and a `sources.txt` pointing at the aports
commit, beside the binary.

### Linked into `rang`, `ao` and `vw`

The three binaries are built in the build container with Alpine's `rust` and `cargo` packages
and linked statically (`+crt-static`), so they carry the Rust standard library (Apache-2.0 OR MIT,
https://www.rust-lang.org/) and musl libc (MIT, https://musl.libc.org/). This paragraph is
hand-written: no tool lists what the linker put into the binaries yet.

### The boot stub

`./build.sh efi` wraps kernel and initramfs into one UEFI executable with `ukify`; the stub at
its start is `linuxx64.efi.stub` from Alpine's `systemd-efistub` package (LGPL-2.1-or-later, see
the build tools table).

## On an installed system

The installer does not copy the live image to the disk. It downloads these packages and their
dependencies from the Alpine mirror at install time and installs them unmodified; `apk info` on
the installed system lists the full set.

<!-- generated:alpine-install -->
| Package | Licence | aports | Upstream |
|---|---|---|---|
| `alpine-base` | MIT | main/alpine-base | https://alpinelinux.org |
| `cryptsetup` | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | main/cryptsetup | https://gitlab.com/cryptsetup/cryptsetup |
| `e2fsprogs` | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | main/e2fsprogs | https://e2fsprogs.sourceforge.net/ |
| `efi-mkuki` | MIT | main/efi-mkuki | https://github.com/jirutka/efi-mkuki |
| `git` | GPL-2.0-only | main/git | https://www.git-scm.com/ |
| `linux-firmware-none` | custom | main/linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary |
| `linux-lts` | GPL-2.0-only | main/linux-lts | https://www.kernel.org |
| `mkinitfs` | GPL-2.0-only | main/mkinitfs | https://gitlab.alpinelinux.org/alpine/mkinitfs |
| `systemd-boot` | LGPL-2.1-or-later | main/systemd-boot | https://systemd.io/ |
| `systemd-efistub` | LGPL-2.1-or-later | main/systemd-boot | https://systemd.io/ |
<!-- /generated:alpine-install -->

## Build and test tools

Not part of any image, except the boot stub named above. The build runs inside the
`alpine:<branch>` container image (Docker Official Image of Alpine Linux, for the branch pinned
in `recipe.conf`) and adds these packages at whatever version that branch carries on the day;
the test container is `test/Dockerfile`.

<!-- generated:alpine-build -->
| Package | Licence | aports | Upstream | Added by |
|---|---|---|---|---|
| `abuild` | GPL-2.0-only | main/abuild | https://gitlab.alpinelinux.org/alpine/abuild/ | `build.sh` |
| `apk-tools-static` | GPL-2.0-only | main/apk-tools | https://gitlab.alpinelinux.org/alpine/apk-tools | `build.sh` |
| `cargo` | (Apache-2.0 OR MIT) AND UNLICENSE | main/rust | https://doc.rust-lang.org/cargo/ | `build.sh` |
| `cpio` | GPL-3.0-or-later | community/cpio | https://www.gnu.org/software/cpio | `build.sh` |
| `dosfstools` | GPL-3.0-or-later | main/dosfstools | https://github.com/dosfstools/dosfstools | `build.sh` |
| `e2fsprogs` | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | main/e2fsprogs | https://e2fsprogs.sourceforge.net/ | `test/Dockerfile` |
| `kmod` | GPL-2.0-or-later | main/kmod | http://git.kernel.org/?p=utils/kernel/kmod/kmod.git;a=summary | `build.sh` |
| `mtools` | GPL-3.0-or-later | main/mtools | https://www.gnu.org/software/mtools/ | `build.sh` |
| `ovmf` | BSD MIT | community/edk2 | https://github.com/tianocore/tianocore.github.io/wiki/EDK-II/ | `test/Dockerfile` |
| `python3` | PSF-2.0 | main/python3 | https://www.python.org/ | `test/Dockerfile` |
| `qemu-hw-display-virtio-gpu-pci` | GPL-2.0-only AND LGPL-2.1-only | community/qemu | https://qemu.org/ | `test/Dockerfile` |
| `qemu-system-x86_64` | GPL-2.0-only AND LGPL-2.1-only | community/qemu | https://qemu.org/ | `test/Dockerfile` |
| `rust` | Apache-2.0 OR MIT | main/rust | https://www.rust-lang.org/ | `build.sh` |
| `systemd-efistub` | LGPL-2.1-or-later | main/systemd-boot | https://systemd.io/ | `build.sh` |
| `tar` | GPL-3.0-or-later | main/tar | https://www.gnu.org/software/tar/ | `build.sh` |
| `ukify` | LGPL-2.1-or-later | main/systemd-boot | https://systemd.io/ | `build.sh` |
| `xorriso` | GPL-2.0-or-later | main/libisoburn | https://dev.lovelyhq.com/libburnia/libisoburn | `build.sh` |
| `xz` | GPL-2.0-or-later AND 0BSD AND Public-Domain AND LGPL-2.1-or-later | main/xz | https://tukaani.org/xz/ | `build.sh` |
| `zstd` | BSD-3-Clause OR GPL-2.0-or-later | main/zstd | https://facebook.github.io/zstd/ | `build.sh` |
<!-- /generated:alpine-build -->

The CI workflow (`.github/workflows/vm.yml`) uses the GitHub Actions `actions/checkout`,
`actions/upload-artifact` and `actions/download-artifact` (MIT, https://github.com/actions),
pinned by commit there.

## Rust crates

Crates from outside this repository that `cli/` and `views/` depend on, as pinned in their
`Cargo.lock` files.

<!-- generated:rust -->
None: every crate in `cli/Cargo.lock`, `views/Cargo.lock` is part of this repository.
<!-- /generated:rust -->

## Data

| Data | Where | Licence | Source |
|---|---|---|---|
| Alpine Linux package signing keys (public keys, unmodified) | `keys/alpine/` | MIT, as Alpine declares for its `alpine-keys` package | Alpine's `alpine-keys` package; provenance in `keys/alpine/SOURCES` |
| tldr-pages: command names and one-line descriptions | the command catalogue (planned, not in the tree yet) | CC BY 4.0 | https://github.com/tldr-pages/tldr |

The tldr-pages attribution is already in `NOTICE`, so it cannot be forgotten when the data lands.
