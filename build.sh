#!/bin/sh
# OS builder. Usage: [VARIANT=<variant>] [TEST_IMAGE=1] ./build.sh {check|lock|rootfs|efi|iso|sbom|all|verify|verify-root|views|cli|cli-tests|os-verify|guest-check|rollback-check|wallpaper}
# Off Alpine it re-runs itself inside Docker alpine:$ALPINE_BRANCH (no --privileged).
set -eu
cd "$(dirname "$0")"
SELF=$PWD/$(basename "$0")
VARIANT_ENV=${VARIANT:-}
. ./recipe.conf
OUT=out
CMD=${1:-}

# die <message> [<exit code>]
die() { echo "build.sh: $1" >&2; exit "${2:-1}"; }

# T09.11: only an explicit build flag may produce an image with serial root autologin.
# Do not silently interpret a misspelled value as either mode.
TEST_IMAGE=${TEST_IMAGE-0}
case "$TEST_IMAGE" in
  0|1) ;;
  *) die "TEST_IMAGE must be 0 (release, default) or 1 (test)" 2 ;;
esac
export TEST_IMAGE

# D02.6: the build is reproducible. Everything it installs, in the image and in the build
# container, is named in a lock file with the SHA-256 of its .apk:
#   - the image's packages in the variant's lock (LOCK_FILE, recipe.conf);
#   - the build tools below, all they depend on and the packages the container image came
#     with in TOOLS_LOCK, one file for every variant. They decide bytes of the image too: the EFI stub and ukify (the UKI), rust
#     and cargo (rang, ao, vw), cpio and xz (the initramfs), busybox (its depmod writes
#     the module indexes, and its sed, awk and find run all through this script),
#     squashfs-tools and cryptsetup (its veritysetup; the network pack).
# `./build.sh lock` writes both, and WIFI_TEST_LOCK: the access point of test/wifi.sh, which no
# image holds. The downloaded .apk files are kept in APK_CACHE, shared by the variants; a file
# there is used only if its SHA-256 is the lock's.
BUILD_TOOLS="abuild apk-tools-static busybox cargo cpio cryptsetup dosfstools minisign mtools rust squashfs-tools systemd-efistub tar ukify xorriso xz zstd"
TOOLS_LOCK=recipe/tools.lock
WIFI_TEST_PACKAGES="hostapd dnsmasq iw"
WIFI_TEST_LOCK=test/wifi.lock
APK_CACHE=out/.cache/apk

in_alpine() { [ -f /etc/alpine-release ]; }

# D09.9: the only Alpine signing keys the build trusts. Never the build container's own
# /etc/apk/keys (unreviewed input baked into the alpine:$ALPINE_BRANCH image) - every
# apk/apk.static invocation below that reads the mirror or an Alpine package passes
# --keys-dir "$ALPINE_KEYS_DIR" instead. The one other keys-dir is make_repo's, for the
# index of a local repository of files that were checked against these keys first.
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
  # `|| [ -n ... ]`: the last line counts with or without a final newline.
  while read -r want_sum keyid || [ -n "$want_sum" ]; do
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
RECIPE_REQUIRED="PRODUCT_NAME PRODUCT_ID PRODUCT_VERSION CHANNEL PRODUCT_CODENAME DEFAULT_USER ALPINE_BRANCH ALPINE_MIRROR ARCH VARIANTS VARIANT KERNEL_FLAVOR HOSTNAME PACKAGES SERVICES_SYSINIT SERVICES_BOOT SERVICES_DEFAULT CMDLINE MODULES_LIST OVERLAYS INITRD_COMPRESS"
RECIPE_OPTIONAL="FIRMWARE_GROUPS BOOT_TRIES IMAGE_SERIAL LOCK_FILE NET_PACK_MODULES NET_PACK_PACKAGES NET_PACK_LOCK"
VARIANT_KEYS="KERNEL_FLAVOR MODULES_LIST OVERLAYS LOCK_FILE SERVICES_SYSINIT SERVICES_BOOT SERVICES_DEFAULT INITRD_COMPRESS NET_PACK_MODULES NET_PACK_PACKAGES NET_PACK_LOCK"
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

# zone_names <zoneinfo directory>: every time zone, a line each: name, a tab, the code of its
# country, a tab, the country; the two are empty for a name that is another one's or no country's.
# In the order of zone.tab, which puts the main zone of nearly every country first.
zone_names() {
  [ -s "$1/zone.tab" ] && [ -s "$1/iso3166.tab" ] && [ -f "$1/UTC" ] || return 1
  (cd "$1" && find . -type f -o -type l) | sed -n 's|^\./\([A-Z].*\)$|\1|p' | grep -vx Factory | LC_ALL=C sort |
    awk -F '\t' '
      /^#/ { next }
      FILENAME ~ /iso3166/ { name[$1] = $2; next }
      FILENAME ~ /zone\.tab$/ { row[++n] = $3; code[$3] = $1; next }
      { there[$1]; other[++m] = $1 }
      END {
        for (i = 1; i <= n; i++) if (row[i] in there) print row[i] "\t" code[row[i]] "\t" name[code[row[i]]]
        for (i = 1; i <= m; i++) if (!(other[i] in code)) print other[i] "\t\t"
      }' "$1/iso3166.tab" "$1/zone.tab" -
}

# desktop_packages: what an installed system needs for the desktop (T08.22), a package per line:
# those of the variant without what core-hw has and without greetd, which the installer gives
# every system for its login and which must stay when the desktop goes.
desktop_packages() {
  for p in $PACKAGES_desktop; do
    case " $PACKAGES_core_hw greetd " in *" $p "*) ;; *) echo "$p" ;; esac
  done
}

# desktop_services: the services of the desktop in the default runlevel (F138), a service per
# line: those the desktop variant has beyond what core-hw enables, which the installer enables
# on every installed system anyway. `ao` and the installer turn them on with the desktop and
# off when it goes.
desktop_services() {
  for s in $SERVICES_DEFAULT_desktop; do
    case " $SERVICES_DEFAULT_core_hw " in *" $s "*) ;; *) echo "$s" ;; esac
  done
}

# build_id: what this tree is, for BUILD_ID of os-release (T11.5): the commit, followed by
# -dirty if anything in the tree is not as that commit has it, or "unknown" where there is no
# git, or only that of a directory above this one. Like the time (need_epoch) it is worked
# out off Alpine and handed over.
build_id() {
  id=$(git rev-parse HEAD 2>/dev/null) && up=$(git rev-parse --show-prefix) && [ -z "$up" ] || { echo unknown; return; }
  changes=$(git --no-optional-locks status --porcelain --untracked-files=normal) && [ -z "$changes" ] || id=$id-dirty
  echo "$id"
}

# render_os_release: fill templates/os-release.in from the recipe, the build's one
# timestamp (need_epoch) and build_id into out/os-release.
render_os_release() {
  mkdir -p "$OUT"
  # Capitalized codename for PRETTY_NAME, e.g. betta -> Betta.
  codename_cap=$(printf %s "$PRODUCT_CODENAME" | cut -c1 | tr a-z A-Z)$(printf %s "$PRODUCT_CODENAME" | cut -c2-)
  sed -e "s|@PRODUCT_NAME@|$PRODUCT_NAME|g" -e "s|@PRODUCT_ID@|$PRODUCT_ID|g" \
    -e "s|@PRODUCT_VERSION@|$PRODUCT_VERSION|g" -e "s|@PRODUCT_CODENAME@|$PRODUCT_CODENAME|g" \
    -e "s|@PRODUCT_CODENAME_CAP@|$codename_cap|g" -e "s|@VARIANT@|$VARIANT|g" \
    -e "s|@CHANNEL@|$CHANNEL|g" -e "s|@BUILD_DATE@|$EPOCH|g" \
    -e "s|@BUILD_ID@|${BUILD_ID:-$(build_id)}|g" \
    templates/os-release.in > "$OUT/os-release"
}

# login_text <etc>: what a text login shows (F93), before it asks (issue; \n is the name of the
# machine and \l the terminal, for getty) and after it (motd). In place of the texts of the
# base packages, whose advice does not hold here. The installer copies both files.
login_text() {
  pretty=$(. "$OUT/os-release" && printf %s "$PRETTY_NAME") && [ -n "$pretty" ] || return 1
  printf '%s on \\n (\\l)\n\n' "$pretty" > "$1/issue" &&
    printf '%s\n"rang --help" lists what the system can do.\n\n' "$pretty" > "$1/motd" &&
    chmod 644 "$1/issue" "$1/motd"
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
      if (key == "CMDLINE" && index(val, "os.test"))
        fail(fname ":" NR ": os.test is reserved for TEST_IMAGE=1, not CMDLINE")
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

# need_epoch: the build's one timestamp (D02.6). SOURCE_DATE_EPOCH if the caller gave one,
# else the time of the commit being built; the side of this script that runs off Alpine
# works it out (the container has no git) and hands it over in BUILD_EPOCH. Every tool that
# writes a time into an artifact reads it from SOURCE_DATE_EPOCH, exported here. The SBOM
# is the exception (T09.3): its timestamp is a SOURCE_DATE_EPOCH the caller gave, or none.
EPOCH_GIVEN=${SOURCE_DATE_EPOCH:-}
need_epoch() {
  EPOCH=${EPOCH_GIVEN:-${BUILD_EPOCH:-}}
  [ -n "$EPOCH" ] || EPOCH=$(git log -1 --format=%ct 2>/dev/null) || EPOCH=
  case $EPOCH in
    '') die "no SOURCE_DATE_EPOCH and no git commit to take the time from: set SOURCE_DATE_EPOCH" ;;
    *[!0-9]*) die "SOURCE_DATE_EPOCH must be a number of seconds, not \"$EPOCH\"" ;;
  esac
  SOURCE_DATE_EPOCH=$EPOCH; export SOURCE_DATE_EPOCH
}

