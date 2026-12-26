#!/bin/sh
# T06.6 end-to-end: the OS context an agent reads (D06.5): /etc/claude-code/CLAUDE.md and
# the seven skills, where Claude Code reads them, in the image and on an installed system.
#
#   1. on the host: the sources pass (no product id or name written out), a render from the
#      recipe passes scripts/agent-context check against the tools the build made
#      (out/bin: ao, rang, vw), and the check fails, saying why, on each defect planted in
#      a copy: a missing file, a file over its token ceiling, a verb, a second word or a
#      flag the tools do not have, a stub named as if it worked, a built verb named as
#      not built, a placeholder left in, a view that does not pass vw check, a code span
#      that is no command line, a broken frontmatter, a broken link, and a source with the
#      product id written out;
#   2. one boot of the live image (out/<id>.efi): the same check runs in the guest, on the
#      image's own files and against the image's own ao, rang and vw, with the owner and
#      mode of every file; the unprivileged account reads a skill through its link;
#   3. a disk installed through the installer, booted, the user logged in: the same check
#      as that user, plus every other command the context names (`command -v`: git, doas,
#      apk, rc-service, ...). vw is on an installed system too (F66: the installer copies
#      it with ao and rang), so its command lines and the view block are checked there as
#      in the live image.
#
# The check itself (scripts/agent-context) is handed to the guest inside the command: it
# needs nothing but sh and awk. Lines "ok   - ..." and "FAIL - ..." of a check that ran on
# the real files are printed as they are, with where they ran in front; the planted
# defects print one line each.
#
# Not checked here, because it needs a logged-in agent and a key: the real token counts
# (scripts/count-tokens) and what an agent does when asked to install a package. Both are
# done by hand: docs/agent-context.md.
#
# BIN=<dir> (env var, optional): where ao, rang and vw are on the host (default out/bin).
# HOST_ONLY=1 (env var, optional): part 1 only, for a machine without KVM.
#
# Secrets (F30) are only ever in mode-600 files under out/test; values inside the guest
# are printed as distinct whole-line tags (F29).
set -eu
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
. "$ROOT/recipe.conf"
. "$TESTDIR/common.sh"

fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
check() { desc=$1; shift; if "$@"; then ok "$desc"; else bad "$desc"; fi; }
has() { case "$1" in *"$2"*) return 0 ;; *) return 1 ;; esac; }
line() { printf '%s\n' "$1" | grep -qxF -- "$2"; }
# relay <where> <output of a check>: its ok and FAIL lines, with where they ran in front,
# and the findings under a FAIL line as they are. A FAIL line fails this test.
relay() {
	printf '%s\n' "$2" | sed -n -e "s/^ok   - /ok   - $1: /p" -e "s/^FAIL - /FAIL - $1: /p" -e '/^       /p'
	if printf '%s\n' "$2" | grep -q '^FAIL - '; then fail=1; fi
}
# count_ok <output>: how many ok lines a check printed.
count_ok() { printf '%s\n' "$1" | grep -c '^ok   - ' || true; }

AC=$ROOT/scripts/agent-context
BIN=${BIN:-$ROOT/out/bin}
work=$ROOT/out/test/agent-context
img="$ROOT/out/test/agent-context-disk.img"
passf="$ROOT/out/test/agent-context.pass"
userpassf="$ROOT/out/test/agent-context.userpass"
patterns="$ROOT/out/test/agent-context.patterns"
cleanup() { rm -rf "$work" "$img" "$passf" "$userpassf" "$patterns"; }
trap cleanup EXIT
cleanup
mkdir -p "$work"

for t in ao rang vw; do
	[ -x "$BIN/$t" ] || { echo "agent-context.sh: no $BIN/$t (run ./build.sh all first, or set BIN)" >&2; exit 1; }
done

# --- 1. the host: sources, render, check, and the check's own failures. ---
set +e
out=$(sh "$AC" source 2>&1); rc=$?
set -e
relay sources "$out"
check "the sources pass: 5 checks, exit 0" [ "$rc" -eq 0 -a "$(count_ok "$out")" -eq 5 ]

good=$work/good
mkdir -p "$good"
check "the context is rendered from the recipe" sh "$AC" render "$good"
set +e
out=$(sh "$AC" check --root "$good" --bin "$BIN" 2>&1); rc=$?
set -e
relay host "$out"
# 5 checks of the files and the text, 8 ceilings, 3 of the commands.
check "the rendered context passes against the built ao, rang and vw: 16 checks, exit 0" [ "$rc" -eq 0 -a "$(count_ok "$out")" -eq 16 ]
skills=$good/usr/share/$PRODUCT_ID/agent/skills
check "seven skills are rendered" [ "$(find "$skills" -name SKILL.md | wc -l)" -eq 7 ]
check "the rendered system file starts with the product's name" [ "$(head -n 1 "$good/etc/claude-code/CLAUDE.md")" = "# $PRODUCT_NAME" ]

