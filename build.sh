#!/bin/sh
# OS builder. Usage: [VARIANT=<variant>] ./build.sh {check|lock|rootfs|efi|iso|sbom|all|views|cli|os-verify}
# Off Alpine it re-runs itself inside Docker alpine:$ALPINE_BRANCH (no --privileged).
set -eu
cd "$(dirname "$0")"
VARIANT_ENV=${VARIANT:-}
. ./recipe.conf
OUT=out
CMD=${1:-}

die() { echo "build.sh: $*" >&2; exit "${2:-1}"; }

in_alpine() { [ -f /etc/alpine-release ]; }

# D09.9: the only Alpine signing keys the build trusts. Never the build container's own
# /etc/apk/keys (unreviewed input baked into the alpine:$ALPINE_BRANCH image) - every
# apk/apk.static invocation below passes --keys-dir "$ALPINE_KEYS_DIR" instead.
ALPINE_KEYS_DIR=$PWD/keys/alpine

# verify_alpine_keys: check the pinned key files against keys/alpine/SHA256SUMS before any
# apk operation runs, so a replaced or corrupted key file is caught before anything is
# installed, not after a bad signature check silently wins. Dies with a clear message.
verify_alpine_keys() {
  [ -d "$ALPINE_KEYS_DIR" ] || die "no $ALPINE_KEYS_DIR (Alpine signing keys missing)"
  sums=$ALPINE_KEYS_DIR/SHA256SUMS
  [ -f "$sums" ] || die "no $sums (Alpine key checksums missing)"
  # SHA256SUMS lists "<sha256> <keyid>" (never the full upstream filename, which embeds a
  # mailing-list address - keeping it out of tracked content keeps scripts/privacy-check
  # clean, see keys/alpine/SOURCES); each <keyid> must match exactly one *-<keyid>.rsa.pub.
  nlisted=0
  while read -r want_sum keyid; do
    [ -n "$keyid" ] || continue
    nlisted=$((nlisted + 1))
    match=$(ls "$ALPINE_KEYS_DIR"/*-"$keyid".rsa.pub 2>/dev/null) || die "no key file for id $keyid listed in $sums"
    [ "$(printf '%s\n' "$match" | wc -l)" -eq 1 ] || die "more than one key file matches id $keyid"
    got_sum=$(sha256sum "$match" | cut -d' ' -f1)
    [ "$got_sum" = "$want_sum" ] \
      || die "Alpine signing key $match does not match $sums - replaced or corrupted key file, refusing to trust it"
  done < "$sums"
  # Every *.rsa.pub present must be listed: an unlisted key would be trusted without ever
  # being checked.
  nfiles=$(ls "$ALPINE_KEYS_DIR"/*.rsa.pub 2>/dev/null | wc -l)
  [ "$nfiles" -eq "$nlisted" ] || die "$ALPINE_KEYS_DIR has key file(s) not listed in $sums"
}

# D02.7 closed key sets. RECIPE_OPTIONAL lists keys 02-boot-image.md reserves but build.sh
# does not read yet (and LOCK_FILE, which has a default). VARIANT_KEYS are the keys a variant
# may replace with KEY_<variant> in recipe.conf; PACKAGES_<variant> is added to PACKAGES.
RECIPE_REQUIRED="PRODUCT_NAME PRODUCT_ID PRODUCT_VERSION CHANNEL PRODUCT_CODENAME DEFAULT_USER ALPINE_BRANCH ALPINE_MIRROR ARCH VARIANTS VARIANT KERNEL_FLAVOR HOSTNAME PACKAGES SERVICES_SYSINIT SERVICES_BOOT SERVICES_DEFAULT CMDLINE MODULES_LIST INITRD_COMPRESS"
RECIPE_OPTIONAL="FIRMWARE_GROUPS BOOT_TRIES IMAGE_SERIAL LOCK_FILE"
VARIANT_KEYS="KERNEL_FLAVOR MODULES_LIST LOCK_FILE SERVICES_SYSINIT SERVICES_BOOT SERVICES_DEFAULT"
USER_KEYS="PACKAGES_ADD PACKAGES_DEL APPS DEBS MISE REPOS"
# D01.8, D02.8 (docs/versions.md): the release channels. PRODUCT_VERSION is X.Y.Z, or
# X.Y.0-beta.N, which only the beta channel may carry.
CHANNELS="stable beta"

# select_variant: apply the VARIANT switch (D02.5). A VARIANT in the environment replaces the
# recipe's for this run and builds into out/<variant>/, so out/ only ever holds the recipe's
# own variant. Then this variant's KEY_<variant> values (recipe.conf) take effect.
select_variant() {
  if [ -n "$VARIANT_ENV" ] && [ "$VARIANT_ENV" != "$VARIANT" ]; then VARIANT=$VARIANT_ENV; OUT=out/$VARIANT; fi
  sfx=
  for v in $VARIANTS; do [ "$v" != "$VARIANT" ] || sfx=$(printf %s "$v" | tr - _); done
  [ -n "$sfx" ] || { echo "build.sh: unknown VARIANT \"$VARIANT\" (valid: $VARIANTS)" >&2; exit 2; }
  for k in $VARIANT_KEYS; do eval "$k=\${${k}_$sfx-\${$k-}}"; done
  eval "PACKAGES=\"\$PACKAGES \${PACKAGES_$sfx-}\""
}

# enable <runlevel> <service>: symlink in the rootfs if the init script exists.
enable() {
  [ -e "$OUT/rootfs/etc/init.d/$2" ] || { echo "build.sh: warning: no service $2" >&2; return 0; }
  mkdir -p "$OUT/rootfs/etc/runlevels/$1"
  ln -sf "/etc/init.d/$2" "$OUT/rootfs/etc/runlevels/$1/$2"
}

# render_os_release: fill templates/os-release.in from the recipe into out/os-release.
render_os_release() {
  mkdir -p "$OUT"
  # Capitalized codename for PRETTY_NAME, e.g. betta -> Betta.
  codename_cap=$(printf %s "$PRODUCT_CODENAME" | cut -c1 | tr a-z A-Z)$(printf %s "$PRODUCT_CODENAME" | cut -c2-)
  sed -e "s|@PRODUCT_NAME@|$PRODUCT_NAME|g" -e "s|@PRODUCT_ID@|$PRODUCT_ID|g" \
    -e "s|@PRODUCT_VERSION@|$PRODUCT_VERSION|g" -e "s|@PRODUCT_CODENAME@|$PRODUCT_CODENAME|g" \
    -e "s|@PRODUCT_CODENAME_CAP@|$codename_cap|g" -e "s|@VARIANT@|$VARIANT|g" \
    -e "s|@CHANNEL@|$CHANNEL|g" \
    templates/os-release.in > "$OUT/os-release"
}

# check_file <path> <required-keys> <optional-keys> <variant-keys> <VARIANT override>: parse
# <path> as plain KEY=value lines (comments, quotes; never sourced as shell, never executed)
# and enforce the D02.7 closed key set. Exits 2 naming the offending key/line on an unknown
# key, a missing required key, an unterminated quote, a reference to an undefined $VAR, or a
# bad value (among them: a PRODUCT_VERSION that is not X.Y.Z or X.Y.0-beta.N, a CHANNEL that
# is not one of CHANNELS, a beta version on another channel than beta). <variant-keys>: keys
# that may also appear as KEY_<variant>, for the variants listed in VARIANTS earlier in the
# file. <VARIANT override>: if not empty, the value checked in place of the file's VARIANT
# (the environment's, which wins at build time).
check_file() {
  f=$1 req=$2 opt=$3 vark=$4 envv=$5
  awk -v fname="$f" -v reqk="$req" -v optk="$opt" -v vark="$vark" -v envv="$envv" \
    -v channels="$CHANNELS" '
    BEGIN {
      n = split(reqk, a, " "); for (i = 1; i <= n; i++) { allowed[a[i]] = 1; required[a[i]] = 1 }
      n = split(optk, a, " "); for (i = 1; i <= n; i++) allowed[a[i]] = 1
    }
    # failed: END also runs after an exit, and must not add a second message to the first.
    function fail(msg) { printf "build.sh: check: %s\n", msg > "/dev/stderr"; close("/dev/stderr"); failed = 1; exit 2 }
    # variant_key(key): is key KEY_<variant> for a key of vark and a variant of VARIANTS?
    function variant_key(key,   ks, vs, nk, nv, i, j, v) {
      nk = split(vark, ks, " "); nv = split(seen["VARIANTS"], vs, " ")
      for (j = 1; j <= nv; j++) {
        v = vs[j]; gsub(/-/, "_", v)
        for (i = 1; i <= nk; i++) if (key == ks[i] "_" v) return 1
      }
      return 0
    }
    {
      t = $0
      sub(/^[ \t]+/, "", t); sub(/[ \t]+$/, "", t)
      if (t == "" || t ~ /^#/) next
      if (t !~ /^[A-Za-z_][A-Za-z0-9_]*=/) fail(fname ":" NR ": malformed line")
      eq = index(t, "=")
      key = substr(t, 1, eq - 1)
      val = substr(t, eq + 1)
      if (!(key in allowed) && !variant_key(key)) fail("unknown key " key " in " fname ":" NR)
      if (val ~ /^"/) {
        if (length(val) < 2 || substr(val, length(val)) != "\"") fail(fname ":" NR ": unterminated quote for " key)
        val = substr(val, 2, length(val) - 2)
      }
      rest = val
      while (match(rest, /\$[A-Za-z_][A-Za-z0-9_]*/)) {
        vn = substr(rest, RSTART + 1, RLENGTH - 1)
        if (!(vn in seen)) fail(fname ":" NR ": undefined variable $" vn " referenced by " key)
        rest = substr(rest, RSTART + RLENGTH)
      }
      if (key == "PRODUCT_ID" && val !~ /^[a-z][a-z0-9_-]*$/) fail(fname ":" NR ": bad value for PRODUCT_ID")
      if (key == "ALPINE_BRANCH" && val !~ /^v[0-9]+\.[0-9]+$/) fail(fname ":" NR ": bad value for ALPINE_BRANCH")
      if ((key == "BOOT_TRIES" || key == "IMAGE_SERIAL") && val !~ /^[0-9]+$/) fail(fname ":" NR ": bad value for " key)
      if (key == "VARIANTS" && val !~ /^[a-z][a-z0-9-]*( [a-z][a-z0-9-]*)*$/) fail(fname ":" NR ": bad value for VARIANTS")
      if (key == "PRODUCT_VERSION" && val !~ /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$/ \
          && val !~ /^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.0-beta\.[1-9][0-9]*$/)
        fail(fname ":" NR ": bad value for PRODUCT_VERSION \"" val "\" (want X.Y.Z or X.Y.0-beta.N)")
      if (key == "CHANNEL" && (index(" " channels " ", " " val " ") == 0 || val ~ / / || val == ""))
        fail("unknown CHANNEL \"" val "\" in " fname ":" NR " (valid: " channels ")")
      if (key == "VARIANT") {
        from = fname ":" NR
        if (envv != "") { val = envv; from = "the environment" }
        if (index(" " seen["VARIANTS"] " ", " " val " ") == 0 || val ~ / /)
          fail("unknown VARIANT \"" val "\" in " from " (valid: " seen["VARIANTS"] ")")
      }
      if (key in required && val == "") fail(fname ":" NR ": empty value for " key)
      seen[key] = val
      have[key] = 1
    }
    END {
      if (failed) exit 2
      n = split(reqk, a, " ")
      for (i = 1; i <= n; i++) if (!(a[i] in have)) fail("missing key " a[i] " in " fname)
      if (seen["PRODUCT_VERSION"] ~ /-beta\./ && seen["CHANNEL"] != "beta")
        fail("PRODUCT_VERSION \"" seen["PRODUCT_VERSION"] "\" in " fname " is a beta version: CHANNEL must be beta, not \"" seen["CHANNEL"] "\"")
    }
  ' "$f"
}