# lock_entries <lock file>: its records, one "name version sha256" line each, every line
# ended by a newline. This is the only reader of a lock file: whatever else needs a lock
# (the files to fetch, the files to install, the set to compare with what was installed)
# reads this output, so no two of them can see different records.
# The rule: a record is a line of three fields, and the last line of the file is a record
# like any other, with or without a final newline (awk reads it either way; a shell `read`
# loop over the file itself would drop it). A lock that lost its newline is not refused: it
# says what it said before, and refusing it would leave nothing safer than reading it all.
# What is refused, with the file and the line, is a line that is not a record: a wrong
# number of fields, a name or version that could not be a file name, a checksum that is
# not 64 hexadecimal digits (a line cut short, a carriage return), a package named twice.
lock_entries() {
  awk -v f="$1" '
    function fail(msg) { printf "build.sh: %s:%d: %s\n", f, NR, msg > "/dev/stderr"; bad = 1; exit 1 }
    /^[ \t]*(#|$)/ { next }
    {
      if (NF != 3) fail("not a lock record (want: name version sha256)")
      if ($1 !~ /^[A-Za-z0-9][A-Za-z0-9._+-]*$/) fail("bad package name \"" $1 "\"")
      if ($2 !~ /^[A-Za-z0-9][A-Za-z0-9._+~-]*$/) fail("bad version \"" $2 "\" for package " $1)
      if (length($3) != 64 || $3 ~ /[^0-9a-f]/) fail("bad sha256 for package " $1 " " $2)
      if ($1 in seen) fail("package " $1 " is named twice")
      seen[$1] = 1
      print $1, $2, $3
    }
    END { if (bad) exit 1 }
  ' "$1"
}

# check_lock <lock file>: stop here, before any package operation, if the file is not a
# lock. Every command that uses a lock calls fetch_locked first, which starts with this.
check_lock() {
  [ -f "$1" ] || die "no $1 - run ./build.sh lock first"
  lock_entries "$1" > /dev/null || die "$1 is not a lock file; ./build.sh lock writes a new one"
}

# lock_files <lock file>: the path in APK_CACHE of each .apk the lock names.
lock_files() { lock_entries "$1" | awk -v d="$APK_CACHE" '{ print d "/" $1 "-" $2 ".apk" }'; }

# lock_set <lock file>: its "name version" pairs, sorted.
lock_set() { lock_entries "$1" | awk '{ print $1, $2 }' | LC_ALL=C sort; }

# installed_set <root>: the "name version" pairs of the root's apk database, sorted.
installed_set() {
  awk '/^P:/ { n = substr($0, 3) } /^V:/ { print n, substr($0, 3) }' "$1/lib/apk/db/installed" | LC_ALL=C sort
}

# fetch_locked <lock file>: bring every .apk the lock names into APK_CACHE, at exactly the
# version the lock gives, and check its SHA-256 against the lock. Dies naming the package if
# the mirror has no such version (a stale or edited lock) or the bytes are not the lock's.
# The mirror's index is checked against the pinned keys (D09.9); F13: a failed fetch is
# tried again, up to 3 times (transient DNS failures of the mirror).
fetch_locked() {
  lf=$1; ents=$OUT/.fetch.lock; needf=$OUT/.fetch.need; errf=$OUT/.fetch.err
  mkdir -p "$APK_CACHE" "$OUT"
  check_lock "$lf"
  lock_entries "$lf" > "$ents" || die "cannot read $lf"
  [ -s "$ents" ] || die "$lf names no package"
  : > "$needf"
  # $ents and $needf are written here, a newline after every record: `read` drops none.
  while read -r name ver sum; do
    f=$APK_CACHE/$name-$ver.apk
    if [ -f "$f" ]; then
      [ "$(sha256sum < "$f" | cut -d' ' -f1)" != "$sum" ] || continue
      rm -f "$f"   # a partial download, or not the lock's bytes: fetch it again
    fi
    echo "$name $ver $sum" >> "$needf"
  done < "$ents"
  if [ -s "$needf" ]; then
    echo "fetching $(wc -l < "$needf") package(s) of $lf"
    n=0
    while :; do
      n=$((n + 1))
      apk fetch --no-cache --keys-dir "$ALPINE_KEYS_DIR" --arch "$ARCH" \
        --repository "$ALPINE_MIRROR/$ALPINE_BRANCH/main" \
        --repository "$ALPINE_MIRROR/$ALPINE_BRANCH/community" \
        -o "$APK_CACHE" $(awk '{ print $1 "=" $2 }' "$needf") > "$errf" 2>&1 && break
      # apk fetches nothing at all if it cannot find one of the versions asked for, and
      # names each of them (on its standard output): that is not a transient failure. It says
      # the same of every package when it has no index of the mirror to look in (F130): that is
      # one, and the lock file has no part in it.
      noindex=$(grep -F "WARNING: fetching $ALPINE_MIRROR/$ALPINE_BRANCH/" "$errf" | sed 's/^WARNING: fetching //')
      gone=$(sed -n 's/^\(.*\): unable to select package.*/\1/p' "$errf")
      if [ -n "$gone" ] && [ -z "$noindex" ]; then
        for name in $gone; do
          ver=$(awk -v n="$name" '$1 == n { print $2 }' "$needf")
          echo "build.sh: $lf: package $name $ver is not in $ALPINE_MIRROR/$ALPINE_BRANCH" >&2
        done
        rm -f "$ents" "$needf" "$errf"
        die "$lf names a package version the mirror does not have (the lock is stale or was edited); ./build.sh lock writes a new one"
      fi
      if [ "$n" -ge 3 ] && [ -n "$noindex" ]; then
        printf '%s\n' "$noindex" | sed 's/^/build.sh: /' >&2
        rm -f "$ents" "$needf" "$errf"
        die "the package index of the mirror $ALPINE_MIRROR could not be fetched, in 3 tries: nothing is wrong with $lf; try again when the mirror can be reached"
      fi
      [ "$n" -lt 3 ] || { cat "$errf" >&2; die "apk fetch failed after 3 tries (F13)"; }
      echo "build.sh: apk fetch failed, retrying ($n/3)" >&2
    done
    while read -r name ver sum; do
      f=$APK_CACHE/$name-$ver.apk
      [ -f "$f" ] || die "$lf: package $name $ver was not fetched"
      got=$(sha256sum < "$f" | cut -d' ' -f1)
      if [ "$got" != "$sum" ]; then
        rm -f "$f"
        die "$lf: package $name $ver has sha256 $got on the mirror, the lock says $sum"
      fi
    done < "$needf"
  fi
  rm -f "$ents" "$needf" "$errf"
}

# verify_signatures <lock file>: every .apk the lock names (already in APK_CACHE) must carry
# a signature of one of the pinned Alpine keys (D09.9) over the bytes it holds. Called
# after install_tools: the apk that checks is the tools lock's.
verify_signatures() {
  logf=$OUT/.verify.log
  if ! "$APK" verify --keys-dir "$ALPINE_KEYS_DIR" $(lock_files "$1") > "$logf" 2>&1; then
    grep -v ': OK$' "$logf" >&2 || true
    rm -f "$logf"
    die "a package of $1 is not signed by a pinned Alpine key (keys/alpine)"
  fi
  rm -f "$logf"
}

# install_tools: make this container's packages those of TOOLS_LOCK, from the .apk files
# the lock names and only from them (no repository, no network): `apk add <file>` installs
# that very file, after checking its signature against the pinned keys.
# Then the container's package database is compared with the lock, name and version, and
# the two must be the same set:
#   - a record of the lock that is not installed, or is installed at another version (the
#     image's own, which apk kept), stops the build naming the package;
#   - so does a package of the container the lock does not name: the lock holds the image's
#     own packages too (see `lock`), so nothing the build runs after this point comes from
#     a package whose version only the image decided.
# Before this point the image's own apk and busybox fetch the tools' files, compare their
# SHA-256 with the lock and install them: that much has to come from somewhere.
# From here on APK is the locked apk.static.
install_tools() {
  [ -z "${TOOLS_READY:-}" ] || return 0
  mkdir -p "$OUT"
  verify_alpine_keys
  fetch_locked "$TOOLS_LOCK"
  if ! apk add --no-network --no-cache --repositories-file /dev/null --keys-dir "$ALPINE_KEYS_DIR" \
      $(lock_files "$TOOLS_LOCK") > "$OUT/.tools.log" 2>&1; then
    cat "$OUT/.tools.log" >&2
    die "cannot install the build tools from $TOOLS_LOCK; ./build.sh lock writes a new one"
  fi
  rm -f "$OUT/.tools.log"
  lock_set "$TOOLS_LOCK" > "$OUT/.tools.locked" || die "cannot read $TOOLS_LOCK"
  installed_set "" > "$OUT/.tools.installed" || die "cannot read the container's package database"
  if ! cmp -s "$OUT/.tools.locked" "$OUT/.tools.installed"; then
    awk -v lf="$TOOLS_LOCK" '
      NR == FNR { want[$1] = $2; next }
      { have[$1] = $2 }
      END {
        for (n in want)
          if (!(n in have)) printf "build.sh: %s: package %s %s is not installed in the build container\n", lf, n, want[n]
          else if (have[n] != want[n]) printf "build.sh: %s: package %s %s is not the one the build container has (%s)\n", lf, n, want[n], have[n]
        for (n in have)
          if (!(n in want)) printf "build.sh: the build container has package %s %s, which %s does not name\n", n, have[n], lf
      }' "$OUT/.tools.locked" "$OUT/.tools.installed" | LC_ALL=C sort >&2
    rm -f "$OUT/.tools.locked" "$OUT/.tools.installed"
    die "the packages of the build container are not those of $TOOLS_LOCK; ./build.sh lock writes a new one"
  fi
  echo "tools: $(wc -l < "$OUT/.tools.locked") package(s) in the build container, as $TOOLS_LOCK says"
  rm -f "$OUT/.tools.locked" "$OUT/.tools.installed"
  for t in $BUILD_TOOLS; do
    apk info -e "$t" >/dev/null 2>&1 || die "$TOOLS_LOCK does not install $t; ./build.sh lock writes a new one"
  done
  APK=/sbin/apk.static
  [ -x "$APK" ] || die "no $APK after installing the build tools"
  TOOLS_READY=1
}

# resolve <apk> <keys-dir> <out-file> <local repository or ""> <packages...>: what apk would
# install for <packages> into an empty root from the pinned branch (and the local
# repository, for the stub). Fetches each resolved .apk into APK_CACHE, checks its signature
# against the pinned keys and writes sorted "name version sha256" lines to <out-file>. The
# stub is left out: the build makes it, the mirror has no .apk of it to pin.
resolve() {
  rapk=$1 rkeys=$2 outfile=$3 lrepo=$4; shift 4
  main="$ALPINE_MIRROR/$ALPINE_BRANCH/main"; comm="$ALPINE_MIRROR/$ALPINE_BRANCH/community"
  simroot=$OUT/.locksim; sim=$OUT/.lock.sim; listf=$OUT/.lock.list
  rm -rf "$simroot"; mkdir -p "$simroot" "$APK_CACHE"
  "$rapk" --root "$simroot" --keys-dir "$rkeys" --no-cache --repository "$main" --arch "$ARCH" \
    --initdb add >/dev/null || die "cannot initialise $simroot"
  "$rapk" --root "$simroot" --keys-dir "$rkeys" --no-cache ${lrepo:+--repository "$lrepo"} \
    --repository "$main" --repository "$comm" --arch "$ARCH" --simulate add "$@" \
    > "$sim" 2>&1 || { cat "$sim" >&2; die "apk --simulate failed"; }
  # "( N/M) Installing name (version)" -> "name version"
  awk -v stub="$PRODUCT_ID-initramfs-stub" '
    /Installing/ {
      sub(/^\([^)]*\) Installing /, "")
      name = $1; ver = $2; gsub(/[()]/, "", ver)
      if (name != stub) print name, ver
    }
  ' "$sim" | LC_ALL=C sort > "$listf"
  [ -s "$listf" ] || die "apk --simulate resolved no package"
  "$rapk" --keys-dir "$ALPINE_KEYS_DIR" --no-cache --repository "$main" --repository "$comm" \
    --arch "$ARCH" fetch -o "$APK_CACHE" $(awk '{ print $1 "=" $2 }' "$listf") >/dev/null \
    || die "cannot fetch the resolved packages"
  while read -r name ver; do
    f=$APK_CACHE/$name-$ver.apk
    [ -f "$f" ] || die "fetched apk missing for $name-$ver"
    "$rapk" verify --keys-dir "$ALPINE_KEYS_DIR" "$f" >/dev/null 2>&1 \
      || die "$name-$ver.apk is not signed by a pinned Alpine key (keys/alpine)"
    echo "$name $ver $(sha256sum < "$f" | cut -d' ' -f1)"
  done < "$listf" > "$outfile" || exit 1
  rm -rf "$simroot" "$sim" "$listf"
}