# planted <what> <text the check must print> <command that plants it in $bad>: a copy of
# the good render with one defect; the check must exit 1 and say that text.
planted() {
	p_what=$1 p_text=$2
	shift 2
	bad=$work/bad
	rm -rf "$bad"
	cp -a "$good" "$bad"
	p_skills=$bad/usr/share/$PRODUCT_ID/agent/skills
	p_system=$bad/etc/claude-code/CLAUDE.md
	"$@"
	set +e
	p_out=$(sh "$AC" check --root "$bad" --bin "$BIN" 2>&1); p_rc=$?
	set -e
	if [ "$p_rc" -eq 1 ] && has "$p_out" "$p_text"; then
		ok "the check fails on $p_what"
	else
		bad "the check fails on $p_what (exit $p_rc; wanted exit 1 and: $p_text)"
		printf '%s\n' "$p_out" | grep -v '^ok   - ' | sed 's/^/       | /'
	fi
}
add() { printf '%s\n' "$2" >> "$1"; }
# long <file> <bytes>: that many bytes of plain words, 60 to a line.
long() { awk -v n="$2" 'BEGIN { while (n > 0) { print "word word word word word word word word word word word word"; n -= 60 } }' >> "$1"; }

p1() { rm "$p_skills/os-priv/SKILL.md"; }
planted "a missing skill" "os-priv/SKILL.md: missing" p1
p2() { rm "$p_system"; }
planted "a missing system file" "/etc/claude-code/CLAUDE.md: missing" p2
p3() { long "$p_skills/os-network/SKILL.md" 400; }
planted "a skill over its ceiling" "os-network/SKILL.md: " p3
check "  ... and names the ceiling of 400" has "$p_out" "over the ceiling of 400"
p4() { long "$p_system" 1200; }
planted "a system file over its ceiling" "over the ceiling of 1500" p4
p5() { add "$p_skills/os-troubleshoot/SKILL.md" '- First run `rang frobnicate`.'; }
planted "a verb rang does not have" 'frobnicate is not a verb of rang' p5
p6() { add "$p_skills/os-software/SKILL.md" '- Or `ao serch <word>`.'; }
planted "a verb ao does not have" 'serch is not a verb of ao' p6
p7() { add "$p_skills/os-views/SKILL.md" '- Then `vw preview <file.view>`.'; }
planted "a verb vw does not have" 'preview is not a verb of vw' p7
p8() { add "$p_skills/os-priv/SKILL.md" '- Then `rang agent frobnicate`.'; }
planted "a second word a verb does not list" 'rang agent does not list frobnicate' p8
# `rang status --help` is one line, the summary the dispatcher prints for every verb: a word
# of it ("... (channel, disk, agent)") is not a second word the verb takes.
p8b() { add "$p_skills/os-troubleshoot/SKILL.md" '- `rang status channel` is not built yet.'; }
planted "a second word that is only in a verb's summary" 'rang status does not list channel' p8b
p9() { add "$p_skills/os-software/SKILL.md" '- Faster: `ao --frobnicate <name>`.'; }
planted "a flag a tool does not list" 'ao does not list the flag --frobnicate' p9
p10() { add "$p_skills/os-views/SKILL.md" '- Help: `vw --help`.'; }
planted "a flag vw does not have" 'vw has no --help' p10
p11() { add "$p_skills/os-software/SKILL.md" '- Find it with `ao search <word>`.'; }
planted "a stub named as if it worked" 'ao search is not built yet, and the line does not say' p11
p12() { add "$p_skills/os-software/SKILL.md" '- `ao try <name>` is not built yet.'; }
planted "a built verb named as not built" 'and ao try is built' p12
p13() { add "$p_skills/os-etc-git/SKILL.md" 'See /etc/@PRODUCT_ID@/notes.'; }
planted "a placeholder left in" 'a placeholder is left' p13
p14() { sed -i 's/^view "Disk"$/vieww "Disk"/' "$p_skills/os-views/SKILL.md"; }
planted "a view that does not pass vw check" 'view block 1' p14
p15() { add "$p_skills/os-commands/SKILL.md" 'Write `<name>.cmd` there.'; }
planted "a code span that is neither a path nor a command line" 'is neither a path nor a command line' p15
p16() { sed -i 's/^name: os-network$/name: network/' "$p_skills/os-network/SKILL.md"; }
planted "a frontmatter whose name is not the directory's" 'name is "network", not os-network' p16
p17() { sed -i 's/^description: .*/description: Use for this: that/' "$p_skills/os-priv/SKILL.md"; }
planted "a description that is not safe as plain YAML" 'not safe in plain YAML' p17
p18() { rm "$bad/etc/claude-code/.claude/skills/os-views"; ln -s /nowhere "$bad/etc/claude-code/.claude/skills/os-views"; }
planted "a link that does not lead to its skill" 'leads to /nowhere' p18
p19() { mkdir "$p_skills/os-extra"; cp "$p_skills/os-priv/SKILL.md" "$p_skills/os-extra/SKILL.md"; }
planted "a skill that is not one of the seven" 'os-extra: not one of the seven skills' p19
p20() { add "$p_skills/os-network/SKILL.md" 'Report it to https://example.invalid/report.'; }
planted "an address of another machine" 'an address of another machine' p20