# check_recipe <recipe file> <user file>: validate the recipe file (required) and, if it is
# there, the user file (D02.7) against their closed key sets. Pure POSIX awk, no docker/apk
# needed; neither file is sourced here. Returns 2 at the first problem, also where the
# caller's `set -e` does not apply (inside an && list).
check_recipe() {
  [ -f "$1" ] || die "no such file: $1" 2
  check_file "$1" "$RECIPE_REQUIRED" "$RECIPE_OPTIONAL" "$VARIANT_KEYS PACKAGES" "$VARIANT_ENV" || return 2
  if [ -f "$2" ]; then check_file "$2" "" "$USER_KEYS" "" "" || return 2; fi
}

# check: the `check` subcommand. RECIPE_CONF/USER_CONF env overrides let the done-check
# point at temporary copies.
check() {
  check_recipe "${RECIPE_CONF:-recipe.conf}" "${USER_CONF:-user.conf}" || return 2
  echo "check: ok"
}

# fetch_apk_static <dest-dir>: fetch apk-tools-static of the pinned branch and extract
# apk.static into <dest-dir>/sbin. Verified against our pinned Alpine keys (D09.9), never the
# build container's own /etc/apk/keys: F13, retry the fetch up to 3 times (transient Alpine
# CDN DNS failures).
fetch_apk_static() {
  dest=$1
  repo="$ALPINE_MIRROR/$ALPINE_BRANCH/main"
  n=0
  while true; do
    n=$((n + 1))
    apk fetch --no-cache --keys-dir "$ALPINE_KEYS_DIR" --repository "$repo" -o "$dest" apk-tools-static \
      >/dev/null 2>"$OUT/.fetch.err" && break
    [ "$n" -ge 3 ] && { cat "$OUT/.fetch.err" >&2; die "apk fetch apk-tools-static failed after 3 tries (F13)"; }
    echo "build.sh: apk fetch apk-tools-static failed, retrying ($n/3)" >&2
  done
  rm -f "$OUT/.fetch.err"
  tar -xzf "$dest"/apk-tools-static-*.apk -C "$dest" 2>/dev/null || true
  [ -x "$dest/sbin/apk.static" ] || die "apk.static not found"
}