# write_lock <set-file> <lock file> <title>: the lock file is the resolved set under a
# two-line header (no timestamp: two runs against the same mirror state are byte-identical).
write_lock() {
  {
    echo "# $3: generated by ./build.sh lock. Do not edit by hand."
    echo "# branch=$ALPINE_BRANCH mirror=$ALPINE_MIRROR arch=$ARCH"
    cat "$1"
  } > "$2"
  echo "wrote $2 ($(wc -l < "$1") packages)"
}

# lock: write the lock files of this variant's build (D02.6) from what the pinned
# branch resolves to today: TOOLS_LOCK for BUILD_TOOLS, WIFI_TEST_LOCK for WIFI_TEST_PACKAGES,
# and the variant's lock for $PACKAGES + the initramfs stub + the kernel. Sorted, one
# "name version sha256" line per package.
# This is the only command that writes a lock file, and the only one that lets the mirror
# decide a version: every other command installs what the lock files say or stops.
lock() {
  mkdir -p "$OUT"
  verify_alpine_keys
  # The stub is made here only for the solver to see: any time will do for it.
  EPOCH=${EPOCH_GIVEN:-${BUILD_EPOCH:-0}}
  setfile=$OUT/.lock.set
  # The tools first, resolved with the container's own apk: nothing is installed yet.
  # With them, every package the container image came with: the tools lock then names all
  # that the build container holds, and install_tools can ask for exactly that.
  image_pkgs=$(installed_set "" | awk '{ print $1 }') || die "cannot read the container's package database"
  resolve apk "$ALPINE_KEYS_DIR" "$setfile" "" $BUILD_TOOLS $image_pkgs
  write_lock "$setfile" "$TOOLS_LOCK" tools.lock
  install_tools
  resolve "$APK" "$ALPINE_KEYS_DIR" "$setfile" "" $WIFI_TEST_PACKAGES
  write_lock "$setfile" "$WIFI_TEST_LOCK" wifi.lock
  # The image: linux-* needs the stub, so the solver sees it in a local repository.
  build_stub "$OUT/.stub"
  make_repo "$PWD/$OUT/.repo" "$STUB_APK"
  cp "$ALPINE_KEYS_DIR"/*.rsa.pub "$PWD/$OUT/.repo/keys/" || die "cannot copy the pinned keys"
  resolve "$APK" "$PWD/$OUT/.repo/keys" "$setfile" "$PWD/$OUT/.repo" \
    $PACKAGES "$PRODUCT_ID-initramfs-stub" "linux-$KERNEL_FLAVOR"
  write_lock "$setfile" "${LOCK_FILE:-recipe.lock}" recipe.lock
  # The packages the network pack is made from (T02.17): not installed, so a lock of their own.
  if has_net_pack; then
    resolve "$APK" "$ALPINE_KEYS_DIR" "$setfile" "" $NET_PACK_PACKAGES
    # Only the firmware: a package's install script wants a shell, and none is run.
    grep '^linux-firmware-' "$setfile" > "$setfile.fw" || die "no firmware package among $NET_PACK_PACKAGES"
    mv "$setfile.fw" "$setfile"
    write_lock "$setfile" "$NET_PACK_LOCK" net-pack.lock
  fi
  rm -rf "$setfile" "$OUT/.stub" "$OUT/.repo"
}

efi() {
  if [ ! -f "$OUT/initrd.img" ] || [ ! -f "$OUT/kernel/vmlinuz" ]; then rootfs; fi
  need_epoch
  install_tools
  rm -f "$OUT/$PRODUCT_ID.efi"
  render_os_release
  image_cmdline=$CMDLINE
  [ "$TEST_IMAGE" != 1 ] || image_cmdline="$image_cmdline os.test=1"
  # The EFI stub and ukify are the locked ones, the sections go in ukify's own fixed order,
  # and the only time in the file is SOURCE_DATE_EPOCH (D02.6).
  ukify build --linux "$OUT/kernel/vmlinuz" --initrd "$OUT/initrd.img" \
    --cmdline "$image_cmdline" --os-release "@$OUT/os-release" \
    --output "$OUT/$PRODUCT_ID.efi" || die "ukify failed"
  echo "built $OUT/$PRODUCT_ID.efi"
}

# volume_label: that of the ISO and its ESP: uppercased PRODUCT_ID, truncated to the 11 chars FAT
# allows.
volume_label() { printf %s "$PRODUCT_ID" | tr a-z A-Z | cut -c1-11; }

iso() {
  # Never wrap a pre-existing test UKI in a release ISO (or the reverse). The
  # rootfs and kernel can be reused; the UKI must be built in the requested mode.
  efi
  need_epoch
  install_tools
  esp=$OUT/.esp.img
  label=$(volume_label)
  # FAT ESP sized to fit the UKI (+ 4 MiB for FAT metadata, rounded up to MiB).
  kb=$(( ($(stat -c %s "$OUT/$PRODUCT_ID.efi") / 1024 / 1024 + 5) * 1024 ))
  rm -f "$esp" "$OUT/$PRODUCT_ID.iso"
  # D02.6: the volume id is the epoch, not the clock (--invariant: no other random or time
  # based value either); mtools dates the entries it makes from SOURCE_DATE_EPOCH.
  mkfs.vfat --invariant -i "$(printf %08x "$EPOCH")" -C -n "$label" "$esp" "$kb" >/dev/null \
    || die "mkfs.vfat failed"
  mmd -i "$esp" ::EFI ::EFI/BOOT
  mcopy -i "$esp" "$OUT/$PRODUCT_ID.efi" ::EFI/BOOT/BOOTX64.EFI
  # UEFI only. One copy of the ESP, found in two ways: through the El Torito entry on a CD,
  # and on a USB stick written with dd through a GPT with a protective MBR, whose GUIDs
  # xorriso makes from SOURCE_DATE_EPOCH (F136, test/usb-stick.sh).
  tree=$OUT/.isotree; rm -rf "$tree"; mkdir -p "$tree"
  mkdir -p "$tree/EFI"; cp "$esp" "$tree/EFI/esp.img"
  # The network pack (T02.17), under the name the UKI looks for.
  if has_net_pack; then
    pack=$(sed -n 's/^FILE=//p' "$OUT/rootfs/etc/os/net-pack.conf")
    [ -n "$pack" ] && mkdir -p "$tree/${pack%/*}" && cp "$OUT/net-pack.img" "$tree/$pack" \
      || die "no network pack for the ISO"
  fi
  # xorriso records the times of the files it is given: the epoch, not when they were made.
  find "$tree" -exec touch -h -d "@$EPOCH" {} + || die "cannot set the times of $tree"
  xorriso -as mkisofs -V "$label" -o "$OUT/$PRODUCT_ID.iso" \
    -eltorito-platform efi -e EFI/esp.img -no-emul-boot -efi-boot-part --efi-boot-image \
    "$tree" >/dev/null 2>&1 || die "xorriso failed"
  rm -rf "$esp" "$tree"
  echo "built $OUT/$PRODUCT_ID.iso"
}

# sbom: write out/<PRODUCT_ID>.cdx.json, the CycloneDX 1.5 SBOM of the image (D09.9, T09.3):
# the installed apk packages of out/rootfs, those the network pack of the medium is made from, and
# the crates of cli/ and views/. The generator is scripts/sbom; it needs the rootfs, out/local.lock
# and, with a network pack, out/net-pack.installed of the same build. For another
# variant than the recipe's own all of this is under out/<variant>/, and the generator is
# told that variant's lock files and kernel one by one: left to itself it reads recipe.conf
# and takes the recipe's own. Its only timestamp is a SOURCE_DATE_EPOCH the caller gave
# (T09.3): the commit time the build falls back to (need_epoch) is not handed on.
sbom() {
  if [ ! -f "$OUT/rootfs/lib/apk/db/installed" ] || [ ! -f "$OUT/local.lock" ] \
    || { has_net_pack && [ ! -f "$OUT/net-pack.installed" ]; }; then rootfs; fi
  (
    if has_net_pack; then export NET_PACK_LOCK NET_PACK_DB="$OUT/net-pack.installed"; else unset NET_PACK_LOCK NET_PACK_DB; fi
    [ -n "$EPOCH_GIVEN" ] || unset SOURCE_DATE_EPOCH
    LOCK_FILE=${LOCK_FILE:-recipe.lock} LOCAL_LOCK=$OUT/local.lock KERNEL_FLAVOR=$KERNEL_FLAVOR \
      sh scripts/sbom "$OUT/rootfs" "$OUT/$PRODUCT_ID.cdx.json"
  )
}

# first_programs <name>...: in the second build of verify-root, the programs of the first
# build are put where this one would have built them. Fails in any other build.
first_programs() {
  [ "${BUILD_VERIFY:-}" = root ] || return 1
  mkdir -p "$OUT/bin" || die "cannot create $OUT/bin"
  for b in "$@"; do
    install -m 755 "${OUT%/.verify}/bin/$b" "$OUT/bin/$b" || die "the first build has no program $b"
  done
}

# views: run the unit tests, then build the static musl vw and os-launcher (the helper
# `rang launcher` starts, D08.10) into out/bin/, and for the desktop vw-gui (D07.4): the other
# variants neither build nor fetch what only that needs. The output of the unit tests is kept in
# out/views-test.log: the end-to-end test of a task reads its crate's result there
# (test/launcher.sh) instead of running the tests a second time.
# PRODUCT_ID goes to the compiler: `vw catalog` names its directories after it (T07.4).
views() {
  views_gui=
  views_surface=
  if [ "$VARIANT" = desktop ]; then views_gui=vw-gui; views_surface="--features launcher/surface"; fi
  # shellcheck disable=SC2086 # one word or none
  if first_programs vw os-launcher $views_gui; then return 0; fi
  install_tools
  export CARGO_TARGET_DIR=/tmp/views-target RUSTFLAGS="-C target-feature=+crt-static" PRODUCT_ID
  # The desktop skin's feature set differs from the other variants': its own target dir keeps
  # parallel builds from overwriting one another's os-launcher before it is installed.
  [ -z "$views_gui" ] || export CARGO_TARGET_DIR=/tmp/views-target-surface
  # The target is named even though it is the host's: RUSTFLAGS then apply to vw only.
  # Without it the procedural macros of the TUI dependencies would be built static too,
  # which the compiler refuses ("cannot produce proc-macro").
  views_target=$(rustc -vV | sed -n 's/^host: //p')
  [ -n "$views_target" ] || return 1
  mkdir -p "$OUT/bin" || return 1
  views_log=$PWD/$OUT/views-test.log
  (cd views && cargo test --release --locked --target "$views_target" ${views_gui:+--workspace $views_surface} > "$views_log" 2>&1) \
    || { cat "$views_log"; return 1; }
  cat "$views_log"
  (cd views && cargo build --release --locked -p vw -p launcher $views_surface --target "$views_target") || return 1
  install -m 755 "$CARGO_TARGET_DIR/$views_target/release/vw" "$OUT/bin/vw" || return 1
  install -m 755 "$CARGO_TARGET_DIR/$views_target/release/os-launcher" "$OUT/bin/os-launcher" || return 1
  # By itself, so that vw and os-launcher are built from the same features everywhere.
  if [ -n "$views_gui" ]; then
    (cd views && cargo build --release --locked -p vw-gui --target "$views_target") || return 1
    install -m 755 "$CARGO_TARGET_DIR/$views_target/release/vw-gui" "$OUT/bin/vw-gui" || return 1
  fi
  echo "built $OUT/bin/vw $OUT/bin/os-launcher${views_gui:+ $OUT/bin/vw-gui}"
}

# cli: run the unit tests, then build the static musl rang/ao binaries into out/bin/.
# PRODUCT_ID goes to the compiler: `ao` names its state directories after it, also on the
# installed system, whose own os-release does not carry it (T05.2).
cli() {
  if first_programs rang ao; then return 0; fi
  install_tools
  export CARGO_TARGET_DIR=/tmp/cli-target RUSTFLAGS="-C target-feature=+crt-static" PRODUCT_ID
  (cd cli && cargo test --release --locked && cargo build --release --locked) || return 1
  mkdir -p "$OUT/bin" || return 1
  install -m 755 "$CARGO_TARGET_DIR/release/rang" "$OUT/bin/rang" || return 1
  install -m 755 "$CARGO_TARGET_DIR/release/ao" "$OUT/bin/ao" || return 1
  echo "built $OUT/bin/rang $OUT/bin/ao"
}

# cli-tests: the unit tests of cli/ as one static musl program, which test/cli-tests.sh runs where
# git and age are (F79). It goes to out/test, which no image, package or packed artifact is made
# from, and `all` does not build it. A failed build leaves no earlier program behind.
cli_tests() {
  rm -f out/test/cli-tests || return 1
  install_tools
  export CARGO_TARGET_DIR=/tmp/cli-target RUSTFLAGS="-C target-feature=+crt-static" PRODUCT_ID
  (cd cli && cargo test --release --lib --no-run) || return 1
  mkdir -p out/test || return 1
  # cargo gives the file a hash in its name; this container has built no other one.
  install -m 755 "$(find "$CARGO_TARGET_DIR/release" -type f -name 'rangcli-*' -perm -u+x ! -name '*.so')" out/test/cli-tests || return 1
  echo "built out/test/cli-tests"
}

# crate_licences: write $OUT/crate-licences.txt, the licence texts of the crates linked into the
# programs of this variant (F183, D01.7), from the sources that cli and views have just been built
# from: the same packages and features, so the same crates.
crate_licences() {
  if [ "${BUILD_VERIFY:-}" = root ]; then
    cp "${OUT%/.verify}/crate-licences.txt" "$OUT/crate-licences.txt" || die "the first build has no crate-licences.txt"
    return 0
  fi
  rm -f "$OUT/crate-licences.txt"
  licences_target=$(rustc -vV | sed -n 's/^host: //p')
  # tree <workspace> <arguments>...: the crates of crates.io that end up in a program.
  tree() {
    (cd "$1" && shift && cargo tree --locked --offline --target "$licences_target" --edges normal,no-proc-macro \
      --prefix none --format '{p}|{l}|{r}' "$@")
  }
  tree cli > "$OUT/.crates" || die "cannot list the crates of cli"
  if [ "$VARIANT" = desktop ]; then
    tree views -p vw -p launcher --features launcher/surface >> "$OUT/.crates" && tree views -p vw-gui >> "$OUT/.crates"
  else
    tree views -p vw -p launcher >> "$OUT/.crates"
  fi || die "cannot list the crates of views"
  /tmp/licences crates "${CARGO_HOME:-$HOME/.cargo}/registry/src" "$OUT/crate-licences.txt" < "$OUT/.crates" \
    || die "cannot write the licences of the crates"
  rm -f "$OUT/.crates"
}

# os-verify: run the unit tests, then build the static musl os-verify (T09.1). It is the same
# binary for every variant, so it always goes to out/bin/os-verify, whatever VARIANT is.
# os-verify is not in the image: nothing there uses it (the USB writer needs only minisign,
# D11.2), so `all` does not build it and verify/Cargo.lock is not in the SBOM's list.
# --locked: its one registry crate must be exactly what verify/Cargo.lock pins (version
# and checksum), or the build stops.
# Not to be confused with `./build.sh verify`, the reproducible-build check (T02.2).
# The binary of an earlier build is removed before anything else, and the new one is put in
# place by a rename, so whatever fails, a test that runs afterwards finds either this build's
# os-verify or none.
os_verify() {
  rm -f out/bin/os-verify out/bin/os-verify.new || return 1
  # The compiler of the tools lock, as for rang, ao and vw (D02.6).
  install_tools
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

# guest-check: run the unit tests, then build the static musl program that some tests run in
# their guest (guest_check of test/common.sh and of test/qemu.py). It goes to out/test, which no
# image, package or packed artifact is made from, and `all` does not build it. A failed
# build leaves no earlier program behind.
guest_check() {
  rm -f out/test/guest-check || return 1
  install_tools
  export CARGO_TARGET_DIR=/tmp/guest-check-target RUSTFLAGS="-C target-feature=+crt-static"
  (cd test/guest-check && cargo test --release --locked && cargo build --release --locked) || return 1
  mkdir -p out/test || return 1
  if ! install -m 755 "$CARGO_TARGET_DIR/release/guest-check" out/test/guest-check; then
    rm -f out/test/guest-check
    return 1
  fi
  echo "built out/test/guest-check"
}

# rollback-check: run the unit tests, then build the static musl program that test/update.sh runs
# in its guest (T05.12). A test's own: it goes to out/test, which no image, package or packed
# artifact is made from, and `all` does not build it. A failed build leaves no earlier
# program behind.
rollback_check() {
  rm -f out/test/rollback-check || return 1
  install_tools
  export CARGO_TARGET_DIR=/tmp/rollback-check-target RUSTFLAGS="-C target-feature=+crt-static"
  (cd test/rollback-check && cargo test --release --locked && cargo build --release --locked) || return 1
  mkdir -p out/test || return 1
  if ! install -m 755 "$CARGO_TARGET_DIR/release/rollback-check" out/test/rollback-check; then
    rm -f out/test/rollback-check
    return 1
  fi
  echo "built out/test/rollback-check"
}

# wallpaper: run the unit tests of the generator of assets/wallpaper, then have it compare the
# checked-in pictures with what it writes (test/wallpaper.py calls this). Nothing is built into
# out/, and `all` does not run it: the generator is an authoring tool, no part of an image.
wallpaper() {
  install_tools
  export CARGO_TARGET_DIR=/tmp/wallpaper-target
  (cd assets/wallpaper/generator && cargo test --release --locked && cargo build --release --locked) || return 1
  "$CARGO_TARGET_DIR/release/wallpaper" --check . || return 1
  echo "checked assets/wallpaper"
}

# has_net_pack: does this variant's medium carry a network pack (T02.17)?
has_net_pack() { [ -n "${NET_PACK_PACKAGES:-}" ]; }

# net_pack <rootfs>: the network pack of the medium (T02.17, D02.4): the wireless drivers
# prune_modules left in $OUT/net-pack/modules and the firmware the drivers ask for, taken
# from the packages of NET_PACK_LOCK, as one squashfs image, $OUT/net-pack.img. The root gets
# the image's name and dm-verity root hash, with which overlay-hw/usr/libexec/os/net-pack
# finds and checks it on the medium. scripts/net-pack makes the image. What the packages say of
# themselves goes to $OUT/net-pack.installed, in the form of an apk database: the SBOM needs it,
# and no database has it, as they are not installed (F89).
net_pack() {
  fwd=$OUT/.net-pack.fw; rm -rf "$fwd"; mkdir -p "$fwd"
  for p in $NET_PACK_PACKAGES; do
    lock_entries "$NET_PACK_LOCK" | grep -q "^$p " || die "$NET_PACK_LOCK does not name $p; ./build.sh lock writes a new one"
  done
  for f in $(lock_files "$NET_PACK_LOCK"); do
    tar -xzf "$f" -C "$fwd" lib/firmware || die "cannot unpack $f"
    tar -xzOf "$f" .PKGINFO > "$fwd/info" || die "$f does not say what it is"
    awk 'BEGIN { split("pkgname P pkgver V arch A pkgdesc T url U license L origin o commit c", w, " "); for (i = 1; i in w; i += 2) k[w[i]] = w[i + 1] }
      $2 == "=" && $1 in k { print k[$1] ":" substr($0, length($1) + 4) } END { print "" }' "$fwd/info" >> "$fwd/installed"
  done
  mv "$fwd/installed" "$OUT/net-pack.installed" || die "the network pack is made from no package"
  lock_entries "$NET_PACK_LOCK" > "$fwd/packages" || die "cannot read $NET_PACK_LOCK"
  mkdir -p "$1/etc/os"
  sh scripts/net-pack "$1" "$fwd" "$OUT/net-pack" "$OUT/net-pack.img" "$PRODUCT_ID" > "$1/etc/os/net-pack.conf" \
    || die "cannot make the network pack"
  rm -rf "$fwd"
}

# module_set <module directory> <out-file> <list file>...: the modules matching the globs of
# the list files and their modules.dep dependencies, as sorted paths in the directory.
module_set() {
  msd=$1 msf=$2; shift 2
  # Globs -> awk regexes over the module name ('-' and '_' equivalent).
  sed -e 's/[[:space:]]*#.*//' -e '/^[[:space:]]*$/d' "$@" \
    | tr - _ | sed -e 's/[.]/[.]/g' -e 's/[*]/.*/g' -e 's/?/./g' -e 's/^/^(/' -e 's/$/)$/' > "$OUT/.mod.pat"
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
    }' "$msd/modules.dep" | sort > "$msf"
  rm -f "$OUT/.mod.pat"
}