# A source with the product id written out, and one with the name.
for what in id name; do
	rm -rf "$work/src"
	cp -a "$ROOT/templates/agent" "$work/src"
	case $what in
		id) add "$work/src/skills/os-priv/SKILL.md.in" "The policy is /etc/$PRODUCT_ID/priv.policy." ;;
		name) add "$work/src/CLAUDE.md.in" "Welcome to $PRODUCT_NAME." ;;
	esac
	set +e
	out=$(sh "$AC" source --templates "$work/src" 2>&1); rc=$?
	set -e
	if [ "$rc" -eq 1 ] && has "$out" "the product id or name is written out"; then
		ok "the source check fails on a source with the product $what written out"
	else
		bad "the source check fails on a source with the product $what written out (exit $rc)"
	fi
done

if [ -n "${HOST_ONLY:-}" ]; then
	echo "agent-context.sh: HOST_ONLY: the two boots were not run"
	[ "$fail" -eq 0 ] && echo "agent-context.sh: all checks passed" || echo "agent-context.sh: FAILURES above" >&2
	exit "$fail"
fi

# guest <arguments of check> <extra commands>: the command a guest runs: the check script
# written to /tmp, what the files are, the check itself.
guest() {
	echo "cat > /tmp/agent-context <<'AGENT_CONTEXT_FILE'"
	cat "$AC"
	echo "AGENT_CONTEXT_FILE"
	sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@USER@|$DEFAULT_USER|g" -e "s|@ARGS@|$1|g" <<'GUEST'
echo "WHOAMI=$(id -un)"
echo "SYSTEM=$(stat -c '%a %U:%G' /etc/claude-code/CLAUDE.md)"
echo "TITLE=$(head -n 1 /etc/claude-code/CLAUDE.md)"
echo "SKILLS=$(ls /etc/claude-code/.claude/skills | tr '\n' ' ')"
echo "LINK=$(readlink /etc/claude-code/.claude/skills/os-software)"
echo "SKILL=$(stat -c '%a %U:%G' /usr/share/@ID@/agent/skills/os-software/SKILL.md)"
echo "ID-IN-SYSTEM=$(grep -c -F '/usr/share/@ID@/agent/skills/' /etc/claude-code/CLAUDE.md)"
echo "PLACEHOLDERS=$(cat /etc/claude-code/CLAUDE.md /usr/share/@ID@/agent/skills/*/SKILL.md | grep -c '@[A-Z_]*@')"
GUEST
	printf '%s\n' "$2"
	sed -e "s|@ID@|$PRODUCT_ID|g" -e "s|@ARGS@|$1|g" <<'GUEST'
sh /tmp/agent-context check --id @ID@ @ARGS@; echo "CHECK_RC=$?"
GUEST
}
# files_ok <where> <output>: what the guest printed about the files, apart from the check.
files_ok() {
	if line "$2" "SYSTEM=644 root:root" && line "$2" "TITLE=# $PRODUCT_NAME" && line "$2" "ID-IN-SYSTEM=1" && line "$2" "PLACEHOLDERS=0"; then
		ok "$1: /etc/claude-code/CLAUDE.md is there, 644 root:root, with the product's name and id filled in"
	else
		bad "$1: /etc/claude-code/CLAUDE.md is there, 644 root:root, with the product's name and id filled in"
	fi
	if line "$2" "SKILLS=os-commands os-etc-git os-network os-priv os-software os-troubleshoot os-views " &&
		line "$2" "LINK=/usr/share/$PRODUCT_ID/agent/skills/os-software" && line "$2" "SKILL=644 root:root"; then
		ok "$1: /etc/claude-code/.claude/skills has the seven skills, each a link into /usr/share/$PRODUCT_ID/agent/skills (644 root:root)"
	else
		bad "$1: /etc/claude-code/.claude/skills has the seven skills, each a link into /usr/share/$PRODUCT_ID/agent/skills (644 root:root)"
	fi
}