# resolve_set <APK> <stubd> <out-file>: run apk --simulate against the pinned Alpine repos
# plus the local stub repo, parse the planned installs, fetch each resolved .apk and sha256
# it, and write sorted "name version sha256" lines (no header) to <out-file>. Shared by
# lock (writes recipe.lock) and rootfs (checks recipe.lock has not drifted, D02.6/D09.9).
resolve_set() {
  APK=$1 stubd=$2 outfile=$3
  repo="$ALPINE_MIRROR/$ALPINE_BRANCH/main"
  comm_repo="$ALPINE_MIRROR/$ALPINE_BRANCH/community"

  simroot=$OUT/.locksim; rm -rf "$simroot"; mkdir -p "$simroot"
  "$APK" --root "$simroot" --keys-dir "$stubd/keys" --no-cache \
    --repository "$stubd/repo/pkg" --repository "$repo" --arch "$ARCH" --initdb add >/dev/null
  sim=$OUT/.lock.sim
  "$APK" --root "$simroot" --keys-dir "$stubd/keys" --no-cache \
    --repository "$stubd/repo/pkg" --repository "$repo" --repository "$comm_repo" \
    --arch "$ARCH" --simulate add $PACKAGES "$PRODUCT_ID-initramfs-stub" "linux-$KERNEL_FLAVOR" \
    > "$sim" 2>&1 || { cat "$sim" >&2; die "apk --simulate failed"; }

  # "( N/M) Installing name (version)" -> "name version", excluding the local stub package
  # (it has no upstream .apk to pin or hash, and carries no version that matters).
  fetchlist=$OUT/.lock.fetch
  awk -v stub="$PRODUCT_ID-initramfs-stub" '
    /Installing/ {
      sub(/^\([^)]*\) Installing /, "")
      name = $1; ver = $2; gsub(/[()]/, "", ver)
      if (name != stub) print name "=" ver
    }
  ' "$sim" | sort > "$fetchlist"

  fetchd=$OUT/.lock.apks; rm -rf "$fetchd"; mkdir -p "$fetchd"
  "$APK" --keys-dir "$stubd/keys" --no-cache --repository "$repo" --repository "$comm_repo" \
    --arch "$ARCH" fetch -o "$fetchd" $(cat "$fetchlist") >/dev/null

  {
    while IFS='=' read -r name ver; do
      apk=$(ls "$fetchd/$name-$ver".apk 2>/dev/null) || die "fetched apk missing for $name-$ver"
      sum=$(sha256sum "$apk" | cut -d' ' -f1)
      echo "$name $ver $sum"
    done < "$fetchlist" | LC_ALL=C sort
  } > "$outfile"
  rm -rf "$simroot" "$sim" "$fetchlist" "$fetchd"
}

