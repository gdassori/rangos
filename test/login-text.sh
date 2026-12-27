#!/bin/sh
# F93: what a text login shows is the product's own, and an upgrade of the packages that own
# /etc/issue and /etc/motd does not bring their text back. No virtual machine: the function of
# build.sh that writes the two files, then a container of the image's own Alpine branch in which
# its real apk upgrades the real packages to a made version with another text.
# The files on an installed disk and at its login are looked at by test/esp-boot.sh.
#
# Usage: test/login-text.sh
set -u

if [ -z "${LOGIN_TEXT_FIXTURE:-}" ]; then
	set -e
	TESTDIR=$(cd "$(dirname "$0")" && pwd)
	ROOT=$(dirname "$TESTDIR")
	. "$ROOT/recipe.conf"
	exec docker run --rm --network none -e LOGIN_TEXT_FIXTURE=1 -v "$ROOT/build.sh":/build.sh:ro \
		-v "$ROOT/overlay/usr/sbin/installer":/installer:ro -v "$TESTDIR/login-text.sh":/test.sh:ro \
		"alpine:${ALPINE_BRANCH#v}" sh /test.sh
fi

# ---- in the container ----
if [ ! -e /.dockerenv ] || [ "$0" != /test.sh ]; then echo "this part runs only in its container" >&2; exit 2; fi
fail=0
is() { if [ "$2" = "$3" ]; then echo "ok   - $1"; else echo "FAIL - $1: '$3', not '$2'"; fail=1; fi; }
# function <file> <name>: the text of one shell function.
function_of() { sed -n "/^$2() {\$/,/^}\$/p" "$1"; }

# The name is one that is nowhere in the sources: it can only come from os-release.
OUT=/tmp/out; mkdir -p $OUT /tmp/etc
printf 'NAME="Some System"\nID=some\nPRETTY_NAME="Some System 7.8 (test)"\n' > $OUT/os-release
function_of /build.sh login_text > /tmp/f.sh; . /tmp/f.sh
login_text /tmp/etc; is "build.sh writes the two files" 0 $?
is "/etc/issue: the name and version of os-release, the machine, the terminal" 'Some System 7.8 (test) on \n (\l)' "$(cat /tmp/etc/issue)"
is "/etc/motd: the same, and one line of help" 'Some System 7.8 (test)
"rang --help" lists what the system can do.' "$(cat /tmp/etc/motd)"
: > $OUT/os-release; mkdir /tmp/none; login_text /tmp/none 2> /dev/null
is "without a name in os-release the build stops, and writes nothing" "1 0" "$? $(ls /tmp/none | wc -l)"

# The live medium's files, as the installer copies them onto the new system.
is "/etc/issue is a file of a package here" 1 "$(apk info -W /etc/issue 2>/dev/null | grep -c 'is owned by')"
is "/etc/motd is one too" 1 "$(apk info -W /etc/motd 2>/dev/null | grep -c 'is owned by')"
owner() { apk info -W "$1" 2>/dev/null | sed 's/.* is owned by //; s/-[0-9][^-]*-r[0-9]*$//'; }
pi=$(owner /etc/issue); pm=$(owner /etc/motd)
echo "     (the packages: $pi, $pm)"
cp /tmp/etc/issue /tmp/etc/motd /etc/
target=/tmp/target; mkdir -p $target/etc; echo old > $target/etc/issue; echo old > $target/etc/motd
die() { echo "$*" >&2; exit 1; }
function_of /installer install_login_text > /tmp/g.sh; . /tmp/g.sh; install_login_text
is "the installer puts both on the new system, for everybody to read" "same same 644 644" \
	"$(for t in issue motd; do cmp -s /etc/$t $target/etc/$t && echo same; done | tr '\n' ' ')$(stat -c %a $target/etc/issue $target/etc/motd | tr '\n' ' ' | sed 's/ $//')"

# upgrade <package> <file> <text>: the package as version 999, which holds only that file.
upgrade() {
	rm -rf /tmp/pkg; mkdir -p "/tmp/pkg$(dirname "$2")"; printf '%s\n' "$3" > "/tmp/pkg$2"
	apk mkpkg --files /tmp/pkg --info "name:$1" --info version:999-r0 --info arch:"$(apk --print-arch)" --output "/tmp/$1.apk" > /dev/null &&
		apk add --allow-untrusted --no-network --force-broken-world --force-overwrite "/tmp/$1.apk" 2>&1 | sed 's/^/     apk: /'
	apk info -v 2>/dev/null | grep -c "^$1-999-r0$"
}
for w in "$pi /etc/issue" "$pm /etc/motd"; do
	p=${w% *}; f=${w#* }; ours=$(cat $f)
	is "$p is upgraded" 1 "$(upgrade $p $f 'the text of the next version' | tail -n1)"
	is "$f is still ours" "$ours" "$(cat $f)"
	is "the package's text is beside it, where no login reads it" "the text of the next version" "$(cat $f.apk-new 2>&1)"
done
# The control: with the package's own text in place the same upgrade does replace it.
printf '%s\n' "the text of the next version" > /etc/motd; rm -f /etc/motd.apk-new
rm -rf /tmp/pkg; mkdir -p /tmp/pkg/etc; echo "the text after that" > /tmp/pkg/etc/motd
apk mkpkg --files /tmp/pkg --info name:"$pm" --info version:1000-r0 --info arch:"$(apk --print-arch)" --output /tmp/c.apk > /dev/null
apk add --allow-untrusted --no-network --force-broken-world --force-overwrite /tmp/c.apk > /dev/null 2>&1
is "the control: a text nobody has changed is replaced" "the text after that" "$(cat /etc/motd)"

if [ $fail -eq 0 ]; then echo "login-text.sh: all checks passed"; else echo "login-text.sh: FAILURES above"; fi
exit $fail
