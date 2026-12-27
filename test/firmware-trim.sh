#!/bin/sh
# Usage: test/firmware-trim.sh                 the check: no network, no VM (test/ci.d/T02.16.list)
#        NET=1 test/firmware-trim.sh           the measurement, against the Alpine mirror
#        NET=1 test/firmware-trim.sh record    the measurement, then rewrites the recorded table
#
# T02.16 (R02.7 of plan/design/02-boot-image.md): how much smaller an install is with the
# `linux-firmware-<vendor>` packages of one machine than with the `linux-firmware`
# meta-package, which `linux-lts` pulls when no other package provides its firmware
# dependency.
#
# Where the package sets come from. The sets of MACHINES below were written by hand when they
# were measured, before the installer picked anything: one machine description for each
# wireless family of tiers 1 and 2 of D03.13 (03-base-system.md) with one of the two graphics
# vendors of those tiers, and for each the vendor packages named after its parts. Since
# T11.20 the installer picks its packages from the devices; test/installer-firmware.sh
# describes the same four machines to it and compares its pick with the third field, so the
# numbers are of what the installer picks. The microcode images it adds (intel-ucode,
# amd-ucode) are not in the sets.
#
# The check (the default, what CI runs) guards the property and not the numbers:
#   - no set of a described machine is a quarter or more of the meta-package's firmware.
#     Why a quarter: the largest set (the Intel one) is under a fifth of it and the others
#     under a tenth, so one wireless family and one graphics vendor pass with room to spare,
#     while two large families together, a package of the 100 MiB class no laptop of the
#     tiers needs, or the meta-package itself do not;
#   - every package of every set exists in the pinned branch;
#   - the installer's own base set keeps the meta-package out.
# It reads test/fixtures/firmware-trim.table, the sizes and dependencies the package index of
# the pinned branch gives for the packages built from the linux-firmware source, and needs
# no network: a mirror that is down or a package update must not fail CI (F57). The table is
# stale, and the check fails, when the firmware version in it is not the one the lock files
# pin, or its branch is not the recipe's: then run the measurement with `record`.
#
# The measurement (NET=1) runs `apk add --simulate` on an empty root for the set R02.7 was
# measured with, once as it is (the baseline: the meta-package) and once with each set, and
# prints the totals apk reports and the firmware part of each. It needs apk: on another
# system it runs in a container of the recipe's Alpine branch (docker). It also compares the
# recorded table with the index of today. Its output between the BEGIN and END markers is
# what R02.7 records.
#
# One `ok` / `FAIL` line per check; exits non-zero if a check failed. Nothing is installed
# and nothing here is secret.
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"

TABLE=$TESTDIR/fixtures/firmware-trim.table
INSTALLER=$ROOT/overlay/usr/sbin/installer
META=linux-firmware
NONE=linux-firmware-none
# The package set of R02.7's measurement of 2026-12-24.
BASELINE_SET="alpine-base linux-lts mkinitfs cryptsetup e2fsprogs systemd-boot secureboot-hook"
# <id>|<machine description>|<vendor packages>
MACHINES='intel-be200|Intel BE200 wireless and Bluetooth, Intel graphics|linux-firmware-intel linux-firmware-i915 linux-firmware-xe
amd-mediatek|AMD processor and graphics, MediaTek mt7921/mt7922/mt7925 wireless and Bluetooth|linux-firmware-amdgpu linux-firmware-amd-ucode linux-firmware-mediatek
intel-realtek|Intel graphics, Realtek rtw89 wireless and Bluetooth|linux-firmware-i915 linux-firmware-xe linux-firmware-rtw89 linux-firmware-rtl_bt
amd-qualcomm|AMD processor and graphics, Qualcomm ath12k wireless and Bluetooth|linux-firmware-amdgpu linux-firmware-amd-ucode linux-firmware-ath12k linux-firmware-qca'

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
die() { echo "firmware-trim: $*" >&2; exit 2; }

mib() { awk -v b="$1" 'BEGIN { printf "%.1f", b / 1048576 }'; }
percent() { awk -v a="$1" -v b="$2" 'BEGIN { if (b > 0) printf "%.1f", 100 * a / b; else printf "?" }'; }