# write_lock <set-file>: prepend the recipe.lock header to a resolve_set output and write it.
write_lock() {
  {
    echo "# recipe.lock: generated by ./build.sh lock. Do not edit by hand."
    echo "# branch=$ALPINE_BRANCH mirror=$ALPINE_MIRROR arch=$ARCH"
    cat "$1"
  } > "${LOCK_FILE:-recipe.lock}"
}

# lock: resolve the full package set $PACKAGES + the initramfs stub + the kernel would pull
# in, against the pinned branch/mirror, and write it to recipe.lock (D02.6): sorted, one
# "name version sha256" line per package, header with the branch/mirror, no timestamp so two
# runs are byte-identical. Needs the alpine:$ALPINE_BRANCH container (apk --simulate). This
# is the only subcommand allowed to update recipe.lock.
lock() {
  mkdir -p "$OUT"
  verify_alpine_keys
  apk add --no-cache xz >/dev/null || return 1
  tools=$OUT/.locktools; rm -rf "$tools"; mkdir -p "$tools"
  fetch_apk_static "$tools"
  APK=$tools/sbin/apk.static

  stubd=$PWD/$OUT/.lockstub
  build_stub_repo "$stubd"

  setfile=$OUT/.lock.set
  resolve_set "$APK" "$stubd" "$setfile"
  write_lock "$setfile"
  rm -rf "$stubd" "$setfile" "$tools"
  echo "wrote ${LOCK_FILE:-recipe.lock} ($(($(wc -l < "${LOCK_FILE:-recipe.lock}") - 2)) packages)"
}

efi() {
  [ -f "$OUT/initrd.img" ] && [ -f "$OUT/kernel/vmlinuz" ] || rootfs
  apk add --no-cache ukify systemd-efistub >/dev/null || return 1
  rm -f "$OUT/$PRODUCT_ID.efi"
  render_os_release
  ukify build --linux "$OUT/kernel/vmlinuz" --initrd "$OUT/initrd.img" \
    --cmdline "$CMDLINE" --os-release "@$OUT/os-release" \
    --output "$OUT/$PRODUCT_ID.efi"
  echo "built $OUT/$PRODUCT_ID.efi"
}

iso() {
  [ -f "$OUT/$PRODUCT_ID.efi" ] || { rootfs && efi; }
  apk add --no-cache xorriso mtools dosfstools >/dev/null || return 1
  esp=$OUT/.esp.img
  # Volume label: uppercased PRODUCT_ID, truncated to the 11 chars FAT allows.
  label=$(printf %s "$PRODUCT_ID" | tr a-z A-Z | cut -c1-11)
  # FAT ESP sized to fit the UKI (+ 4 MiB for FAT metadata, rounded up to MiB).
  kb=$(( ($(stat -c %s "$OUT/$PRODUCT_ID.efi") / 1024 / 1024 + 5) * 1024 ))
  rm -f "$esp" "$OUT/$PRODUCT_ID.iso"
  mkfs.vfat -C -n "$label" "$esp" "$kb" >/dev/null
  mmd -i "$esp" ::EFI ::EFI/BOOT
  mcopy -i "$esp" "$OUT/$PRODUCT_ID.efi" ::EFI/BOOT/BOOTX64.EFI
  # UEFI only: El Torito EFI entry + the same ESP as a GPT partition (hybrid, dd-able).
  tree=$OUT/.isotree; rm -rf "$tree"; mkdir -p "$tree"
  mkdir -p "$tree/EFI"; cp "$esp" "$tree/EFI/esp.img"
  xorriso -as mkisofs -V "$label" -o "$OUT/$PRODUCT_ID.iso" \
    -eltorito-platform efi -e EFI/esp.img -no-emul-boot -isohybrid-gpt-basdat \
    "$tree" >/dev/null 2>&1 || die "xorriso failed"
  rm -rf "$esp" "$tree"
  echo "built $OUT/$PRODUCT_ID.iso"
}

