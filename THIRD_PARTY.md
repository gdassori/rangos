# Third-party components

Made by `scripts/third-party` from the lock files. Do not edit by hand.

The code of this project is under the Apache License 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)).
This file lists what is not ours: what the images contain of other people's work, and what this
repository has a copy of. Each of these has its own licence. A licence is given as the package
index of Alpine Linux, or the crate itself, gives it; `unknown` stands where they give none. The
exact versions are in the lock files, and in the SBOM of a build.

Not in this list: what the installer or the person downloads to an installed system, and the
tools that build and test the images.

## Packages of Alpine Linux

From https://alpinelinux.org/, as they are, but for the files that the build leaves out, unpacks
or replaces. The build recipe of each, with Alpine's patches, is the directory named under
"Recipe" in https://gitlab.alpinelinux.org/alpine/aports. `network pack` is the file with wireless drivers
and firmware on the medium of the hardware variants.

`custom` is all that the index says of the firmware packages. The licence of each firmware file
is in [recipe/firmware-licences/INDEX](recipe/firmware-licences/INDEX), and the texts are next to
it.

| Package | Licence | Recipe | Source | In |
|---|---|---|---|---|
| `acl-libs` | LGPL-2.1-or-later AND GPL-2.0-or-later | acl | https://savannah.nongnu.org/projects/acl | core-hw, desktop |
| `alpine-baselayout` | GPL-2.0-only | alpine-baselayout | https://gitlab.alpinelinux.org/alpine/aports/-/tree/master/main/alpine-baselayout | core-vm, core-hw, desktop |
| `alpine-baselayout-data` | GPL-2.0-only | alpine-baselayout | https://gitlab.alpinelinux.org/alpine/aports/-/tree/master/main/alpine-baselayout | core-vm, core-hw, desktop |
| `alpine-conf` | MIT | alpine-conf | https://gitlab.alpinelinux.org/alpine/alpine-conf | core-vm, core-hw, desktop |
| `alpine-keys` | MIT | alpine-keys | https://alpinelinux.org | core-vm, core-hw, desktop |
| `alsa-lib` | LGPL-2.1-or-later | alsa-lib | https://alsa-project.org/ | desktop |
| `apk-tools` | GPL-2.0-only | apk-tools | https://gitlab.alpinelinux.org/alpine/apk-tools | core-vm, core-hw, desktop |
| `basu` | LGPL-2.1-or-later | basu | https://sr.ht/~emersion/basu/ | desktop |
| `bluez` | GPL-2.0-or-later AND BSD-2-Clause AND MIT | bluez | https://www.bluez.org/ | desktop |
| `bluez-openrc` | GPL-2.0-or-later AND BSD-2-Clause AND MIT | bluez | https://www.bluez.org/ | desktop |
| `bridge` | GPL-2.0-or-later | bridge | https://wiki.alpinelinux.org/wiki/Bridge | core-vm, core-hw, desktop |
| `brotli-libs` | MIT | brotli | https://github.com/google/brotli | core-hw, desktop |
| `bubblewrap` | LGPL-2.1-or-later | bubblewrap | https://github.com/containers/bubblewrap | core-vm, core-hw, desktop |
| `busctl` | GPL-2.0-or-later LGPL-2.1-or-later | elogind | https://github.com/elogind/elogind | core-hw, desktop |
| `busybox` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm, core-hw, desktop |
| `busybox-binsh` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm, core-hw, desktop |
| `busybox-mdev-openrc` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm |
| `busybox-openrc` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm, core-hw, desktop |
| `c-ares` | MIT | c-ares | https://c-ares.org/ | core-hw, desktop |
| `ca-certificates-bundle` | MPL-2.0 AND MIT | ca-certificates | https://www.mozilla.org/en-US/about/governance/policies/security-group/certs/ | core-vm, core-hw, desktop |
| `cairo` | LGPL-2.1-or-later OR MPL-1.1 | cairo | https://cairographics.org/ | desktop |
| `chrony` | GPL-2.0-or-later | chrony | https://chrony-project.org/ | core-hw, desktop |
| `chrony-common` | GPL-2.0-or-later | chrony | https://chrony-project.org/ | core-hw, desktop |
| `chrony-openrc` | GPL-2.0-or-later | chrony | https://chrony-project.org/ | core-hw, desktop |
| `cryptsetup` | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | cryptsetup | https://gitlab.com/cryptsetup/cryptsetup | core-vm, core-hw, desktop |
| `cryptsetup-libs` | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | cryptsetup | https://gitlab.com/cryptsetup/cryptsetup | core-vm, core-hw, desktop |
| `cryptsetup-openrc` | GPL-2.0-or-later WITH cryptsetup-OpenSSL-exception | cryptsetup | https://gitlab.com/cryptsetup/cryptsetup | core-vm, core-hw, desktop |
| `dbus` | AFL-2.1 OR GPL-2.0-or-later | dbus | https://www.freedesktop.org/Software/dbus | core-hw, desktop |
| `dbus-daemon-launch-helper` | AFL-2.1 OR GPL-2.0-or-later | dbus | https://www.freedesktop.org/Software/dbus | core-hw, desktop |
| `dbus-libs` | AFL-2.1 OR GPL-2.0-or-later | dbus | https://www.freedesktop.org/Software/dbus | core-hw, desktop |
| `dbus-openrc` | AFL-2.1 OR GPL-2.0-or-later | dbus | https://www.freedesktop.org/Software/dbus | core-hw, desktop |
| `device-mapper` | GPL-2.0-or-later AND LGPL-2.1-or-later | device-mapper | https://sourceware.org/lvm2/ | core-hw, desktop |
| `device-mapper-libs` | GPL-2.0-or-later AND LGPL-2.1-or-later | device-mapper | https://sourceware.org/lvm2/ | core-vm, core-hw, desktop |
| `device-mapper-udev` | GPL-2.0-or-later AND LGPL-2.1-or-later | device-mapper | https://sourceware.org/lvm2/ | core-hw, desktop |
| `dosfstools` | GPL-3.0-or-later | dosfstools | https://github.com/dosfstools/dosfstools | core-vm, core-hw, desktop |
| `e2fsprogs` | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | e2fsprogs | https://e2fsprogs.sourceforge.net/ | core-vm, core-hw, desktop |
| `e2fsprogs-libs` | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | e2fsprogs | https://e2fsprogs.sourceforge.net/ | core-vm, core-hw, desktop |
| `elogind` | GPL-2.0-or-later LGPL-2.1-or-later | elogind | https://github.com/elogind/elogind | core-hw, desktop |
| `elogind-common` | GPL-2.0-or-later LGPL-2.1-or-later | elogind | https://github.com/elogind/elogind | core-hw, desktop |
| `elogind-openrc` | GPL-2.0-or-later LGPL-2.1-or-later | elogind | https://github.com/elogind/elogind | core-hw, desktop |
| `encodings` | Public Domain | encodings | https://xorg.freedesktop.org/ | desktop |
| `eudev` | GPL-2.0-or-later | eudev | https://github.com/eudev-project/eudev | core-hw, desktop |
| `eudev-libs` | GPL-2.0-or-later | eudev | https://github.com/eudev-project/eudev | core-hw, desktop |
| `eudev-openrc` | GPL-2.0-or-later | eudev | https://github.com/eudev-project/eudev | core-hw, desktop |
| `fcft` | MIT | fcft | https://codeberg.org/dnkl/fcft | desktop |
| `font-dejavu` | Bitstream-Vera | font-dejavu | https://dejavu-fonts.github.io/ | desktop |
| `fontconfig` | MIT | fontconfig | https://www.freedesktop.org/wiki/Software/fontconfig | desktop |
| `foot` | MIT | foot | https://codeberg.org/dnkl/foot | desktop |
| `foot-openrc` | MIT | foot | https://codeberg.org/dnkl/foot | desktop |
| `freetype` | FTL OR GPL-2.0-or-later | freetype | https://www.freetype.org/ | desktop |
| `fribidi` | LGPL-2.1-or-later | fribidi | https://github.com/fribidi/fribidi | desktop |
| `gdk-pixbuf` | LGPL-2.1-or-later | gdk-pixbuf | https://gitlab.gnome.org/GNOME/gdk-pixbuf | desktop |
| `glib` | LGPL-2.1-or-later | glib | https://developer.gnome.org/glib/ | core-hw, desktop |
| `glycin-image-rs` | MPL-2.0 OR LGPL-2.0-or-later | glycin | https://gitlab.gnome.org/GNOME/glycin | desktop |
| `glycin-svg` | MPL-2.0 OR LGPL-2.0-or-later | glycin | https://gitlab.gnome.org/GNOME/glycin | desktop |
| `graphite2` | LGPL-2.1-or-later OR MPL-1.1 | graphite2 | https://graphite.sil.org/ | desktop |
| `greetd` | GPL-3.0-only | greetd | https://git.sr.ht/~kennylevinsen/greetd | desktop |
| `greetd-openrc` | GPL-3.0-only | greetd | https://git.sr.ht/~kennylevinsen/greetd | desktop |
| `grim` | MIT | grim | https://gitlab.freedesktop.org/emersion/grim | desktop |
| `harfbuzz` | MIT | harfbuzz | https://harfbuzz.github.io/ | desktop |
| `hwdata-pci` | GPL-2.0-or-later OR XFree86-1.1 | hwdata | https://github.com/vcrhonek/hwdata | desktop |
| `ifupdown-ng` | ISC | ifupdown-ng | https://github.com/ifupdown-ng/ifupdown-ng | core-vm, core-hw, desktop |
| `ifupdown-ng-iproute2` | ISC | ifupdown-ng | https://github.com/ifupdown-ng/ifupdown-ng | core-hw, desktop |
| `iproute2` | GPL-2.0-or-later | iproute2 | https://wiki.linuxfoundation.org/networking/iproute2 | core-hw, desktop |
| `iproute2-minimal` | GPL-2.0-or-later | iproute2 | https://wiki.linuxfoundation.org/networking/iproute2 | core-hw, desktop |
| `iproute2-ss` | GPL-2.0-or-later | iproute2 | https://wiki.linuxfoundation.org/networking/iproute2 | core-hw, desktop |
| `iproute2-tc` | GPL-2.0-or-later | iproute2 | https://wiki.linuxfoundation.org/networking/iproute2 | core-hw, desktop |
| `iwd` | LGPL-2.1-or-later | iwd | https://iwd.wiki.kernel.org/ | core-hw, desktop |
| `iwd-openrc` | LGPL-2.1-or-later | iwd | https://iwd.wiki.kernel.org/ | core-hw, desktop |
| `jansson` | MIT | jansson | http://www.digip.org/jansson/ | core-hw, desktop |
| `json-c` | MIT | json-c | https://github.com/json-c/json-c/wiki | core-vm, core-hw, desktop |
| `kbd-bkeymaps` | GPL-2.0-or-later | kbd | https://kbd-project.org/ | core-vm, core-hw, desktop |
| `kmod-libs` | LGPL-2.1-or-later | kmod | http://git.kernel.org/?p=utils/kernel/kmod/kmod.git;a=summary | core-hw, desktop |
| `lcms2` | MIT | lcms2 | https://www.littlecms.com | desktop |
| `libapk` | GPL-2.0-only | apk-tools | https://gitlab.alpinelinux.org/alpine/apk-tools | core-vm, core-hw, desktop |
| `libblkid` | LGPL-2.1-or-later | util-linux | https://git.kernel.org/cgit/utils/util-linux/util-linux.git | core-vm, core-hw, desktop |
| `libbpf` | LGPL-2.1-only OR BSD-2-Clause | libbpf | https://github.com/libbpf/libbpf | core-hw, desktop |
| `libbsd` | BSD-3-Clause | libbsd | https://libbsd.freedesktop.org/ | core-hw, desktop |
| `libbz2` | bzip2-1.0.6 | bzip2 | https://sourceware.org/bzip2/ | desktop |
| `libcap2` | BSD-3-Clause OR GPL-2.0-only | libcap | https://sites.google.com/site/fullycapable/ | core-vm, core-hw, desktop |
| `libcom_err` | GPL-2.0-or-later AND LGPL-2.0-or-later AND BSD-3-Clause AND MIT | e2fsprogs | https://e2fsprogs.sourceforge.net/ | core-vm, core-hw, desktop |
| `libcrypto3` | Apache-2.0 | openssl | https://www.openssl.org/ | core-vm, core-hw, desktop |
| `libcurl` | curl | curl | https://curl.se/ | core-hw, desktop |
| `libdav1d` | BSD-2-Clause | dav1d | https://code.videolan.org/videolan/dav1d | desktop |
| `libdisplay-info` | MIT | libdisplay-info | https://gitlab.freedesktop.org/emersion/libdisplay-info | desktop |
| `libdrm` | MIT | libdrm | https://gitlab.freedesktop.org/mesa/drm | desktop |
| `libeconf` | MIT | libeconf | https://github.com/openSUSE/libeconf | core-vm, core-hw, desktop |
| `libelf` | GPL-3.0-or-later AND ( GPL-2.0-or-later OR LGPL-3.0-or-later ) | elfutils | https://sourceware.org/elfutils/ | core-hw, desktop |
| `libelogind` | GPL-2.0-or-later LGPL-2.1-or-later | elogind | https://github.com/elogind/elogind | core-hw, desktop |
| `libevdev` | MIT | libevdev | https://www.freedesktop.org/wiki/Software/libevdev | desktop |
| `libevent` | BSD-3-Clause | libevent | https://libevent.org/ | core-vm, core-hw, desktop |
| `libexpat` | MIT | expat | https://libexpat.github.io/ | core-hw, desktop |
| `libffi` | MIT | libffi | https://sourceware.org/libffi/ | core-hw, desktop |
| `libfontenc` | MIT | libfontenc | https://xorg.freedesktop.org/ | desktop |
| `libgcc` | GPL-2.0-or-later AND LGPL-2.1-or-later | gcc | https://gcc.gnu.org | core-vm, core-hw, desktop |
| `libglycin` | MPL-2.0 OR LGPL-2.0-or-later | libglycin | https://gitlab.gnome.org/GNOME/glycin | desktop |
| `libidn2` | GPL-2.0-or-later OR LGPL-3.0-or-later | libidn2 | https://www.gnu.org/software/libidn#libidn2 | core-hw, desktop |
| `libinput-libs` | MIT | libinput | https://www.freedesktop.org/wiki/Software/libinput | desktop |
| `libinput-udev` | MIT | libinput | https://www.freedesktop.org/wiki/Software/libinput | desktop |
| `libintl` | LGPL-2.1-or-later | gettext | https://www.gnu.org/software/gettext/gettext.html | core-hw, desktop |
| `libjpeg-turbo` | BSD-3-Clause AND IJG AND Zlib | libjpeg-turbo | https://libjpeg-turbo.org/ | desktop |
| `libliftoff` | MIT | libliftoff | https://gitlab.freedesktop.org/emersion/libliftoff | desktop |
| `libmd` | BSD-3-Clause AND BSD-2-Clause AND ISC AND Beerware AND Public Domain | libmd | https://www.hadrons.org/software/libmd/ | core-hw, desktop |
| `libmm-glib` | GPL-2.0-or-later AND LGPL-2.1-or-later | modemmanager | https://www.freedesktop.org/wiki/Software/ModemManager | desktop |
| `libmnl` | LGPL-2.1-or-later | libmnl | https://www.netfilter.org/projects/libmnl/ | core-hw, desktop |
| `libmount` | LGPL-2.1-or-later | util-linux | https://git.kernel.org/cgit/utils/util-linux/util-linux.git | core-hw, desktop |
| `libncursesw` | X11 | ncurses | https://invisible-island.net/ncurses/ | core-vm, core-hw, desktop |
| `libndp` | LGPL-2.1-or-later | libndp | http://libndp.org | core-hw, desktop |
| `libnm` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `libnotify` | LGPL-2.1-or-later | libnotify | https://gitlab.gnome.org/GNOME/libnotify | desktop |
| `libpciaccess` | X11 | libpciaccess | https://xorg.freedesktop.org/ | desktop |
| `libpng` | Libpng | libpng | http://www.libpng.org | desktop |
| `libpsl` | MIT | libpsl | https://rockdaboot.github.io/libpsl | core-hw, desktop |
| `librsvg` | LGPL-2.1-or-later | librsvg | https://gitlab.gnome.org/GNOME/librsvg | desktop |
| `libseat` | MIT | seatd | https://sr.ht/~kennylevinsen/seatd/ | desktop |
| `libseccomp` | LGPL-2.1-or-later | libseccomp | https://github.com/seccomp/libseccomp | core-hw, desktop |
| `libssl3` | Apache-2.0 | openssl | https://www.openssl.org/ | core-vm, core-hw, desktop |
| `libstdc++` | GPL-2.0-or-later AND LGPL-2.1-or-later | gcc | https://gcc.gnu.org | core-vm, core-hw, desktop |
| `libunistring` | GPL-2.0-or-later OR LGPL-3.0-or-later | libunistring | https://www.gnu.org/software/libunistring/ | core-hw, desktop |
| `libunwind` | MIT | libunwind | https://www.nongnu.org/libunwind/ | desktop |
| `libuuid` | BSD-3-Clause | util-linux | https://git.kernel.org/cgit/utils/util-linux/util-linux.git | core-vm, core-hw, desktop |
| `libuv` | MIT | libuv | https://libuv.org/ | desktop |
| `libx11` | X11 | libx11 | https://xorg.freedesktop.org/ | desktop |
| `libxau` | MIT | libxau | https://xorg.freedesktop.org/ | desktop |
| `libxcb` | MIT | libxcb | https://xcb.freedesktop.org/ | desktop |
| `libxdmcp` | MIT | libxdmcp | https://xorg.freedesktop.org/ | desktop |
| `libxext` | MIT | libxext | https://xorg.freedesktop.org/ | desktop |
| `libxft` | MIT | libxft | https://xorg.freedesktop.org/ | desktop |
| `libxkbcommon` | MIT AND MIT-open-group AND HPND AND HPND-sell-variant AND LicenseRef-digital-equipment-corporation | libxkbcommon | https://xkbcommon.org/ | desktop |
| `libxml2` | MIT | libxml2 | https://gitlab.gnome.org/GNOME/libxml2 | desktop |
| `libxrender` | MIT | libxrender | https://xorg.freedesktop.org/ | desktop |
| `libxshmfence` | MIT | libxshmfence | https://www.x.org/ | desktop |
| `libxtables` | GPL-2.0-or-later | iptables | https://www.netfilter.org/projects/iptables/index.html | core-hw, desktop |
| `linux-firmware-ath10k` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-ath11k` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-ath12k` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-ath9k_htc` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-brcm` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-cypress` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-dell` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-hp` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-intel` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-lenovo` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-mediatek` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-none` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | core-hw, desktop |
| `linux-firmware-other` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-rtl_nic` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | core-hw, desktop |
| `linux-firmware-rtlwifi` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-rtw88` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-rtw89` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-synaptics` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | network pack |
| `linux-firmware-tigon` | custom | linux-firmware | https://git.kernel.org/?p=linux/kernel/git/firmware/linux-firmware.git;a=summary | core-hw, desktop |
| `linux-lts` | GPL-2.0-only | linux-lts | https://www.kernel.org | core-hw, desktop |
| `linux-pam` | BSD-3-Clause | linux-pam | https://www.kernel.org/pub/linux/libs/pam | core-hw, desktop |
| `linux-virt` | GPL-2.0-only | linux-lts | https://www.kernel.org | core-vm |
| `llvm23-libs` | Apache-2.0 | llvm23 | https://llvm.org/ | desktop |
| `mako` | MIT | mako | https://wayland.emersion.fr/mako/ | desktop |
| `mdev-conf` | MIT | mdev-conf | https://gitlab.alpinelinux.org/alpine/mdev-conf | core-vm |
| `mesa` | MIT AND SGI-B-2.0 AND BSL-1.0 | mesa | https://www.mesa3d.org | desktop |
| `mesa-dri-gallium` | MIT AND SGI-B-2.0 AND BSL-1.0 | mesa | https://www.mesa3d.org | desktop |
| `mesa-egl` | MIT AND SGI-B-2.0 AND BSL-1.0 | mesa | https://www.mesa3d.org | desktop |
| `mesa-gbm` | MIT AND SGI-B-2.0 AND BSL-1.0 | mesa | https://www.mesa3d.org | desktop |
| `mesa-gles` | MIT AND SGI-B-2.0 AND BSL-1.0 | mesa | https://www.mesa3d.org | desktop |
| `mkfontscale` | MIT | mkfontscale | https://xorg.freedesktop.org/ | desktop |
| `mtdev` | MIT | mtdev | http://bitmath.org/code/mtdev/ | desktop |
| `musl` | MIT | musl | https://musl.libc.org/ | core-vm, core-hw, desktop |
| `musl-utils` | MIT AND BSD-2-Clause AND GPL-2.0-or-later | musl | https://musl.libc.org/ | core-vm, core-hw, desktop |
| `ncurses-terminfo` | X11 | ncurses | https://invisible-island.net/ncurses/ | desktop |
| `ncurses-terminfo-base` | X11 | ncurses | https://invisible-island.net/ncurses/ | core-vm, core-hw, desktop |
| `networkmanager` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `networkmanager-bluetooth` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | desktop |
| `networkmanager-cli` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `networkmanager-openrc` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `networkmanager-tui` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `networkmanager-wifi` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | core-hw, desktop |
| `networkmanager-wwan` | GPL-2.0-or-later | networkmanager | https://networkmanager.dev | desktop |
| `newt` | LGPL-2.0-only | newt | https://pagure.io/newt/ | core-hw, desktop |
| `nghttp2-libs` | MIT | nghttp2 | https://nghttp2.org | core-hw, desktop |
| `nspr` | MPL-2.0 | nspr | https://www.mozilla.org/projects/nspr/ | core-hw, desktop |
| `nss` | MPL-2.0 | nss | https://developer.mozilla.org/docs/Mozilla/Projects/NSS | core-hw, desktop |
| `openrc` | BSD-2-Clause | openrc | https://github.com/OpenRC/openrc | core-vm, core-hw, desktop |
| `openrc-user` | BSD-2-Clause | openrc | https://github.com/OpenRC/openrc | core-vm, core-hw, desktop |
| `pango` | LGPL-2.1-or-later | pango | https://www.pango.org/ | desktop |
| `pcre2` | BSD-3-Clause | pcre2 | https://pcre.org/ | core-hw, desktop |
| `pipewire` | MIT | pipewire | https://pipewire.org/ | desktop |
| `pipewire-libs` | MIT AND LGPL-2.1-or-later | pipewire | https://pipewire.org/ | desktop |
| `pipewire-openrc` | MIT | pipewire | https://pipewire.org/ | desktop |
| `pipewire-udev` | MIT | pipewire | https://pipewire.org/ | desktop |
| `pixman` | MIT | pixman | https://gitlab.freedesktop.org/pixman | desktop |
| `pkgconf` | ISC | pkgconf | https://github.com/pkgconf/pkgconf | desktop |
| `popt` | MIT | popt | https://github.com/rpm-software-management/popt | core-vm, core-hw, desktop |
| `readline` | GPL-3.0-or-later | readline | https://tiswww.cwru.edu/php/chet/readline/rltop.html | core-hw, desktop |
| `roc-toolkit-libs` | MPL-2.0 | roc-toolkit | https://roc-streaming.org/ | desktop |
| `scanelf` | GPL-2.0-only | pax-utils | https://wiki.gentoo.org/wiki/Hardened/PaX_Utilities | core-vm, core-hw, desktop |
| `sgdisk` | GPL-2.0-or-later | gptfdisk | https://www.rodsbooks.com/gdisk | core-vm, core-hw, desktop |
| `shadow` | BSD-3-Clause | shadow | https://github.com/shadow-maint/shadow | core-hw, desktop |
| `shared-mime-info` | GPL-2.0-or-later | shared-mime-info | https://www.freedesktop.org/Software/shared-mime-info | desktop |
| `skalibs-libs` | ISC | skalibs | https://skarnet.org/software/skalibs/ | core-hw, desktop |
| `slang` | GPL-2.0-or-later | slang | https://www.jedsoft.org/slang | core-hw, desktop |
| `slurp` | MIT | slurp | https://wayland.emersion.fr/slurp/ | desktop |
| `speexdsp` | BSD-3-Clause | speexdsp | https://www.speex.org/ | desktop |
| `spirv-tools` | Apache-2.0 | spirv-tools | https://github.com/KhronosGroup/SPIRV-Tools | desktop |
| `sqlite-libs` | blessing | sqlite | https://www.sqlite.org/ | core-hw, desktop |
| `ssl_client` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm, core-hw, desktop |
| `sway` | MIT | sway | https://swaywm.org/ | desktop |
| `sway-openrc` | MIT | sway | https://swaywm.org/ | desktop |
| `sway-wallpapers` | CC0-1.0 | sway | https://swaywm.org/ | desktop |
| `swaybar` | MIT | sway | https://swaywm.org/ | desktop |
| `swaybg` | MIT | swaybg | https://swaywm.org/ | desktop |
| `swaybg-openrc` | MIT | swaybg | https://swaywm.org/ | desktop |
| `swayidle` | MIT | swayidle | https://swaywm.org/ | desktop |
| `swayidle-openrc` | MIT | swayidle | https://swaywm.org/ | desktop |
| `swaylock` | MIT | swaylock | https://swaywm.org/ | desktop |
| `swaylock-openrc` | MIT | swaylock | https://swaywm.org/ | desktop |
| `swaynag` | MIT | sway | https://swaywm.org/ | desktop |
| `tmux` | ISC | tmux | https://tmux.github.io | core-vm, core-hw, desktop |
| `tzdata` | Public-Domain | tzdata | https://www.iana.org/time-zones | core-vm, core-hw, desktop |
| `udev-init-scripts` | GPL-2.0-only | udev-init-scripts | https://gitweb.gentoo.org/repo/gentoo.git/tree/sys-fs/udev-init-scripts | core-hw, desktop |
| `udev-init-scripts-openrc` | GPL-2.0-only | udev-init-scripts | https://gitweb.gentoo.org/repo/gentoo.git/tree/sys-fs/udev-init-scripts | core-hw, desktop |
| `utf8proc` | MIT custom | utf8proc | https://github.com/JuliaStrings/utf8proc | desktop |
| `utmps-libs` | ISC | utmps | https://skarnet.org/software/utmps/ | core-hw, desktop |
| `vulkan-loader` | Apache-2.0 | vulkan-loader | https://www.khronos.org/vulkan | desktop |
| `wayland-libs-client` | MIT | wayland | https://wayland.freedesktop.org | desktop |
| `wayland-libs-cursor` | MIT | wayland | https://wayland.freedesktop.org | desktop |
| `wayland-libs-server` | MIT | wayland | https://wayland.freedesktop.org | desktop |
| `wireless-regdb` | ISC | wireless-regdb | https://wireless.wiki.kernel.org/en/developers/regulatory/wireless-regdb | core-hw, desktop |
| `wl-clipboard` | GPL-3.0-or-later | wl-clipboard | https://github.com/bugaevc/wl-clipboard | desktop |
| `wlroots0.20` | MIT | wlroots0.20 | https://gitlab.freedesktop.org/wlroots/wlroots | desktop |
| `xcb-util-renderutil` | MIT | xcb-util-renderutil | https://xcb.freedesktop.org/ | desktop |
| `xcb-util-wm` | MIT | xcb-util-wm | https://xcb.freedesktop.org/ | desktop |
| `xkeyboard-config` | MIT | xkeyboard-config | https://gitlab.freedesktop.org/xkeyboard-config/xkeyboard-config | desktop |
| `xz-libs` | GPL-2.0-or-later AND 0BSD AND Public-Domain AND LGPL-2.1-or-later | xz | https://tukaani.org/xz/ | core-hw, desktop |
| `zlib` | Zlib | zlib | https://zlib.net/ | core-vm, core-hw, desktop |
| `zstd-libs` | BSD-3-Clause OR GPL-2.0-or-later | zstd | https://facebook.github.io/zstd/ | core-hw, desktop |

## Parts of the build tools

These packages are not in the images, but something of them is.

| Package | Licence | Recipe | Source | What |
|---|---|---|---|---|
| `systemd-efistub` | LGPL-2.1-or-later | systemd-boot | https://systemd.io/ | the EFI stub at the start of the boot file |
| `rust` | Apache-2.0 OR MIT | rust | https://www.rust-lang.org/ | the Rust standard library, in each of our programs |
| `musl-dev` | MIT | musl | https://musl.libc.org/ | the C library, in each of our programs |
| `gcc` | GPL-2.0-or-later AND LGPL-2.1-or-later | gcc | https://gcc.gnu.org | `libgcc_eh` and the start files, in each of our programs |
| `libgcc-static` | GPL-2.0-or-later AND LGPL-2.1-or-later | gcc | https://gcc.gnu.org | `libgcc`, in each of our programs |

## Rust crates

Linked into our programs in the images.

| Crate | Licence | Source |
|---|---|---|
| `accesskit` | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| `ahash` | MIT OR Apache-2.0 | https://github.com/tkaitchuck/ahash |
| `allocator-api2` | MIT OR Apache-2.0 | https://github.com/zakarumych/allocator-api2 |
| `arrayvec` | MIT OR Apache-2.0 | https://github.com/bluss/arrayvec |
| `bitflags` | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| `bstr` | MIT OR Apache-2.0 | https://github.com/BurntSushi/bstr |
| `bytemuck` | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| `castaway` | MIT | https://github.com/sagebind/castaway |
| `cfg-if` | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| `color` | Apache-2.0 OR MIT | https://github.com/linebender/color |
| `compact_str` | MIT | https://github.com/ParkMyCar/compact_str |
| `crossterm` | MIT | https://github.com/crossterm-rs/crossterm |
| `debug-fn` | MIT OR Apache-2.0 | https://github.com/mahkoh/debug-fn |
| `derive_more` | MIT | https://github.com/JelteF/derive_more |
| `downcast-rs` | MIT/Apache-2.0 | https://github.com/marcianx/downcast-rs |
| `ecolor` | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| `egui` | MIT OR Apache-2.0 | https://github.com/emilk/egui |
| `either` | MIT OR Apache-2.0 | https://github.com/rayon-rs/either |
| `emath` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/emath |
| `epaint` | MIT OR Apache-2.0 | https://github.com/emilk/egui/tree/main/crates/epaint |
| `equivalent` | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| `errno` | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno |
| `euclid` | MIT OR Apache-2.0 | https://github.com/servo/euclid |
| `fearless_simd` | Apache-2.0 OR MIT | https://github.com/linebender/fearless_simd |
| `filedescriptor` | MIT | https://github.com/wezterm/wezterm |
| `foldhash` | Zlib | https://github.com/orlp/foldhash |
| `font-types` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `guillotiere` | MIT/Apache-2.0 | https://github.com/nical/guillotiere |
| `harfrust` | MIT | https://github.com/harfbuzz/harfrust |
| `hashbrown` | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| `indexmap` | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| `isnt` | MIT OR Apache-2.0 | https://github.com/mahkoh/isnt |
| `itertools` | MIT OR Apache-2.0 | https://github.com/rust-itertools/itertools |
| `itoa` | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| `kasuari` | MIT OR Apache-2.0 | https://github.com/ratatui/kasuari |
| `kbvm` | MIT OR Apache-2.0 | https://github.com/mahkoh/kbvm |
| `kurbo` | Apache-2.0 OR MIT | https://github.com/linebender/kurbo |
| `libc` | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| `line-clipping` | MIT OR Apache-2.0 | https://github.com/ratatui/line-clipping |
| `linearize` | MIT OR Apache-2.0 | https://github.com/mahkoh/linearize |
| `linebender_resource_handle` | Apache-2.0 OR MIT | https://github.com/linebender/raw_resource_handle |
| `linux-raw-sys` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| `lock_api` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `log` | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| `lru` | MIT | https://github.com/jeromefroe/lru-rs.git |
| `memchr` | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| `mio` | MIT | https://github.com/tokio-rs/mio |
| `nohash-hasher` | Apache-2.0 OR MIT | https://github.com/paritytech/nohash-hasher |
| `num-traits` | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| `once_cell` | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| `parking_lot` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `parking_lot_core` | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| `peniko` | Apache-2.0 OR MIT | https://github.com/linebender/peniko |
| `polycool` | MIT OR Apache-2.0 | https://github.com/linebender/kurbo |
| `profiling` | MIT OR Apache-2.0 | https://github.com/aclysma/profiling |
| `ratatui` | MIT | https://github.com/ratatui/ratatui |
| `ratatui-core` | MIT | https://github.com/ratatui/ratatui |
| `ratatui-crossterm` | MIT | https://github.com/ratatui/ratatui |
| `ratatui-widgets` | MIT | https://github.com/ratatui/ratatui |
| `read-fonts` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `rustix` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| `ryu` | Apache-2.0 OR BSL-1.0 | https://github.com/dtolnay/ryu |
| `scopeguard` | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| `secure-execution` | MIT OR Apache-2.0 | https://github.com/mahkoh/secure-execution |
| `self_cell` | Apache-2.0 OR GPL-2.0-only | https://github.com/Voultapher/self_cell |
| `signal-hook` | Apache-2.0/MIT | https://github.com/vorner/signal-hook |
| `signal-hook-mio` | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook |
| `signal-hook-registry` | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook |
| `skrifa` | MIT OR Apache-2.0 | https://github.com/googlefonts/fontations |
| `smallvec` | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| `stable_deref_trait` | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| `static_assertions` | MIT OR Apache-2.0 | https://github.com/nvzqz/static-assertions-rs |
| `strum` | MIT | https://github.com/Peternator7/strum |
| `thiserror` | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| `unicode-general-category` | Apache-2.0 | https://github.com/yeslogic/unicode-general-category |
| `unicode-properties` | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-properties |
| `unicode-segmentation` | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| `unicode-truncate` | MIT OR Apache-2.0 | https://github.com/Aetf/unicode-truncate |
| `unicode-width` | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-width |
| `uuid` | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| `vello_common` | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| `vello_cpu` | Apache-2.0 OR MIT | https://github.com/linebender/vello |
| `wayland-backend` | MIT | https://github.com/smithay/wayland-rs |
| `wayland-client` | MIT | https://github.com/smithay/wayland-rs |
| `wayland-protocols` | MIT | https://github.com/smithay/wayland-rs |
| `wayland-protocols-wlr` | MIT | https://github.com/smithay/wayland-rs |
| `wayland-sys` | MIT | https://github.com/smithay/wayland-rs |
| `yoke` | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| `zerocopy` | BSD-2-Clause OR Apache-2.0 OR MIT | https://github.com/google/zerocopy |
| `zerofrom` | Unicode-3.0 | https://github.com/unicode-org/icu4x |

## Copies in this repository

| What | Where | Licence | Source |
|---|---|---|---|
| Command names and descriptions of tldr-pages (shortened; also in the images) | [commands/generated](commands/generated) | CC-BY-4.0 | https://github.com/tldr-pages/tldr |
| Tool names, aliases and descriptions of the registry of mise (shortened; also in the images) | [commands/generated](commands/generated) | MIT | https://github.com/jdx/mise |
| JSON schema of CycloneDX 1.5 (for the tests, not in the images) | [test/schema/cyclonedx-1.5](test/schema/cyclonedx-1.5) | Apache-2.0 | https://github.com/CycloneDX/specification |
| Licence texts of the firmware (also in the images) | [recipe/firmware-licences](recipe/firmware-licences) | each its own | https://git.kernel.org/pub/scm/linux/kernel/git/firmware/linux-firmware.git; for `LICENSE.wireless-regdb` https://mirrors.edge.kernel.org/pub/software/network/wireless-regdb/ |
| Public keys of Alpine Linux, which sign its packages | [keys/alpine](keys/alpine) | that of `alpine-keys`, above | https://alpinelinux.org/keys/ |
| Pictures of letters of DejaVu Sans Mono and of the kernel's console font (for the tests, not in the images) | [test/fixtures/film/glyphs.txt](test/fixtures/film/glyphs.txt) | those of `font-dejavu` and `linux-lts`, above | screens of the tests |