# closure <package>...: "<bytes> <count> <names missing from the table>" of the named
# packages and what they depend on, by the table in $TABLE.
closure() {
	awk -v want="$*" '
		/^#/ || NF == 0 { next }
		{ size[$1] = $2; deps[$1] = ""; for (i = 3; i <= NF; i++) deps[$1] = deps[$1] " " $i }
		END {
			n = split(want, q, " ")
			for (i = 1; i <= n; i++) if (!(q[i] in size)) missing = missing " " q[i]
			head = 1
			while (head <= n) {
				p = q[head++]
				if ((p in seen) || !(p in size)) continue
				seen[p] = 1; bytes += size[p]; count++
				m = split(deps[p], d, " ")
				for (j = 1; j <= m; j++) q[++n] = d[j]
			}
			printf "%d %d%s\n", bytes, count, missing
		}' "$TABLE"
}

# table_field <key>: the value of <key> in the table's "# branch=... firmware=..." line.
table_field() { sed -n "s/^# branch=.*/&/p" "$TABLE" | head -n1 | tr ' ' '\n' | sed -n "s/^$1=//p"; }

# machines_below_quarter: one line per package of a set that the table does not have, one
# line per set against the bound. Used by the check (recorded table) and by the measurement
# (the index of today).
machines_below_quarter() {
	set -- $(closure "$META")
	meta_bytes=$1 meta_count=$2
	if [ "$meta_bytes" -le 0 ] || [ $# -gt 2 ]; then
		bad "the table has the meta-package $META and what it depends on"
		return
	fi
	echo "the meta-package $META: $meta_count packages, $(mib "$meta_bytes") MiB of firmware installed; a quarter is $(mib $((meta_bytes / 4))) MiB"
	printf '%s\n' "$MACHINES" > "$scratch/machines"
	while IFS='|' read -r id desc pkgs; do
		set -- $(closure $pkgs)
		bytes=$1 count=$2; shift 2
		if [ $# -gt 0 ]; then
			bad "$id: every package of the set exists in $branch (absent: $*)"
			continue
		fi
		ok "$id: every package of the set exists in $branch ($pkgs)"
		line="$id ($desc): $count packages, $(mib "$bytes") MiB of firmware, $(percent "$bytes" "$meta_bytes")% of the meta-package"
		if [ $((bytes * 4)) -lt "$meta_bytes" ]; then
			ok "$line, below a quarter"
		else
			bad "$line, below a quarter"
		fi
	done < "$scratch/machines"
}

# ---------------------------------------------------------------------------
# the check: no network
# ---------------------------------------------------------------------------
check() {
	[ -r "$TABLE" ] || { bad "the recorded table $TABLE is there"; return; }
	branch=$(table_field branch)
	version=$(table_field firmware)

	# Staleness, against what the repository pins: the recipe's branch, and the firmware
	# version of the lock files (every package of the source carries the same version).
	if [ -n "$branch" ] && [ "$branch" = "$ALPINE_BRANCH" ]; then
		ok "the recorded table is of the recipe's Alpine branch ($ALPINE_BRANCH)"
	else
		bad "the recorded table is of the recipe's Alpine branch ($ALPINE_BRANCH; the table: ${branch:-none}): run NET=1 test/firmware-trim.sh record"
	fi
	pins=$(cat "$ROOT"/recipe.lock "$ROOT"/recipe/*.lock 2>/dev/null | awk '$1 ~ /^linux-firmware/ { print $2 }' | sort -u)
	if [ -z "$pins" ]; then
		bad "a lock file pins a linux-firmware package to compare the table's version with"
	elif [ "$pins" = "$version" ]; then
		ok "the recorded table is of the firmware version the lock files pin ($version)"
	else
		bad "the recorded table is of the firmware version the lock files pin ($(echo $pins); the table: ${version:-none}): run NET=1 test/firmware-trim.sh record"
	fi

	# The installer's own set, read from the installer itself.
	base=$installer_base
	others=$(printf '%s\n' $base | grep '^linux-firmware' | grep -v -x "$NONE" | tr '\n' ' ' || true)
	set -- $(closure "$NONE")
	if [ -z "$(installer_list BASE_PACKAGES)" ] || [ -z "$(installer_list NETWORK_PACKAGES)" ]; then
		bad "BASE_PACKAGES and NETWORK_PACKAGES of $INSTALLER were read"
	elif printf '%s\n' $base | grep -q -x "$NONE" && [ -z "$others" ] && [ "$1" = 0 ] && [ $# = 2 ]; then
		ok "the installer's fixed set names $NONE (0 bytes in $branch) and no other firmware package: linux-lts does not pull the meta-package"
	else
		bad "the installer's fixed set names $NONE (in $branch, 0 bytes) and no other firmware package (it names: $(printf '%s\n' $base | grep '^linux-firmware' | tr '\n' ' '))"
	fi

	machines_below_quarter
	echo "note - that the installer picks these sets for these machines is checked by test/installer-firmware.sh"
}

# ---------------------------------------------------------------------------
# the measurement: needs apk and the mirror
# ---------------------------------------------------------------------------

# index_table <apk query output>: the table lines, "<name> <installed bytes> <dependencies
# among these packages>", sorted by name.
index_table() {
	awk '
		function flush() { if (name != "") { size[name] = bytes; deps[name] = d }; name = "" }
		function more(from) { for (i = from; i <= NF; i++) { x = $i; sub(/[<>=~].*$/, "", x); d = d " " x } }
		/^Name: / { flush(); name = $2; bytes = 0; d = ""; field = ""; next }
		/^Installed-Size: / { bytes = $2; field = ""; next }
		/^Depends: / { field = "depends"; more(2); next }
		# A long list goes on in indented lines.
		/^[ \t]/ { if (field == "depends") more(1); next }
		{ field = "" }
		END {
			flush()
			for (p in size) {
				line = p " " size[p]
				m = split(deps[p], a, " ")
				for (j = 1; j <= m; j++) if (a[j] in size) line = line " " a[j]
				print line
			}
		}' | sort
}

# row <id> <base set> <packages named> <description>: one `apk add --simulate` on the empty
# root; prints one table row, sets row_bytes to the firmware it resolves to and row_total to
# apk's own total in MiB (empty if apk gave another unit).
row() {
	row_bytes= row_total=
	out=$(a add --simulate $2 $3 2>&1) || {
		printf '%s\n' "$out" | sed 's/^/  /'
		bad "$1: apk add --simulate resolved the set"
		return 1
	}
	total=$(printf '%s\n' "$out" | sed -n 's/^OK: \(.*\)$/\1/p' | tail -n1)
	printf '%s\n' "$out" | sed -n 's/^( *[0-9]*\/[0-9]*) Installing \([^ ]*\) (.*$/\1/p' > "$scratch/installed"
	set -- "$1" "$4" "$3" $(awk '
		NR == FNR { if ($0 !~ /^#/ && NF) size[$1] = $2; next }
		$1 in size { n++; b += size[$1] }
		END { printf "%d %d", n, b }' "$TABLE" "$scratch/installed")
	row_bytes=$5
	row_total=$(printf '%s\n' "$total" | sed -n 's/^\([0-9.]*\) MiB in .*$/\1/p')
	echo "| $1 | $2 | ${3:-none named} | $total | $4 | $(mib "$5") MiB | $(percent "$5" "${meta_row_bytes:-$5}")% |"
}

measure() {
	record=$1
	command -v apk >/dev/null || die "the measurement needs apk"
	mkdir -p "$scratch/root" "$scratch/cache"
	main=$ALPINE_MIRROR/$ALPINE_BRANCH/main
	community=$ALPINE_MIRROR/$ALPINE_BRANCH/community
	# An empty root of its own, the pinned keys (D09.9) and the recipe's branch: the answer
	# depends neither on what this system has installed nor on its repositories file.
	a() {
		apk --root "$scratch/root" --cache-dir "$scratch/cache" --keys-dir "$ROOT/keys/alpine" --arch "$ARCH" \
			--repositories-file /dev/null -X "$main" -X "$community" "$@" < /dev/null
	}
	branch=$ALPINE_BRANCH
	echo "=== T02.16 firmware trim BEGIN ==="
	echo "date (UTC): $(date -u +%Y-%m-%d)"
	echo "Alpine branch: $ALPINE_BRANCH, mirror: $ALPINE_MIRROR, arch: $ARCH"
	echo "apk: $(apk --version)"
	a add --initdb >/dev/null 2>&1 || true
	i=0
	# F13: a transient mirror or DNS failure is retried.
	until upd=$(a update 2>&1); do
		i=$((i + 1))
		if [ "$i" -ge 3 ]; then
			printf '%s\n' "$upd" | sed 's/^/index: /'
			bad "the package index of $ALPINE_BRANCH was fetched"
			echo "=== T02.16 firmware trim END ==="
			return
		fi
		sleep 3
	done
	printf '%s\n' "$upd" | sed 's/^/index: /'
	ok "the package index of $ALPINE_BRANCH was fetched and verified with the pinned keys"

	q=$(a query --from repositories --fields name,version,installed-size,depends --match origin "$META" 2>&1) || true
	versions=$(printf '%s\n' "$q" | sed -n 's/^Version: //p' | sort -u)
	recorded=$TABLE
	TABLE=$scratch/table
	{
		echo "# Installed size in bytes, and dependencies among these packages, of every package built"
		echo "# from the $META source, as the package index of the Alpine branch below gives"
		echo "# them. Written by \`NET=1 test/firmware-trim.sh record\` (T02.16) and read by"
		echo "# test/firmware-trim.sh. Do not edit by hand."
		echo "# branch=$ALPINE_BRANCH firmware=$versions recorded=$(date -u +%Y-%m-%d)"
		printf '%s\n' "$q" | index_table
	} > "$TABLE"
	npk=$(grep -c -v '^#' "$TABLE" || true)
	if [ "$npk" -gt 1 ] && [ "$(printf '%s\n' "$versions" | wc -l)" = 1 ] && [ -n "$versions" ]; then
		ok "the index has $npk packages of the $META source, all of version $versions"
	else
		printf '%s\n' "$q" | head -n 20 | sed 's/^/  /'
		bad "the index has the packages of the $META source, all of one version (found $npk, versions: $(echo $versions))"
		echo "=== T02.16 firmware trim END ==="
		return
	fi

	echo
	echo "the set of R02.7: $BASELINE_SET"
	echo "the installer's base set (BASE_PACKAGES and NETWORK_PACKAGES of overlay/usr/sbin/installer): $installer_base"
	echo
	echo "| set | what it is | firmware packages named | \`apk add --simulate\` | firmware packages resolved | firmware, installed | of the meta-package |"
	echo "|---|---|---|---|---|---|---|"
	meta_row_bytes=
	row baseline "$BASELINE_SET" "" "the set of R02.7 as it is: \`linux-lts\` pulls \`$META\`" || true
	meta_row_bytes=$row_bytes meta_total=$row_total
	row no-firmware "$BASELINE_SET" "$NONE" "the same set with no firmware at all" || true
	none_total=$row_total
	union=
	printf '%s\n' "$MACHINES" > "$scratch/machines"
	: > "$scratch/agree"
	while IFS='|' read -r id desc pkgs; do
		row "$id" "$BASELINE_SET" "$pkgs" "$desc" || continue
		union="$union $pkgs"
		echo "$id $row_bytes ${row_total:-?} $pkgs" >> "$scratch/agree"
	done < "$scratch/machines"
	union=$(echo $(printf '%s\n' $union | sort -u))
	row all-four "$BASELINE_SET" "$union" "the four sets together (no machine: every family named above)" || true
	row installer "$installer_base" "" "what the installer installs on a machine that needs no firmware: its base set as it is" || true
	echo
	echo "apk's totals are installed sizes, the sum over the packages of the size the index gives; the"
	echo "firmware columns count the packages of the $META source among those apk would install."
	echo "Not counted on either side, being other sources that the meta-package does not pull either:"
	echo "processor microcode for Intel (intel-ucode) and audio DSP firmware (sof-firmware)."
	echo

	[ -n "$meta_row_bytes" ] || { echo "=== T02.16 firmware trim END ==="; return; }
	# The same answer three ways: apk's solver, apk's own totals, and the closure the check
	# computes from the table.
	set -- $(closure "$META")
	if [ "$1" = "$meta_row_bytes" ]; then
		ok "baseline: the table's closure of $META is the firmware apk's solver resolves ($2 packages, $1 bytes)"
	else
		bad "baseline: the table's closure of $META ($1 bytes) is the firmware apk's solver resolves ($meta_row_bytes bytes)"
	fi
	if [ -n "$meta_total" ] && [ -n "$none_total" ]; then
		if awk -v m="$meta_total" -v n="$none_total" -v b="$meta_row_bytes" 'BEGIN { d = m - n - b / 1048576; exit !(d < 0.15 && d > -0.15) }'; then
			ok "baseline: apk's total with the meta-package less its total without firmware ($meta_total - $none_total MiB) is that firmware ($(mib "$meta_row_bytes") MiB)"
		else
			bad "baseline: apk's total with the meta-package less its total without firmware ($meta_total - $none_total MiB) is that firmware ($(mib "$meta_row_bytes") MiB)"
		fi
	else
		echo "apk's totals are not both in MiB: not compared with the sizes of the index"
	fi
	while read -r id bytes total pkgs; do
		set -- $(closure $pkgs)
		if [ "$1" = "$bytes" ]; then
			ok "$id: the table's closure of the set is the firmware apk's solver resolves ($2 packages, $1 bytes)"
		else
			bad "$id: the table's closure of the set ($1 bytes) is the firmware apk's solver resolves ($bytes bytes)"
		fi
		if [ "$total" != "?" ] && [ -n "$meta_total" ] && awk -v t="$total" -v m="$meta_total" 'BEGIN { exit !(t < m) }'; then
			ok "$id: apk add --simulate reports a total below the baseline ($total MiB against $meta_total MiB)"
		else
			bad "$id: apk add --simulate reports a total below the baseline ($total MiB against ${meta_total:-?} MiB)"
		fi
	done < "$scratch/agree"
	machines_below_quarter

	if [ "$record" = record ]; then
		echo "=== T02.16 table BEGIN ==="
		cat "$TABLE"
		echo "=== T02.16 table END ==="
	elif [ -r "$recorded" ] && [ "$(grep -v '^# branch=' "$recorded")" = "$(grep -v '^# branch=' "$TABLE")" ] &&
		[ "$(TABLE=$recorded table_field branch) $(TABLE=$recorded table_field firmware)" = "$ALPINE_BRANCH $versions" ]; then
		ok "the recorded table (test/fixtures/firmware-trim.table) is what the index of $ALPINE_BRANCH gives today"
	else
		bad "the recorded table (test/fixtures/firmware-trim.table) is what the index of $ALPINE_BRANCH gives today: run NET=1 test/firmware-trim.sh record"
	fi
	echo "note - that the installer picks these sets for these machines is checked by test/installer-firmware.sh"
	echo "=== T02.16 firmware trim END ==="
}

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
# The two fixed lists of the installer: the base set, and the network, time and log (T11.21).
installer_list() { sed -n "s/^$1=\"\(.*\)\"\$/\\1/p" "$INSTALLER"; }
installer_base="$(installer_list BASE_PACKAGES) $(installer_list NETWORK_PACKAGES)"

mode=${1:-}
case $mode in
	'' | record | guest | guest-record) ;;
	*) die "unknown argument: $mode (usage: at the head of $0)" ;;
esac

# Inside the container: the measurement itself.
case $mode in
	guest) measure ""; exit $fail ;;
	guest-record) measure record; exit $fail ;;
esac

if [ "${NET:-}" != 1 ]; then
	[ -z "$mode" ] || die "$mode needs the network: NET=1 $0 $mode"
	check
	exit $fail
fi

if [ -f /etc/alpine-release ]; then
	out=$(sh "$0" "guest${mode:+-$mode}") && rc=0 || rc=$?
else
	command -v docker >/dev/null || die "the measurement needs apk (Alpine) or docker"
	out=$(docker run --rm -v "$ROOT":/src:ro -w /src "alpine:${ALPINE_BRANCH#v}" \
		sh /src/test/firmware-trim.sh "guest${mode:+-$mode}") && rc=0 || rc=$?
fi
printf '%s\n' "$out" | sed '/^=== T02.16 table BEGIN ===$/,/^=== T02.16 table END ===$/d'
if [ "$mode" = record ]; then
	if [ "$rc" = 0 ] && printf '%s\n' "$out" | grep -q '^=== T02.16 table END ===$'; then
		printf '%s\n' "$out" | sed -n '/^=== T02.16 table BEGIN ===$/,/^=== T02.16 table END ===$/p' | sed '1d;$d' > "$TABLE"
		ok "the recorded table was rewritten: test/fixtures/firmware-trim.table"
	else
		bad "the measurement passed, so the recorded table was rewritten"
	fi
fi
[ "$rc" = 0 ] || fail=1
exit $fail