# sbom: write out/<PRODUCT_ID>.cdx.json, the CycloneDX 1.5 SBOM of the image (D09.9, T09.3):
# the installed apk packages of out/rootfs and the crates of cli/ and views/. The generator
# is scripts/sbom; it needs the rootfs and out/local.lock of the same build. For another
# variant than the recipe's own all of this is under out/<variant>/, and the generator is
# told that variant's lock files and kernel one by one: left to itself it reads recipe.conf
# and takes the recipe's own.
sbom() {
  { [ -f "$OUT/rootfs/lib/apk/db/installed" ] && [ -f "$OUT/local.lock" ]; } || rootfs || return 1
  LOCK_FILE=${LOCK_FILE:-recipe.lock} LOCAL_LOCK=$OUT/local.lock KERNEL_FLAVOR=$KERNEL_FLAVOR \
    sh scripts/sbom "$OUT/rootfs" "$OUT/$PRODUCT_ID.cdx.json"
}

# views: run the unit tests, then build the static musl vw into out/bin/.
views() {
  apk add --no-cache rust cargo >/dev/null || return 1
  export CARGO_TARGET_DIR=/tmp/views-target RUSTFLAGS="-C target-feature=+crt-static"
  # The target is named even though it is the host's: RUSTFLAGS then apply to vw only.
  # Without it the procedural macros of the TUI dependencies would be built static too,
  # which the compiler refuses ("cannot produce proc-macro").
  views_target=$(rustc -vV | sed -n 's/^host: //p')
  [ -n "$views_target" ] || return 1
  (cd views && cargo test --release --target "$views_target" \
    && cargo build --release -p vw --target "$views_target") || return 1
  # Checked by hand, as is every step here: called as `views || ...`, errexit is off.
  mkdir -p "$OUT/bin" || return 1
  install -m 755 "$CARGO_TARGET_DIR/$views_target/release/vw" "$OUT/bin/vw" || return 1
  echo "built $OUT/bin/vw"
}

# cli: run the unit tests, then build the static musl rang/ao binaries into out/bin/.
# PRODUCT_ID goes to the compiler: `ao` names its state directories after it, also on the
# installed system, whose own os-release does not carry it (T05.2).
cli() {
  apk add --no-cache rust cargo >/dev/null || return 1
  export CARGO_TARGET_DIR=/tmp/cli-target RUSTFLAGS="-C target-feature=+crt-static" PRODUCT_ID
  (cd cli && cargo test --release && cargo build --release) || return 1
  # Checked by hand, as is every step here: called as `cli || ...`, errexit is off.
  mkdir -p "$OUT/bin" || return 1
  install -m 755 "$CARGO_TARGET_DIR/release/rang" "$OUT/bin/rang" || return 1
  install -m 755 "$CARGO_TARGET_DIR/release/ao" "$OUT/bin/ao" || return 1
  echo "built $OUT/bin/rang $OUT/bin/ao"
}

# os-verify: run the unit tests, then build the static musl os-verify (T09.1). It is the same
# binary for every variant, so it always goes to out/bin/os-verify, whatever VARIANT is.
# os-verify is not in the image yet (its first users are the release tooling and the USB
# writer), so `all` does not build it and verify/Cargo.lock is not in the SBOM's list.
# --locked: its one registry crate must be exactly what verify/Cargo.lock pins (version
# and checksum), or the build stops.
# Not to be confused with `./build.sh verify`, the reproducible-build check (T02.2).
# Every step is checked by hand: the function is called as `os_verify || rc=$?`, and in
# such a list the shell's errexit is off. The binary of an earlier build is removed before
# anything else, and the new one is put in place by a rename, so whatever fails, a test
# that runs afterwards finds either this build's os-verify or none.
os_verify() {
  rm -f out/bin/os-verify out/bin/os-verify.new || return 1
  apk add --no-cache rust cargo >/dev/null || return 1
  export CARGO_TARGET_DIR=/tmp/os-verify-target RUSTFLAGS="-C target-feature=+crt-static"
  (cd verify && cargo test --release --locked && cargo build --release --locked) || return 1
  mkdir -p out/bin || return 1
  if ! install -m 755 "$CARGO_TARGET_DIR/release/os-verify" out/bin/os-verify.new \
    || ! mv -f out/bin/os-verify.new out/bin/os-verify; then
    rm -f out/bin/os-verify.new
    return 1
  fi
  echo "built out/bin/os-verify"
}