# prune_modules <rootfs> <kver>: keep only the modules matching the globs of the files
# $MODULES_LIST names (plus their modules.dep dependencies), store them decompressed,
# regenerate the module indexes. With a network pack, what $NET_PACK_MODULES adds to that set
# goes to $OUT/net-pack/modules: the indexes name it too, under pack/, which in the image is a
# link to where the pack is mounted.
prune_modules() {
  md=$1/lib/modules/$2; keepf=$PWD/$OUT/.mod.keep; packf=$PWD/$OUT/.mod.pack
  module_set "$md" "$keepf" $MODULES_LIST
  total=$(wc -l < "$md/modules.dep")
  : > "$packf"
  if has_net_pack; then
    module_set "$md" "$packf.all" $MODULES_LIST $NET_PACK_MODULES
    comm -13 "$keepf" "$packf.all" > "$packf"
    (cd "$md" && while read -r f; do
       mkdir -p "pack/${f%/*}" && gzip -dc "$f" > "pack/${f%.gz}" || exit 1
     done < "$packf") || die "cannot take the modules of the network pack"
  fi
  (cd "$md" && find kernel -type f -name '*.ko*' | sort | comm -23 - "$keepf" | xargs rm -f)
  (cd "$md" && for f in $(cat "$keepf"); do
     case $f in *.gz) gzip -dc "$f" > "${f%.gz}" && rm -f "$f" ;; esac; done)
  find "$md/kernel" -type d -empty -delete
  rm -f "$md"/modules.*.bin "$md"/modules.dep "$md"/modules.alias "$md"/modules.symbols "$md"/modules.devname
  # busybox's depmod by name: the module indexes are in its format, and no other depmod a
  # tool's dependencies bring into the container may take its place.
  busybox depmod -b "$1" "$2" || die "depmod failed"
  # depmod writes these three in the order it meets the modules, which is the order the
  # build's filesystem lists a directory in: another on every machine. A line stands for
  # itself, so sorted they say the same and are the same bytes everywhere (D02.6).
  for f in modules.dep modules.alias modules.symbols; do
    LC_ALL=C sort "$md/$f" > "$md/$f.sorted" && mv "$md/$f.sorted" "$md/$f" || die "cannot sort $md/$f"
  done
  if has_net_pack; then
    rm -rf "$OUT/net-pack"; mkdir -p "$OUT/net-pack"
    mv "$md/pack" "$OUT/net-pack/modules" && ln -s /run/net-pack/fs/modules "$md/pack" \
      || die "cannot move the modules of the network pack"
    echo "modules: $(wc -l < "$packf") more for the network pack ($(du -sm "$OUT/net-pack/modules" | cut -f1) MB)"
  fi
  echo "modules: kept $(wc -l < "$keepf") of $total ($(du -sm "$md" | cut -f1) MB)"
  rm -f "$keepf" "$packf" "$packf.all"
}