# --- 2. the live image. ---
image=${IMAGE:-$ROOT/out/$PRODUCT_ID.efi}
live_extra=$(sed -e "s|@USER@|$DEFAULT_USER|g" <<'GUEST'
echo "USER-READS=$(su -s /bin/sh @USER@ -c "id -un; sed -n 's/^name: //p' /etc/claude-code/.claude/skills/os-priv/SKILL.md; head -n 1 /etc/claude-code/CLAUDE.md" 2>&1 | tr '\n' '|')"
GUEST
)
set +e
out=$(qemu_py "$image" run "$(guest "--owner" "$live_extra")")
rc=$?
set -e
echo "$out" | grep -v -e '^ok   - ' -e '^FAIL - ' -e '^       ' || true
relay "live image" "$out"
if [ "$rc" -eq 0 ] && line "$out" "WHOAMI=root" && line "$out" "CHECK_RC=0"; then
	ok "the live image boots and the check passes in it, against its own ao, rang and vw (exit 0)"
else
	bad "the live image boots and the check passes in it, against its own ao, rang and vw (exit $rc)"
fi
# The 16 of the host and the one of --owner.
check "live image: the check ran whole: 17 checks" [ "$(count_ok "$out")" -eq 17 ]
files_ok "live image" "$out"
check "live image: $DEFAULT_USER, who is not root, reads the system file and a skill through its link" \
	line "$out" "USER-READS=$DEFAULT_USER|os-priv|# $PRODUCT_NAME|"

# --- 3. an installed disk, the user logged in. ---
# scan <captured output>: neither it nor the serial log of the run that produced it may
# contain a generated secret, plain or in base64 (the form qemu.py copies files in).
leaked=0
scan() {
	[ -s "$patterns" ] || return 0
	if printf '%s\n' "$1" | grep -qF -f "$patterns"; then leaked=1; fi
	if [ -f "$ROOT/out/test/serial.log" ] && grep -qaF -f "$patterns" "$ROOT/out/test/serial.log"; then
		leaked=1
	fi
	if [ "$leaked" -ne 0 ]; then
		echo "FAIL - generated secret detected, output withheld" >&2
		exit 1
	fi
}
set +e
build=$(USERPASS_OUT="$userpassf" "$TESTDIR/mkinstalled.sh" "$img" "$passf" 2>&1)
build_rc=$?
set -e
if [ -s "$passf" ] && [ -s "$userpassf" ]; then
	(
		umask 077
		for f in "$passf" "$userpassf"; do
			cat "$f"; echo
			base64 -w0 < "$f"; echo
		done > "$patterns"
	)
fi
scan "$build"
echo "$build"
if [ "$build_rc" -eq 0 ] && line "$build" "mkinstalled: done" && [ -s "$img" ] && [ -s "$patterns" ]; then
	ok "a fresh disk is installed through the installer"
else
	bad "a fresh disk is installed through the installer"
	echo "agent-context.sh: no installed disk, nothing more to test" >&2
	exit 1
fi

export PASSPHRASE_FILE=$passf
export LOGIN_USER=$DEFAULT_USER
export LOGIN_PASS_FILE=$userpassf
export CMD_TIMEOUT=${CMD_TIMEOUT:-180}
disk_extra=$(cat <<'GUEST'
echo "VW=[$(command -v vw)]"
echo "SKILL-READ=$(sed -n 's/^name: //p' /etc/claude-code/.claude/skills/os-priv/SKILL.md)"
GUEST
)
set +e
out=$(qemu_py "$img" diskboot "$(guest "--owner --all-commands" "$disk_extra")")
rc=$?
set -e
scan "$out"
echo "$out" | grep -v -e '^ok   - ' -e '^FAIL - ' -e '^       ' || true
relay "installed system" "$out"
if [ "$rc" -eq 0 ] && line "$out" "WHOAMI=$DEFAULT_USER" && line "$out" "CHECK_RC=0"; then
	ok "the installed disk boots, $DEFAULT_USER logs in, and the check passes as that user against the system's own tools (exit 0)"
else
	bad "the installed disk boots, $DEFAULT_USER logs in, and the check passes as that user against the system's own tools (exit $rc)"
fi
# The 17 of the live image and the other commands.
check "installed system: the check ran whole: 18 checks" [ "$(count_ok "$out")" -eq 18 ]
files_ok "installed system" "$out"
check "installed system: $DEFAULT_USER reads a skill through its link" line "$out" "SKILL-READ=os-priv"
check "installed system: vw is there (the installer copies it with ao and rang), so its command lines were checked" line "$out" "VW=[/usr/bin/vw]"
check "no generated secret in any captured output or serial log" [ "$leaked" -eq 0 ]

if [ "$fail" -eq 0 ]; then echo "agent-context.sh: all checks passed"; else echo "agent-context.sh: FAILURES above" >&2; fi
exit "$fail"