# prune_modules <rootfs> <kver>: keep only the modules matching $MODULES_LIST (plus their
# modules.dep dependencies), store them decompressed, regenerate the module indexes.
prune_modules() {
  md=$1/lib/modules/$2; keepf=$PWD/$OUT/.mod.keep
  command -v depmod >/dev/null || apk add --no-cache kmod >/dev/null
  # Globs -> awk regexes over the module name ('-' and '_' equivalent).
  sed -e 's/[[:space:]]*#.*//' -e '/^[[:space:]]*$/d' "$MODULES_LIST" \
    | tr - _ | sed -e 's/[.]/[.]/g' -e 's/[*]/.*/g' -e 's/?/./g' -e 's/^/^(/' -e 's/$/)$/' > "$OUT/.mod.pat"
  total=$(wc -l < "$md/modules.dep")
  awk -v patf="$OUT/.mod.pat" '
    BEGIN { while ((getline l < patf) > 0) pat[++np] = l }
    { sub(/:$/, "", $1); f = $1; n = f; sub(/.*\//, "", n); sub(/[.]ko.*/, "", n); gsub(/-/, "_", n)
      file[NR] = f; nm[NR] = n; $1 = ""; deps[NR] = $0 }
    END {
      for (i = 1; i <= NR; i++)
        for (j = 1; j <= np; j++) if (nm[i] ~ pat[j]) { keep[file[i]] = 1; break }
      do { ch = 0
        for (i = 1; i <= NR; i++) if (file[i] in keep) { m = split(deps[i], d, " ")
          for (k = 1; k <= m; k++) if (!(d[k] in keep)) { keep[d[k]] = 1; ch = 1 } }
      } while (ch)
      for (f in keep) print f
    }' "$md/modules.dep" | sort > "$keepf"
  (cd "$md" && find kernel -type f -name '*.ko*' | sort | comm -23 - "$keepf" | xargs rm -f)
  (cd "$md" && for f in $(cat "$keepf"); do
     case $f in *.gz) gzip -dc "$f" > "${f%.gz}" && rm -f "$f" ;; esac; done)
  find "$md/kernel" -type d -empty -delete
  rm -f "$md"/modules.*.bin "$md"/modules.dep "$md"/modules.alias "$md"/modules.symbols "$md"/modules.devname
  depmod -b "$1" "$2"
  echo "modules: kept $(wc -l < "$keepf") of $total ($(du -sm "$md" | cut -f1) MB)"
  rm -f "$OUT/.mod.pat" "$keepf"
}