# build_stub <dir>: write the initramfs stub, a tiny apk package that is empty except for
# provides="initramfs-generator", and set STUB_APK to its path. linux-* hard-depends on the
# virtual "initramfs-generator" (mkinitfs); the initramfs is built by this script, so
# mkinitfs is dead weight. Installing this stub ahead of linux-* satisfies that dependency
# without it, and keeps the apk database fully consistent (no hand-edited D: lines, F8).
# The file is the same bytes in every build of a commit (F42): it is put together here, in
# the apk package format (a control segment and a data segment, each a gzip'd tar), its
# only time is the epoch, and it carries no signature. apk takes it from a local repository
# whose index names its hash (make_repo), as it takes every other package.
STUB_VER=1-r0
build_stub() {
  sd=$1; stub=$PRODUCT_ID-initramfs-stub
  rm -rf "$sd"; mkdir -p "$sd/control" || die "cannot create $sd"
  stub_tar() { tar --format=ustar --mtime="@$EPOCH" --owner=0 --group=0 --numeric-owner -cf - "$@"; }
  stub_tar -T /dev/null | gzip -n -9 > "$sd/data.tar.gz"
  datahash=$(sha256sum < "$sd/data.tar.gz" | cut -d' ' -f1)
  cat > "$sd/control/.PKGINFO" <<EOF
pkgname = $stub
pkgver = $STUB_VER
pkgdesc = Empty local provider of initramfs-generator (this image's initramfs is built by build.sh, mkinitfs is not wanted)
url = https://localhost/$PRODUCT_ID
builddate = $EPOCH
size = 0
arch = noarch
origin = $stub
license = Apache-2.0
provides = initramfs-generator
datahash = $datahash
EOF
  # The control segment is a tar without its end-of-archive blocks (abuild-tar --cut).
  (cd "$sd/control" && stub_tar .PKGINFO) | abuild-tar --cut | gzip -n -9 > "$sd/control.tar.gz"
  STUB_APK=$sd/$stub-$STUB_VER.apk
  cat "$sd/control.tar.gz" "$sd/data.tar.gz" > "$STUB_APK" || die "cannot write $STUB_APK"
  # --allow-untrusted: unsigned by design; this checks that the two segments agree.
  "$APK" verify --allow-untrusted "$STUB_APK" >/dev/null 2>&1 || die "the stub package $STUB_APK is not a valid apk"
}

# make_repo <absolute dir> <apk files...>: a local apk repository of exactly those files in
# <dir>/$ARCH. Its index is signed with a key made here and thrown away with <dir>;
# <dir>/keys trusts that key and no other. The key signs nothing that ends up in the image:
# the index only tells apk which files, by hash, the repository holds. The files are not
# checked here (--allow-untrusted: the stub has no signature): the caller has checked the
# Alpine ones against the lock and the pinned keys (fetch_locked, verify_signatures).
# --rewrite-arch: apk looks for every file of the index in <dir>/$ARCH, also a noarch one.
make_repo() {
  rd=$1; shift
  rm -rf "$rd"; mkdir -p "$rd/$ARCH" "$rd/keys" "$rd/home" || die "cannot create $rd"
  cp "$@" "$rd/$ARCH/" || die "cannot copy the packages into $rd"
  HOME=$rd/home abuild-keygen -n >/dev/null 2>&1 || die "abuild-keygen failed"
  priv=$(find "$rd/home" -name '*.rsa')
  [ -f "$priv" ] || die "abuild-keygen left no key in $rd/home"
  (cd "$rd/$ARCH" && "$APK" index --allow-untrusted --rewrite-arch "$ARCH" -o APKINDEX.tar.gz ./*.apk >/dev/null 2>&1) \
    || die "apk index failed in $rd"
  abuild-sign -k "$priv" "$rd/$ARCH/APKINDEX.tar.gz" >/dev/null 2>&1 || die "abuild-sign failed"
  cp "$priv.pub" "$rd/keys/" || die "cannot copy the repository key"
  rm -rf "$rd/home"
}

rootfs() {
  mkdir -p "$OUT"
  need_epoch
  verify_alpine_keys
  for f in $MODULES_LIST ${NET_PACK_MODULES:-}; do [ -r "$f" ] || die "no module list $f (MODULES_LIST or NET_PACK_MODULES of $VARIANT)"; done
  stub=$PRODUCT_ID-initramfs-stub
  # The initramfs of an earlier build does not outlive the start of this one: if this one
  # stops, `efi` must not find it and take it for the result.
  rm -f "$OUT/initrd.img" "$OUT/net-pack.img" "$OUT/net-pack.installed" "$OUT/$PRODUCT_ID.sources.txt"

  # The lock decides what is installed (D02.6, D09.9): its .apk files, each with the
  # lock's SHA-256 and a signature of a pinned Alpine key, and nothing else. A version the
  # mirror no longer has, other bytes or a bad signature stop the build here, naming the
  # package, before anything is installed.
  # Both locks are read and their files fetched before anything is installed; then the
  # tools, and the signatures are checked by the tools lock's apk.
  lock_file=${LOCK_FILE:-recipe.lock}
  fetch_locked "$lock_file"
  if has_net_pack; then fetch_locked "$NET_PACK_LOCK"; fi
  install_tools
  verify_signatures "$lock_file"
  if has_net_pack; then verify_signatures "$NET_PACK_LOCK"; fi

  # A local repository of the lock's files and the stub: the only one apk sees, with the
  # network off, so the solver can pick nothing the lock does not name.
  build_stub "$OUT/.stub"
  repod=$PWD/$OUT/.repo
  make_repo "$repod" "$STUB_APK" $(lock_files "$lock_file")

  # out/local.lock describes the rootfs it was written with: it goes when the rootfs goes.
  # A root filesystem that is not the lock's is not left behind for a later command.
  drop_rootfs() { rm -rf "$OUT/rootfs" "$OUT/local.lock"; }
  drop_rootfs; mkdir -p "$OUT/rootfs"
  "$APK" --root "$OUT/rootfs" --keys-dir "$repod/keys" --no-network --no-cache \
    --repository "$repod" --arch "$ARCH" \
    --initdb add $PACKAGES "$stub" "linux-$KERNEL_FLAVOR" \
    || { drop_rootfs; rm -rf "$OUT/.stub" "$repod"; die "$lock_file does not provide what the recipe installs; ./build.sh lock writes a new one"; }
  # Exactly the lock: a package the lock names and the recipe does not install is an error
  # too, or the lock would describe another image than this one.
  installed_set "$OUT/rootfs" > "$OUT/.set.installed" || die "cannot read the package database of $OUT/rootfs"
  { lock_set "$lock_file"; echo "$stub $STUB_VER"; } | LC_ALL=C sort > "$OUT/.set.locked"
  if ! cmp -s "$OUT/.set.locked" "$OUT/.set.installed"; then
    LC_ALL=C comm -23 "$OUT/.set.locked" "$OUT/.set.installed" | sed "s|^|build.sh: $lock_file names a package that is not installed: |" >&2
    LC_ALL=C comm -13 "$OUT/.set.locked" "$OUT/.set.installed" | sed "s|^|build.sh: installed, but not in $lock_file: |" >&2
    drop_rootfs; rm -rf "$OUT/.stub" "$repod" "$OUT/.set.locked" "$OUT/.set.installed"
    die "$lock_file is not the package set of this recipe; ./build.sh lock writes a new one"
  fi
  echo "rootfs: $(wc -l < "$OUT/.set.installed") package(s) installed, as $lock_file says (and the stub)"
  rm -f "$OUT/.set.locked" "$OUT/.set.installed"
  # out/local.lock (T09.3): the stub is installed in the image but was built here, not
  # fetched, so the lock has no line for it. Same "name version sha256" format, for the
  # SBOM, which lists every installed package with the SHA-256 of its .apk.
  stubsum=$(sha256sum < "$STUB_APK") || die "cannot hash $STUB_APK"
  printf '%s\n' "# local.lock: generated by ./build.sh rootfs. The .apk files this build made itself." \
    "$stub $STUB_VER ${stubsum%% *}" > "$OUT/local.lock" || die "cannot write $OUT/local.lock"
  rm -rf "$OUT/.stub" "$repod"

  # Kernel: keep modules in the rootfs, move vmlinuz out (it goes into the UKI, not the cpio).
  r=$OUT/rootfs
  kver=$(ls "$r/lib/modules" | head -n1)
  [ -n "$kver" ] || die "no kernel modules installed"
  mkdir -p "$OUT/kernel"; rm -f "$OUT"/kernel/vmlinuz
  mv "$r"/boot/vmlinuz-* "$OUT/kernel/vmlinuz"
  echo "$kver" > "$OUT/kernel/version"
  rm -rf "$r/boot"
  prune_modules "$r" "$kver"

  # The overlays (OVERLAYS, in order), with nothing of the checkout but names and content
  # (D02.6, F15): every file is root's; mode 755 for a file git marks executable and for a
  # directory the packages did not make, 644 for any other file. A directory the packages
  # made keeps the owner and mode they gave it. The checkout's uid, umask and times do not
  # reach the image.
  # usr/share/@PRODUCT_ID@ is the product's own directory under /usr/share (the installer's
  # views, T11.3): its name in the image comes from the recipe, never from a path here.
  for ov in $OVERLAYS; do
  (cd "$ov" && find . -mindepth 1 | LC_ALL=C sort) > "$OUT/.overlay.list" || die "cannot list $ov/"
  while IFS= read -r p; do
    src=$ov/$p; dst=$OUT/rootfs/$p
    case $p in
      ./usr/share/@PRODUCT_ID@ | ./usr/share/@PRODUCT_ID@/*)
        dst=$OUT/rootfs/usr/share/$PRODUCT_ID${p#./usr/share/@PRODUCT_ID@} ;;
    esac
    if [ -d "$src" ] && [ ! -L "$src" ]; then
      [ -d "$dst" ] && continue
      mkdir -m 755 "$dst" || die "cannot create $dst"
    else
      # Never write through a link the packages left at this path.
      rm -f "$dst"
      cp -P "$src" "$dst" || die "cannot copy $src"
      if [ -L "$src" ]; then :
      elif [ -x "$src" ]; then chmod 755 "$dst"
      else chmod 644 "$dst"
      fi
    fi
    chown -h 0:0 "$dst" || die "cannot chown $dst"
  done < "$OUT/.overlay.list"
  done
  rm -f "$OUT/.overlay.list"
  if has_net_pack; then
    net_pack "$OUT/rootfs"
    sed -i "s|@VOLUME_LABEL@|$(volume_label)|g" "$OUT/rootfs/usr/lib/udev/rules.d/90-net-pack.rules" || die "cannot write the rule of the network pack"
  fi
  # What the installed system has in common with the hardware variants (T11.21): the installer
  # copies it to the disk from here, whichever variant it runs on. Any other file of
  # overlay-hw/ is for the medium only.
  for p in etc/NetworkManager etc/iwd etc/conf.d etc/network etc/elogind etc/init.d etc/sysctl.d etc/udev usr/local/share/dbus-1; do
    mkdir -p "$OUT/rootfs/usr/share/os/installed/$p" &&
      cp -R "overlay-hw/$p/." "$OUT/rootfs/usr/share/os/installed/$p/" || die "cannot copy overlay-hw/$p"
  done
  # The clock is never older than the build (T03.5, D03.6), on the disk as on the variants
  # that have the service hwclock.
  sed "s|@BUILD_DATE@|$EPOCH|g" templates/hwclock.in > "$OUT/rootfs/usr/share/os/installed/etc/conf.d/hwclock" ||
    die "cannot write the configuration of hwclock"
  case " $SERVICES_BOOT " in *" hwclock "*)
    install -m 644 "$OUT/rootfs/usr/share/os/installed/etc/conf.d/hwclock" "$OUT/rootfs/etc/conf.d/hwclock" ||
      die "cannot install the configuration of hwclock" ;;
  esac
  chown -R 0:0 "$OUT/rootfs/usr/share/os/installed" &&
    chmod -R u=rwX,go=rX "$OUT/rootfs/usr/share/os/installed" || die "cannot set the modes of usr/share/os/installed"
  # @DEFAULT_USER@ placeholders: the recipe's default user name (D04.7, T04.10).
  sed -i "s|@DEFAULT_USER@|$DEFAULT_USER|g" "$OUT/rootfs/etc/init.d/os-data" \
    "$OUT/rootfs/etc/init.d/os-agent-state" \
    "$OUT/rootfs/usr/libexec/os/shell"

  # DEFAULT_USER account (D03.4, T08.8): uid 1000, shell /bin/sh, home /home/$DEFAULT_USER,
  # groups wheel/audio/video/render/netdev (no "input": D03.4). No installer exists yet to
  # create this at install time, so it is baked in at build time instead. Password: locked
  # (no valid hash): nobody logs in on the medium. The two consoles of the screen start their
  # program without a login (overlay/etc/inittab), and so does the serial line with os.test=1.
  for g in wheel render netdev; do
    chroot "$OUT/rootfs" /bin/busybox addgroup -S "$g" >/dev/null 2>&1 || true
  done
  chroot "$OUT/rootfs" /bin/busybox adduser -D -H -h "/home/$DEFAULT_USER" -s /bin/sh -u 1000 "$DEFAULT_USER"
  for g in wheel audio video render netdev; do
    chroot "$OUT/rootfs" /bin/busybox addgroup "$DEFAULT_USER" "$g" >/dev/null 2>&1 || true
  done
  sed -i "s/^$DEFAULT_USER:[^:]*:/$DEFAULT_USER:!:/" "$OUT/rootfs/etc/shadow"
  # adduser (here and in the packages' install scripts) writes today's day number as the
  # date of the last password change: the epoch's day instead (D02.6).
  # alpine-baselayout gives root an empty password field, with which the login of the serial
  # line lets in whoever types the name: no account keeps one (F152).
  for f in shadow shadow-; do
    [ -f "$r/etc/$f" ] || continue
    awk -F: -v OFS=: -v day="$((EPOCH / 86400))" '$2 == "" { $2 = "!" } $3 != "" { $3 = day } { print }' "$r/etc/$f" > "$OUT/.shadow" \
      && cat "$OUT/.shadow" > "$r/etc/$f" || die "cannot rewrite $r/etc/$f"
  done
  rm -f "$OUT/.shadow"

  cli
  install -m 755 "$OUT/bin/rang" "$OUT/rootfs/usr/bin/rang" || return 1
  install -m 755 "$OUT/bin/ao" "$OUT/rootfs/usr/bin/ao" || return 1
  # ao-priv (T05.2): the root half of `ao add|try|rm` is the same binary under a second
  # name. The installer copies both onto the installed system.
  ln -sf /usr/bin/ao "$OUT/rootfs/usr/libexec/os/ao-priv" || return 1
  # os-netstate (T08.2, D08.2): the service that writes /run/os/net.state is rang under a
  # second name. It and its init script are content of the product, not of the live medium
  # alone, so the script is not a file of overlay/.
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/os-netstate" || return 1
  install -m 755 cli/data/session/os-netstate "$OUT/rootfs/etc/init.d/os-netstate" || return 1
  # installer-wifi (T03.1): rang again, for the installer, which joins Wi-Fi networks with it and
  # carries them over to the disk. Of the live medium alone: nothing copies the name.
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/installer-wifi" || return 1
  # disks-wait (F120): rang again, for the service os-data. Not on the installed system either.
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/disks-wait" || return 1
  # iwd-wait (F126): rang again, for the service iwd, here and on the disk.
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/iwd-wait" || return 1
  # What makes the boot image of the installed system (T02.18, D02.9): the installer copies
  # it there and runs it; nothing on the live medium calls it. Not a file of overlay/, which
  # is what the live medium alone has (D02.15).
  install -m 755 templates/boot-image "$OUT/rootfs/usr/libexec/os/boot-image" || return 1
  # The check of the ESP at the boot of the installed system (F93, D02.9): the same way.
  install -m 755 templates/esp-check "$OUT/rootfs/usr/libexec/os/esp-check" || return 1
  # The shipped agent definitions (T06.8, D06.4): the files `rang agent` is built with,
  # where it reads them. The installer copies the directory onto the installed system.
  install -d -m 755 "$OUT/rootfs/usr/share/$PRODUCT_ID/agents.d" || return 1
  install -m 644 cli/data/agents.d/*.agent "$OUT/rootfs/usr/share/$PRODUCT_ID/agents.d/" || return 1
  # T08.6: the same canonical palette is embedded in rang and shipped for other consumers.
  install -d -m 755 "$OUT/rootfs/usr/share/$PRODUCT_ID/theme" || return 1
  install -m 644 cli/data/theme.palette "$OUT/rootfs/usr/share/$PRODUCT_ID/theme/palette" || return 1
  # The commands database (T05.5, D05.6) where `ao which` reads it (T05.6) and where
  # `vw catalog build` looks for it on the running system (F67), with the attribution of
  # the tldr-pages text in its descriptions (CC BY 4.0). The installer copies the
  # directory onto the installed system.
  install -d -m 755 "$OUT/rootfs/usr/share/$PRODUCT_ID/commands" || return 1
  install -m 644 commands/generated/*.cmd commands/ATTRIBUTION "$OUT/rootfs/usr/share/$PRODUCT_ID/commands/" || return 1
  # The function a shell calls for a command it does not find (T05.6): /etc/profile.d/cnf.sh
  # for login shells, /etc/bash/cnf.sh for a bash that is installed later. Like the
  # definitions above they are content of the product, the same on the live medium and on
  # the installed system (the installer copies them), and so not files of overlay/, which
  # is what the live medium alone has (D02.15).
  install -d -m 755 "$OUT/rootfs/etc/profile.d" "$OUT/rootfs/etc/bash" || return 1
  install -m 644 cli/data/shell/cnf.sh "$OUT/rootfs/etc/profile.d/cnf.sh" || return 1
  install -m 644 cli/data/shell/cnf-bash.sh "$OUT/rootfs/etc/bash/cnf.sh" || return 1
  # The keyboard layouts (F95, D03.15): of the package kbd-bkeymaps only the console maps of
  # the layouts that are offered stay in the image, under the names of the table. The
  # installer copies all of this onto the installed system.
  kb=$OUT/rootfs/usr/share/$PRODUCT_ID/keyboard
  install -d -m 755 "$kb/maps" || return 1
  install -m 644 cli/data/keyboard/layouts "$kb/layouts" || return 1
  sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" cli/data/keyboard/keyboard > "$OUT/rootfs/usr/libexec/os/keyboard" &&
    chmod 755 "$OUT/rootfs/usr/libexec/os/keyboard" || return 1
  install -m 644 cli/data/keyboard/keyboard.sh "$OUT/rootfs/etc/profile.d/keyboard.sh" || return 1
  grep -v '^#' cli/data/keyboard/layouts | while read -r name map rest; do
    install -m 644 "$OUT/rootfs/usr/share/bkeymaps/${map%%-*}/$map.bmap.gz" "$kb/maps/$name.bmap.gz" || exit 1
  done || { echo "build.sh: cannot install the console map of a layout of cli/data/keyboard/layouts" >&2; return 1; }
  rm -rf "$OUT/rootfs/usr/share/bkeymaps"
  # The time zones (F153, D03.6): of the package tzdata only their names stay in the image, for
  # the installer to ask with; the data comes to the installed system with the package.
  zone_names "$OUT/rootfs/usr/share/zoneinfo" > "$OUT/rootfs/usr/share/$PRODUCT_ID/timezones" ||
    { echo "build.sh: cannot list the time zones of the package tzdata" >&2; return 1; }
  rm -rf "$OUT/rootfs/usr/share/zoneinfo"
  # apps-sysroot.conf: the mirror and the branch of recipe.conf, for the installer and
  # `rang audit` on this medium. Its name is from the apps sysroot it was made for (D05.2).
  mkdir -p "$OUT/rootfs/etc/os"
  sed -e "s|@ALPINE_MIRROR@|$ALPINE_MIRROR|g" -e "s|@ALPINE_BRANCH@|$ALPINE_BRANCH|g" \
    templates/apps-sysroot.conf.in > "$OUT/rootfs/etc/os/apps-sysroot.conf"
  views
  install -m 755 "$OUT/bin/vw" "$OUT/rootfs/usr/bin/vw" || return 1
  if [ "$VARIANT" = desktop ]; then
    install -m 755 "$OUT/bin/vw-gui" "$OUT/rootfs/usr/bin/vw-gui" || return 1
  fi
  # The licences of the crates in these programs (F183): the installer copies them with the programs.
  rustc --edition 2021 scripts/licences.rs -o /tmp/licences || return 1
  crate_licences
  install -d -m 755 "$OUT/rootfs/usr/share/$PRODUCT_ID/licenses" || return 1
  install -m 644 "$OUT/crate-licences.txt" "$OUT/rootfs/usr/share/$PRODUCT_ID/licenses/crates.txt" || return 1
  # The views of the product (D07.8): `vw run <name>` and the launcher find them there.
  install -d -m 755 "$OUT/rootfs/usr/share/$PRODUCT_ID/views" || return 1
  install -m 644 views/examples/*.view "$OUT/rootfs/usr/share/$PRODUCT_ID/views/" || return 1
  # os-launcher (T08.13, D08.10): what `rang launcher` starts.
  install -m 755 "$OUT/bin/os-launcher" "$OUT/rootfs/usr/libexec/os/os-launcher" || return 1
  # The login on the first console of the installed system and the status line of
  # `rang session` (T08.1, T08.10): content of the product, which the installer copies, and
  # so not files of overlay/ (D02.15). On this medium only os-status is used.
  install -m 755 cli/data/session/os-greetd cli/data/session/session-tty cli/data/session/os-status \
    "$OUT/rootfs/usr/libexec/os/" || return 1
  # The desktop session (T08.3, D08.3; T08.22): the script that starts it, the configuration of
  # sway and foot, and the packages that make it. On every medium, because the installer copies
  # them from it, and nothing of it in /etc: the packages have files of their own there. The
  # wallpaper of each theme (T08.21) is not on core-vm, for its size; `rang theme` names the one
  # that is there.
  share=usr/share/$PRODUCT_ID
  install -d -m 755 "$OUT/rootfs/$share/sway" "$OUT/rootfs/$share/xdg/foot" || return 1
  if [ "$VARIANT" != core-vm ]; then
    install -d -m 755 "$OUT/rootfs/$share/wallpaper" &&
      install -m 644 assets/wallpaper/*.png "$OUT/rootfs/$share/wallpaper/" || return 1
  fi
  sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" cli/data/session/sway.config > "$OUT/rootfs/$share/sway/config" &&
    sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" cli/data/session/foot.ini > "$OUT/rootfs/$share/xdg/foot/foot.ini" &&
    sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" cli/data/session/launcher.ini > "$OUT/rootfs/$share/xdg/foot/launcher.ini" &&
    sed "s|@PRODUCT_ID@|$PRODUCT_ID|g" cli/data/session/session-sway > "$OUT/rootfs/usr/libexec/os/session-sway" &&
    chmod 755 "$OUT/rootfs/usr/libexec/os/session-sway" &&
    desktop_packages > "$OUT/rootfs/$share/desktop.packages" &&
    desktop_services > "$OUT/rootfs/$share/desktop.services" || return 1
  # `rang priv` on the installed system (T06.2, D06.8), which the installer copies: its daemon
  # and the question on console 12, two more names of rang, the service, the rules as shipped,
  # and what an approved command is run with (T03.4, D03.4). No runlevel of this medium has it.
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/os-privd" || return 1
  ln -sf /usr/bin/rang "$OUT/rootfs/usr/libexec/os/os-priv-prompt" || return 1
  install -m 755 cli/data/priv/priv-run "$OUT/rootfs/usr/libexec/os/priv-run" || return 1
  install -m 755 cli/data/priv/os-privd "$OUT/rootfs/etc/init.d/os-privd" || return 1
  install -m 644 cli/data/priv/priv.policy "$OUT/rootfs/usr/share/$PRODUCT_ID/priv.policy" || return 1
  # The OS context an agent reads (T06.6, D06.5): /etc/claude-code/CLAUDE.md and the seven
  # skills, written from templates/agent/ with the recipe's product name, id and version,
  # then checked against the tools just built. A verb the text names and the tools do not
  # have, a file over its token ceiling or a product id written out in a source stops the
  # build here (scripts/agent-context says what is checked).
  sh scripts/agent-context source || { echo "build.sh: the agent context's sources do not pass" >&2; return 1; }
  sh scripts/agent-context render "$OUT/rootfs" || { echo "build.sh: cannot write the agent context" >&2; return 1; }
  sh scripts/agent-context check --root "$OUT/rootfs" --bin "$OUT/bin" --owner \
    || { echo "build.sh: the agent context does not pass its check" >&2; return 1; }
  render_os_release
  printf '%s\n' "$HOSTNAME" > "$OUT/rootfs/etc/hostname"
  cp "$OUT/os-release" "$OUT/rootfs/etc/os-release"
  login_text "$OUT/rootfs/etc" || return 1
  # Where the source of the packages is (F183, D01.7), for next to the ISO. It stops the build if
  # a package has no licence field.
  if has_net_pack; then set -- "$OUT/net-pack.installed"; else set --; fi
  /tmp/licences sources "$OUT/rootfs" /lib/apk/db/installed "$OUT/local.lock" "$OUT/$PRODUCT_ID.sources.txt" "$@" \
    || die "cannot write where the source of the packages is"
  ln -sf /bin/busybox "$OUT/rootfs/sbin/init" 2>/dev/null || true
  chmod 755 "$OUT/rootfs/init"
  # OpenRC: the services of each runlevel come from the recipe (per variant, D03.1).
  for sv in $SERVICES_SYSINIT; do enable sysinit "$sv"; done
  for sv in $SERVICES_BOOT; do enable boot "$sv"; done
  for sv in $SERVICES_DEFAULT; do enable default "$sv"; done
  # OpenRC's cache of what every service depends on, where it looks for one at boot. Without it
  # each boot reads all the scripts in /etc/init.d first, longer than any service takes to start
  # (T03.2). OpenRC makes a new one by itself when a file it was made from is newer.
  chroot "$r" /usr/libexec/rc/bin/rc-depend -u >/dev/null && [ -s "$r/run/openrc/deptree" ] \
    || die "OpenRC cannot read the dependencies of its services"
  mkdir -p "$r/var/cache/rc" && mv "$r/run/openrc/deptree" "$r/run/openrc/depconfig" "$r/var/cache/rc/" \
    && rm -rf "$r/run/openrc" || die "cannot write $r/var/cache/rc"
  rm -rf "$r"/usr/share/man "$r"/usr/share/doc "$r"/usr/share/info "$r"/usr/include "$r"/usr/src
  # Left by the installation above, and no part of the image (D02.6): apk.log is apk's
  # record of it (the build's command line, paths and clock); /etc/machine-id is a random
  # id dbus's install script draws (desktop), which every machine booting this image would
  # share. The machine-id and dbus services make one at boot when there is none.
  rm -rf "$OUT/rootfs/var/cache/apk"/* "$OUT/rootfs/lib/apk/db/scripts.tar" \
    "$OUT/rootfs/var/log/apk.log" "$OUT/rootfs/etc/machine-id" 2>/dev/null || true

  # CLI catalogue (T07.4, D07.5), its fixed part: the reviewed entries, a source of
  # `vw catalog build` on the running system, and the attribution of the tldr-pages text
  # (CC BY 4.0) that the summaries of the seed below are taken from.
  cat_dir=$r/usr/share/$PRODUCT_ID/catalog
  mkdir -p "$cat_dir/reviewed" || die "cannot create $cat_dir"
  install -m 644 views/catalog/*.cat "$cat_dir/reviewed/" || die "cannot install the reviewed catalogue entries"
  cat views/catalog/ATTRIBUTION.head commands/ATTRIBUTION > "$cat_dir/ATTRIBUTION" || die "cannot write $cat_dir/ATTRIBUTION"

  # Deterministic packing (D02.6). Times: nothing in the image is newer than the epoch. A
  # file that came out of a package keeps the time the package gave it (the same in every
  # build, and what a compiled Python file is checked against); everything the build made
  # or touched gets the epoch. Order: the paths sorted bytewise. Header fields: inodes
  # renumbered in that order and no device number (--reproducible); owners and modes are
  # the root filesystem's own, set by the packages and by the lines above. Compression:
  # INITRD_COMPRESS, which names a fixed number of threads.
  touch -d "@$EPOCH" "$OUT/.epoch" || die "cannot create $OUT/.epoch"
  set_times() { find "$r" -newer "$OUT/.epoch" -exec touch -h -d "@$EPOCH" {} + || die "cannot set the times of $r"; }
  set_times
  # The font caches (desktop), made again now that the times are set. fontconfig uses a cache
  # only if the time in it is that of its font directory. The package's script made them as
  # the fonts were unpacked, with the time of that moment: other bytes in each build, and none
  # of them ever used (F132).
  if [ -x "$r/usr/bin/fc-cache" ]; then
    rm -rf "$r"/var/cache/fontconfig/*
    chroot "$r" /usr/bin/fc-cache --system-only --force > /dev/null \
      && [ -n "$(find "$r/var/cache/fontconfig" -type f -name '*.cache-*')" ] || die "cannot make the font caches of $r"
    set_times
  fi
  # The catalogue seed: one short entry per command on the image's PATH, which
  # `vw catalog find` reads. The vw built above writes it from the reviewed entries, the
  # descriptions of the commands database and the package descriptions of this root's apk
  # database; no program of the image is run. It is written here, between the times and
  # the archive, because it records the size and time of every command's file: on the
  # booted image a command is unchanged when they are what the seed says.
  "$OUT/bin/vw" catalog build --root "$r" --image --commands commands/generated \
    --reviewed views/catalog --out "$cat_dir" || die "the catalogue build failed"
  touch -h -d "@$EPOCH" "$cat_dir" "$cat_dir/built.cat" "$cat_dir/built.stamps" || die "cannot set the times of $cat_dir"
  rm -f "$OUT/.epoch" "$OUT/initrd.img"
  # verify-root compares the root filesystem itself: it needs no archive of it.
  if [ "${BUILD_VERIFY:-}" = root ]; then return 0; fi
  (cd "$r" && find . -mindepth 1 | sed 's|^\./||' | LC_ALL=C sort \
    | cpio -o -H newc --quiet --reproducible > "../.initrd.cpio") || die "cpio failed"
  $INITRD_COMPRESS < "$OUT/.initrd.cpio" > "$OUT/initrd.img" || die "$INITRD_COMPRESS failed"
  rm -f "$OUT/.initrd.cpio"
  echo "built $OUT/initrd.img"
}

# rootfs_list <dir> <list>: writes to <list> what a root filesystem holds, sorted by path: the
# mode and time of every entry, the SHA-256 of every file, the target of every link. Not the
# owner: the off-Alpine side of this script hands out/ to the caller when the container is
# done. No pipes: whatever cannot be read, looked at or written makes it fail, or a list
# without a file could pass for the list of all of them.
rootfs_list() {
  (cd "$1" \
    && find . -mindepth 1 -exec stat -c '%n mode %a time %Y' {} + \
    && find . -type f -exec sha256sum {} + \
    && find . -type l -exec sh -c 'for p; do t=$(readlink "$p") || exit 1; echo "$p -> $t"; done' sh {} +
  ) > "$2.read" \
    && sed 's/^\([0-9a-f]\{64\}\)  \(.*\)$/\2 sha256 \1/' "$2.read" > "$2.lines" \
    && LC_ALL=C sort "$2.lines" > "$2" && rm "$2.read" "$2.lines" && [ -s "$2" ]
}

# same_roots: do $OUT/rootfs and $OUT/.verify/rootfs hold the same? Says so, or lists what
# differs and returns 1. If one of them cannot be read whole there is no answer: exit 2.
same_roots() {
  second=$OUT/.verify
  rootfs_list "$OUT/rootfs" "$second/.rootfs.first" || die "verify: not compared: cannot read all of $OUT/rootfs" 2
  rootfs_list "$second/rootfs" "$second/.rootfs.second" || die "verify: not compared: cannot read all of $second/rootfs" 2
  if cmp -s "$second/.rootfs.first" "$second/.rootfs.second"; then
    echo "verify: $OUT/rootfs and $second/rootfs hold the same files, modes and times"
    return 0
  fi
  echo "verify: $OUT/rootfs (<) and $second/rootfs (>) differ in, first 20 lines:"
  diff "$second/.rootfs.first" "$second/.rootfs.second" | grep '^[<>]' | head -n 20
  return 1
}

# verify-root: the part of verify that costs little (F132). The root filesystem of the
# variant is made a second time, in a container of its own, into out/.verify/ next to the
# first, and the two are compared: content, modes, times, links. That finds what an install
# script of a package or this script writes differently each time. The programs of cli/ and
# views/ are not compiled again but taken from the first build, and nothing is packed: that
# those are the same in two builds is for verify. Exit 0 if the two hold the same, 1 if not, 2
# if there is no first, the second cannot be made or one of them cannot be read whole.
verify_root() {
  [ -d "$OUT/rootfs" ] && [ -d "$OUT/bin" ] || die "verify-root: no first build in $OUT: ./build.sh all" 2
  echo "verify-root: first root: $OUT/rootfs, already there; the second goes into $OUT/.verify"
  BUILD_VERIFY=root sh "$SELF" rootfs || die "verify-root: the second root cannot be made" 2
  same_roots && return 0
  echo "verify-root: if $OUT/rootfs was built from an older tree, rebuild it (./build.sh all) and try again"
  return 1
}

# verify: D02.6's check that the build is reproducible. Two builds of this tree, each in
# its own container, must give the same UKI, byte for byte: the one in out/ (built here if
# it is not there; one left by an older tree is rebuilt with `./build.sh all`) and a second
# one made from scratch in out/.verify/. Prints `UKI identical` and the SHA-256 and exits
# 0, or names the first section of the UKI that differs, lists what differs in the root
# filesystems behind it, and exits 1 (scripts/uki-diff). The ISO, the SBOM and sources.txt of the two
# builds are compared as well and reported, but they are not part of the verdict.
verify() {
  uki=$OUT/$PRODUCT_ID.efi; second=$OUT/.verify
  if [ -f "$uki" ]; then
    echo "verify: first build: $uki, already there"
  else
    echo "verify: first build: ./build.sh all"
    sh "$SELF" all || die "verify: the first build failed"
  fi
  echo "verify: second build, from scratch, into $second"
  BUILD_VERIFY=1 sh "$SELF" all || die "verify: the second build failed"
  rc=0
  sh scripts/uki-diff "$uki" "$second/$PRODUCT_ID.efi" || rc=$?
  if [ "$rc" -eq 1 ] && [ -d "$OUT/rootfs" ] && [ -d "$second/rootfs" ]; then
    same_roots || true
    echo "verify: if $uki was built from an older tree, rebuild it (./build.sh all) and verify again"
  fi
  if [ "$rc" -eq 0 ]; then
    for f in "$PRODUCT_ID.iso" "$PRODUCT_ID.cdx.json" "$PRODUCT_ID.sources.txt"; do
      [ -f "$OUT/$f" ] && [ -f "$second/$f" ] || { echo "verify: $f not compared (not in both builds)"; continue; }
      if cmp -s "$OUT/$f" "$second/$f"; then
        echo "verify: $f identical too (sha256 $(sha256sum < "$OUT/$f" | cut -d' ' -f1))"
      else
        echo "verify: $f differs between the two builds (not part of the verdict)"
      fi
    done
  fi
  return "$rc"
}

if [ "$CMD" = "" ]; then die "usage: $0 {check|lock|rootfs|efi|iso|sbom|all|verify|verify-root|views|cli|cli-tests|os-verify|guest-check|rollback-check|wallpaper}" 2; fi
case "$CMD" in
  check|lock|rootfs|efi|iso|sbom|all|verify|verify-root|views|cli|cli-tests|os-verify|guest-check|rollback-check|wallpaper) ;;
  *) die "unknown subcommand: $CMD" 2 ;;
esac

# check is pure POSIX awk/sh over the recipe files: no apk, no alpine image needed.
if [ "$CMD" = check ]; then check; exit $?; fi

# Every other command builds from recipe.conf (and user.conf): they must pass the same
# checks first, so a mistyped key or value stops the build here instead of being ignored.
check_recipe recipe.conf user.conf || exit 2
select_variant
# Check the actual value too, including any recipe variable expansions.
case "$CMDLINE" in *os.test*) die "os.test is reserved for TEST_IMAGE=1, not CMDLINE" 2 ;; esac
# The second build of `verify` goes next to the first, in its own directory.
[ -z "${BUILD_VERIFY:-}" ] || OUT=$OUT/.verify

# verify runs the builds as commands of their own (a container each, off Alpine).
if [ "$CMD" = verify ]; then verify; exit $?; fi
if [ "$CMD" = verify-root ]; then verify_root; exit $?; fi

if ! in_alpine; then
  command -v docker >/dev/null || die "docker not found"
  # SOURCE_DATE_EPOCH passes through when it is set; BUILD_EPOCH is the commit time the
  # build falls back to (need_epoch), read here because the container has no git, as is
  # BUILD_ID.
  BUILD_EPOCH=$(git log -1 --format=%ct 2>/dev/null) || BUILD_EPOCH=
  BUILD_ID=$(build_id)
  exec docker run --rm -e HOST_UID="$(id -u)" -e HOST_GID="$(id -g)" -e VARIANT="$VARIANT" -e CI \
    -e SOURCE_DATE_EPOCH -e BUILD_EPOCH="$BUILD_EPOCH" -e BUILD_ID="$BUILD_ID" -e BUILD_VERIFY="${BUILD_VERIFY:-}" -e TEST_IMAGE="$TEST_IMAGE" \
    -v "$PWD":/src -w /src "alpine:${ALPINE_BRANCH#v}" sh /src/build.sh "$CMD"
fi

# One build at a time in a checkout (F124): the chown below would take the setuid bits and the
# groups from the root filesystem another build is packing. The lock is on the directory itself
# and ends with this process, however that ends; every container sees the same one.
exec 9< .
flock -n 9 || die "another build is running in this checkout, and two at once damage each other: wait for its end, or build in a copy of the checkout"

# However the build ends, out/ goes back to the user who started the container.
if [ -n "${HOST_UID:-}" ]; then trap 'chown -R "$HOST_UID:$HOST_GID" out 2>/dev/null || true' EXIT; fi

# A second build starts from nothing: no file of an earlier one may stand in for its own.
if [ -n "${BUILD_VERIFY:-}" ]; then rm -rf "$OUT"; fi

# Each is called as a command of its own, never as `rootfs || ...` or in an `if`, and so are the
# functions they call (cli, views, install_tools): there the shell turns errexit off for all that
# the function runs, and a step that fails is passed over (F62).
case "$CMD" in
  rootfs) rootfs ;;
  efi) efi ;;
  iso) iso ;;
  views) views ;;
  cli) cli ;;
  os-verify) os_verify ;;
  cli-tests) cli_tests ;;
  guest-check) guest_check ;;
  rollback-check) rollback_check ;;
  wallpaper) wallpaper ;;
  lock) lock ;;
  sbom) sbom ;;
  all) check; rootfs; iso; sbom ;;
esac