# build_stub_repo <dir>: build a tiny, locally-signed apk package, empty except for
# provides="initramfs-generator", and leave it signed in <dir>/repo (an apk --repository
# directory) with its trust key in <dir>/keys. linux-* hard-depends on the virtual
# "initramfs-generator" (mkinitfs); the initramfs is built by this script, so mkinitfs is
# dead weight. Installing this stub ahead of linux-* satisfies that dependency without it,
# and keeps the apk database fully consistent (no hand-edited D: lines, F8).
build_stub_repo() {
  sd=$1; stub=$PRODUCT_ID-initramfs-stub
  [ -d /etc/apk/keys ] || die "no /etc/apk/keys"
  rm -rf "$sd"; mkdir -p "$sd/key" "$sd/pkg/$stub"
  apk add --no-cache abuild >/dev/null || return 1
  # Build-time-only signing key (not the image's, not committed): generated fresh per
  # build under $OUT and discarded by the caller once the rootfs is done.
  home=$HOME; export HOME=$sd/key BOOTSTRAP=nobuildbase
  abuild-keygen -a -n >/dev/null 2>&1
  pub=$(ls "$HOME"/.config/abuild/*.rsa.pub 2>/dev/null || ls "$HOME"/.abuild/*.rsa.pub)
  # abuild signs the local index with this key; apk must already trust it to build the
  # index at all, so install it system-wide for the duration of the build, then drop it.
  cp "$pub" /etc/apk/keys/
  cat > "$sd/pkg/$stub/APKBUILD" <<EOF
pkgname=$stub
pkgver=1
pkgrel=0
pkgdesc="Empty local provider of initramfs-generator (this image's initramfs is built by build.sh, mkinitfs is not wanted)"
url="https://localhost/$PRODUCT_ID"
arch="noarch"
license="MIT"
depends=""
makedepends=""
provides="initramfs-generator"
options="!check !fhs !spdx"
package() {
	mkdir -p "\$pkgdir"
}
EOF
  ( cd "$sd/pkg/$stub" && REPODEST="$sd/repo" abuild -F checksum \
    && REPODEST="$sd/repo" abuild -F -r >/dev/null )
  export HOME=$home
  # The stub repo's keys-dir is our pinned Alpine keys (D09.9) plus the fresh per-build stub
  # key, never the container's own /etc/apk/keys: this is the --keys-dir every apk.static
  # call for Alpine packages uses from here on.
  mkdir -p "$sd/keys"; cp "$ALPINE_KEYS_DIR"/*.rsa.pub "$sd/keys/"; cp "$pub" "$sd/keys/"
  rm -f "/etc/apk/keys/$(basename "$pub")"
}

rootfs() {
  mkdir -p "$OUT"
  verify_alpine_keys
  apk add --no-cache zstd xz cpio tar >/dev/null || return 1
  tools=$OUT/.tools; rm -rf "$tools"; mkdir -p "$tools"
  # apk-tools-static of the pinned branch, verified against our pinned keys (D09.9), not the
  # build container's own /etc/apk/keys.
  fetch_apk_static "$tools"
  APK=$tools/sbin/apk.static
  repo="$ALPINE_MIRROR/$ALPINE_BRANCH/main"

  stubd=$PWD/$OUT/.stub
  build_stub_repo "$stubd"

  # Lockfile enforcement (D09.9/T09.2): resolve the package set the same way `lock` does and
  # fail if it differs from recipe.lock - name, version or sha256 - before installing
  # anything. `./build.sh lock` is the only normal way to update the lockfile; LOCK_UPDATE=1
  # regenerates it here instead of failing (documented in README.md).
  setfile=$OUT/.rootfs.set
  resolve_set "$APK" "$stubd" "$setfile"
  lock_file=${LOCK_FILE:-recipe.lock}
  [ -f "$lock_file" ] || die "no $lock_file - run ./build.sh lock first"
  wantedfile=$OUT/.rootfs.wanted
  tail -n +3 "$lock_file" > "$wantedfile"
  if ! cmp -s "$wantedfile" "$setfile"; then
    if [ "${LOCK_UPDATE:-}" = 1 ]; then
      echo "build.sh: LOCK_UPDATE=1: regenerating $lock_file from the resolved package set" >&2
      write_lock "$setfile"
    else
      echo "build.sh: recipe.lock drift - resolved package set differs from $lock_file:" >&2
      diff -u "$wantedfile" "$setfile" >&2 || true
      rm -f "$setfile" "$wantedfile"
      die "recipe.lock is stale; run ./build.sh lock to update it (or LOCK_UPDATE=1 to regenerate it here)"
    fi
  fi
  rm -f "$setfile" "$wantedfile"

  # out/local.lock describes the rootfs it was written with: it goes when the rootfs goes.
  rm -rf "$OUT/rootfs" "$OUT/local.lock"; mkdir -p "$OUT/rootfs"
  apkr() { "$APK" --root "$OUT/rootfs" --keys-dir "$stubd/keys" --no-cache \
    --repository "$stubd/repo/pkg" \
    --repository "$repo" --repository "$ALPINE_MIRROR/$ALPINE_BRANCH/community" \
    --arch "$ARCH" "$@"; }
  apkr --initdb add $PACKAGES "$PRODUCT_ID-initramfs-stub" "linux-$KERNEL_FLAVOR"
  # out/local.lock (T09.3): the stub is installed in the image but was built here, not
  # fetched, so recipe.lock has no line for it. Same "name version sha256" format, for the
  # SBOM, which lists every installed package with the SHA-256 of its .apk. Every step is
  # checked: this function runs with errexit off (it is called as `rootfs || rc=$?`).
  stub=$PRODUCT_ID-initramfs-stub
  stubapk=$(find "$stubd/repo" -name "$stub-*.apk") || die "cannot search $stubd/repo"
  [ -f "$stubapk" ] || die "expected exactly one $stub .apk in $stubd/repo"
  stubver=$(basename "$stubapk" .apk) || die "cannot name $stubapk"
  stubver=${stubver#"$stub"-}
  stubsum=$(sha256sum "$stubapk") || die "cannot hash $stubapk"
  printf '%s\n' "# local.lock: generated by ./build.sh rootfs. The .apk files this build made itself." \
    "$stub $stubver ${stubsum%% *}" > "$OUT/local.lock" || die "cannot write $OUT/local.lock"
  rm -rf "$stubd"

  # Kernel: keep modules in the rootfs, move vmlinuz out (it goes into the UKI, not the cpio).
  r=$OUT/rootfs
  kver=$(ls "$r/lib/modules" | head -n1)
  [ -n "$kver" ] || die "no kernel modules installed"
  mkdir -p "$OUT/kernel"; rm -f "$OUT"/kernel/vmlinuz
  mv "$r"/boot/vmlinuz-* "$OUT/kernel/vmlinuz"
  echo "$kver" > "$OUT/kernel/version"
  rm -rf "$r/boot"
  prune_modules "$r" "$kver"

  cp -a overlay/. "$OUT/rootfs/"
  # Overlay files keep the host uid with cp -a; in the image that uid can be DEFAULT_USER
  # (1000), which would own /etc, /usr/bin and /init (F15). Everything from the overlay is root's.
  (cd overlay && find . -print) | while IFS= read -r p; do chown -h 0:0 "$OUT/rootfs/$p" || return 1; done
  # @DEFAULT_USER@ placeholders: the recipe's default user name (D04.7, T04.10).
  sed -i "s|@DEFAULT_USER@|$DEFAULT_USER|g" "$OUT/rootfs/etc/init.d/os-data" \
    "$OUT/rootfs/etc/init.d/os-session" \
    "$OUT/rootfs/usr/libexec/os/shell" "$OUT/rootfs/usr/libexec/os/agent-placeholder"

  # DEFAULT_USER account (D03.4, T08.8): uid 1000, shell /bin/sh, home /home/$DEFAULT_USER,
  # groups wheel/audio/video/render/netdev (no "input": D03.4). No installer exists yet to
  # create this at install time, so it is baked in at build time instead. Password: locked
  # (no valid hash) - there is no UI yet to set one, and the only logins before T08.1 are the
  # os.test=1-gated debug consoles, which never go through password auth.
  for g in wheel render netdev; do
    chroot "$OUT/rootfs" /bin/busybox addgroup -S "$g" >/dev/null 2>&1 || true
  done
  chroot "$OUT/rootfs" /bin/busybox adduser -D -H -h "/home/$DEFAULT_USER" -s /bin/sh -u 1000 "$DEFAULT_USER"
  for g in wheel audio video render netdev; do
    chroot "$OUT/rootfs" /bin/busybox addgroup "$DEFAULT_USER" "$g" >/dev/null 2>&1 || true
  done
  sed -i "s/^$DEFAULT_USER:[^:]*:/$DEFAULT_USER:!:/" "$OUT/rootfs/etc/shadow"

  cli || { echo "build.sh: cli build failed" >&2; return 1; }
  install -m 755 "$OUT/bin/rang" "$OUT/rootfs/usr/bin/rang" || return 1
  install -m 755 "$OUT/bin/ao" "$OUT/rootfs/usr/bin/ao" || return 1
  # ao-priv (T05.2): the root half of `ao add|try|rm` is the same binary under a second
  # name. The installer copies both onto the installed system.
  ln -sf /usr/bin/ao "$OUT/rootfs/usr/libexec/os/ao-priv" || return 1
  # apps-sysroot.conf (T05.9, D05.2): tells `ao --app` the mirror/branch to bootstrap
  # /data/apps/sysroot from, same as the core's recipe.conf.
  mkdir -p "$OUT/rootfs/etc/os"
  sed -e "s|@ALPINE_MIRROR@|$ALPINE_MIRROR|g" -e "s|@ALPINE_BRANCH@|$ALPINE_BRANCH|g" \
    templates/apps-sysroot.conf.in > "$OUT/rootfs/etc/os/apps-sysroot.conf"
  views || { echo "build.sh: views build failed" >&2; return 1; }
  install -m 755 "$OUT/bin/vw" "$OUT/rootfs/usr/bin/vw" || return 1
  render_os_release
  printf '%s\n' "$HOSTNAME" > "$OUT/rootfs/etc/hostname"
  cp "$OUT/os-release" "$OUT/rootfs/etc/os-release"
  ln -sf /bin/busybox "$OUT/rootfs/sbin/init" 2>/dev/null || true
  chmod 755 "$OUT/rootfs/init"
  # OpenRC: the services of each runlevel come from the recipe (per variant, D03.1).
  for sv in $SERVICES_SYSINIT; do enable sysinit "$sv"; done
  for sv in $SERVICES_BOOT; do enable boot "$sv"; done
  for sv in $SERVICES_DEFAULT; do enable default "$sv"; done
  rm -rf "$r"/usr/share/man "$r"/usr/share/doc "$r"/usr/share/info "$r"/usr/include "$r"/usr/src
  rm -rf "$OUT/rootfs/var/cache/apk"/* "$OUT/rootfs/lib/apk/db/scripts.tar" 2>/dev/null || true

  (cd "$OUT/rootfs" && find . -mindepth 1 | sed 's|^\./||' | sort | cpio -o -H newc --quiet) \
    | $INITRD_COMPRESS > "$OUT/initrd.img"
  rm -rf "$tools"
  echo "built $OUT/initrd.img"
}

if [ "$CMD" = "" ]; then die "usage: $0 {check|lock|rootfs|efi|iso|sbom|all|views|cli|os-verify}" 2; fi
case "$CMD" in
  check|lock|rootfs|efi|iso|sbom|all|views|cli|os-verify) ;;
  *) die "unknown subcommand: $CMD" 2 ;;
esac

# check is pure POSIX awk/sh over the recipe files: no apk, no alpine image needed.
if [ "$CMD" = check ]; then check; exit $?; fi

# Every other command builds from recipe.conf (and user.conf): they must pass the same
# checks first, so a mistyped key or value stops the build here instead of being ignored.
check_recipe recipe.conf user.conf || exit 2
select_variant

if ! in_alpine; then
  command -v docker >/dev/null || die "docker not found"
  # SOURCE_DATE_EPOCH passes through when it is set (the SBOM's only timestamp, T09.3).
  exec docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -e VARIANT="$VARIANT" \
    -e SOURCE_DATE_EPOCH \
    -v "$PWD":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh /src/build.sh "$CMD"
fi

rc=0
case "$CMD" in
  rootfs) rootfs || rc=$? ;;
  efi) efi || rc=$? ;;
  iso) iso || rc=$? ;;
  views) views || rc=$? ;;
  cli) cli || rc=$? ;;
  os-verify) os_verify || rc=$? ;;
  lock) lock || rc=$? ;;
  sbom) sbom || rc=$? ;;
  all) { check && rootfs && efi && iso && sbom; } || rc=$? ;;
esac
if [ -n "${HOST_UID:-}" ]; then chown -R "$HOST_UID:$HOST_GID" out 2>/dev/null || true; fi
exit $rc
