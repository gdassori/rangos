# T07.4, the guest half of test/vw-catalog.sh: runs as root in the booted image, with the
# vw and the catalogue seed of the image. The host passes the default user's name as $1.
# One `ok` / `FAIL` line per check; exit status 1 if any failed.
user=$1
. /etc/profile
. /etc/os-release
set -u
SEED=/usr/share/$ID/catalog
tmp=$(mktemp -d /tmp/vwcat.XXXXXX) || { echo "FAIL - mktemp"; exit 1; }
chmod 755 "$tmp"
trap 'rm -rf "$tmp"' EXIT
fail=0
ok() { echo "ok   - $1"; }
bad() { echo "FAIL - $1"; fail=1; }
as_user() { su -s /bin/sh "$user" -c "$1"; }
# Milliseconds since boot, in steps of 10 (the date of the image has no finer clock).
now_ms() { awk '{ printf "%d\n", $1 * 1000 }' /proc/uptime; }
# heads <built.cat>: the command names of its entries. bytes <built.cat>: the bytes of its
# entries (every line that is not a comment).
heads() { awk '/^[^ \t#]/ { print $1 }' "$1" | sort -u; }
bytes() { grep -v '^#' "$1" | wc -c; }

echo "scenario as $(id -un), default user $user, $(command -v vw), seed $SEED"
echo "PATH=$PATH"

# --- clause 1: at least 90% of the commands on the PATH have an entry ----------------------
# The commands are counted here, with the shell, not by vw: every executable file in a
# directory of the login PATH, the first directory winning.
for d in $(echo "$PATH" | tr : ' '); do
	for f in "$d"/*; do
		[ -f "$f" ] && [ -x "$f" ] && echo "${f##*/}"
	done
done | sort -u > "$tmp/path.names"
# coverage <label> <built.cat>...: the names of the entries of the files against the PATH.
coverage() {
	label=$1; shift
	for f in "$@"; do heads "$f"; done | sort -u > "$tmp/entries.names"
	total=$(wc -l < "$tmp/path.names")
	missing=$(comm -23 "$tmp/path.names" "$tmp/entries.names" | tr '\n' ' ')
	have=$((total - $(comm -23 "$tmp/path.names" "$tmp/entries.names" | wc -l)))
	pct=$(awk -v h="$have" -v t="$total" 'BEGIN { printf "%.1f", t ? h * 100 / t : 0 }')
	if [ "$total" -gt 0 ] && [ $((have * 10)) -ge $((total * 9)) ]; then
		ok "coverage, $label: $have of $total commands on the PATH have an entry ($pct%, at least 90% wanted); without one: ${missing:-none}"
	else
		bad "coverage, $label: $have of $total commands on the PATH have an entry ($pct%, at least 90% wanted); without one: ${missing:-none}"
	fi
}
if [ -s "$SEED/built.cat" ]; then
	coverage "the seed of the image" "$SEED/built.cat"
else
	bad "no $SEED/built.cat in the image"
fi
[ -s "$SEED/ATTRIBUTION" ] && grep -q 'tldr-pages' "$SEED/ATTRIBUTION" && grep -q 'CC BY 4.0' "$SEED/ATTRIBUTION" \
	&& ok "the image carries the attribution of the tldr-pages text ($SEED/ATTRIBUTION)" \
	|| bad "no attribution of the tldr-pages text in $SEED/ATTRIBUTION"

# --- clause 2: the token ceiling, by its offline bound ---------------------------------------
# cl100k is a byte-pair encoding: every token stands for at least one byte, so an entry of
# n bytes is at most n tokens, and a mean of at most 80 bytes is a mean of at most 80 tokens.
# token_bound <label> <built.cat>
token_bound() {
	n=$(heads "$2" | wc -l)
	b=$(bytes "$2")
	mean=$(awk -v b="$b" -v n="$n" 'BEGIN { printf "%.1f", n ? b / n : 0 }')
	if [ "$n" -gt 0 ] && [ "$b" -le $((n * 80)) ]; then
		ok "token bound, $1: $n entries, $b bytes, mean $mean bytes per entry: at most $mean cl100k tokens (ceiling 80)"
	else
		bad "token bound, $1: $n entries, $b bytes, mean $mean bytes per entry, above 80: the ceiling is not shown"
	fi
}
[ -s "$SEED/built.cat" ] && token_bound "the seed of the image" "$SEED/built.cat"

# --- the seed is the catalogue of this image: a build finds nothing to do --------------------
mkdir "$tmp/u" && chown "$user" "$tmp/u"
out=$(as_user "vw catalog build --out $tmp/u/cat" 2>&1); rc=$?
echo "$out" | sed 's/^/  | /'
if [ $rc -eq 0 ] && echo "$out" | grep -q '; 0 built, ' && echo "$out" | grep -q '^nothing to write' && [ ! -e "$tmp/u/cat" ]; then
	ok "a build on the booted image has nothing to do: every command is unchanged since the image was built"
else
	bad "a build on the booted image is not a no-op (exit $rc)"
fi

# --- the sandbox --help is run in, as the user and as root -----------------------------------
out=$(as_user "vw catalog sandbox" 2>&1); rc=$?
[ $rc -eq 0 ] && [ "$out" = "sandbox: ok" ] && ok "the sandbox holds for $user (no network, own user namespace, read-only mounts): $out" \
	|| bad "the sandbox for $user (exit $rc): $out"
out=$(vw catalog sandbox 2>&1); rc=$?
[ $rc -eq 0 ] && [ "$out" = "sandbox: ok" ] && ok "the sandbox holds for root, which runs --help as nobody: $out" \
	|| bad "the sandbox for root (exit $rc): $out"

# --- clause 3: a second build skips what is unchanged, in under 20% of the first's time ------
# The first build is a full one (--full: every entry made again, --help run in the sandbox
# for every command a package owns); the second finds every command unchanged.
t0=$(now_ms)
first=$(as_user "vw catalog build --full --out $tmp/u/full" 2>&1); rc1=$?
t1=$(now_ms)
second=$(as_user "vw catalog build --out $tmp/u/full" 2>&1); rc2=$?
t2=$(now_ms)
echo "$first" | cut -c1-600 | sed 's/^/  | first:  /'
echo "$second" | cut -c1-600 | sed 's/^/  | second: /'
ms1=$((t1 - t0)); ms2=$((t2 - t1))
built=$(echo "$first" | sed -n 's/^catalog: .*; \([0-9]*\) built, .*/\1/p')
unchanged=$(echo "$second" | sed -n 's/^catalog: .*; 0 built, \([0-9]*\) unchanged$/\1/p')
if [ $rc1 -eq 0 ] && [ $rc2 -eq 0 ] && [ -n "$built" ] && [ "$built" -gt 0 ] && [ "$unchanged" = "$built" ]; then
	ok "the second build skips every entry: first $built built, second 0 built and $unchanged unchanged"
else
	bad "the second build does not skip the unchanged entries (first: exit $rc1, ${built:-?} built; second: exit $rc2, ${unchanged:-?} unchanged)"
fi
if [ "$ms1" -gt 0 ] && [ $((ms2 * 5)) -lt "$ms1" ]; then
	ok "the second build took $ms2 ms, the first $ms1 ms: $(awk -v a="$ms2" -v b="$ms1" 'BEGIN { printf "%.1f", a * 100 / b }')% (under 20% wanted)"
else
	bad "the second build took $ms2 ms, the first $ms1 ms: not under 20%"
fi
ran=$(echo "$first" | sed -n 's/^help: \([0-9]*\) programs run with --help in the sandbox.*/\1/p')
if [ -n "$ran" ] && [ "$ran" -gt 0 ]; then
	ok "$(echo "$first" | grep '^help: ')"
else
	bad "no program was run with --help in the full build: $(echo "$first" | grep '^help: ')"
fi
if [ -s "$tmp/u/full/built.cat" ]; then
	coverage "the full build as $user" "$tmp/u/full/built.cat"
	token_bound "the full build as $user" "$tmp/u/full/built.cat"
	more=$(grep -c -E '^  (json|tsv|lines|sub) ' "$tmp/u/full/built.cat")
	seed_more=$(grep -c -E '^  (json|tsv|lines|sub) ' "$SEED/built.cat")
	echo "  | lines that say how to get machine-readable output or name subcommands: $more in the full build, $seed_more in the seed"
	# What --help added or changed, against the seed (which is built with no program run).
	grep -v '^#' "$SEED/built.cat" > "$tmp/seed.entries"
	grep -v '^#' "$tmp/u/full/built.cat" > "$tmp/full.entries"
	diff -U 1 "$tmp/seed.entries" "$tmp/full.entries" | grep -v -e '^---' -e '^+++' -e '^@@' | head -n 40 | sed 's/^/  | /'
fi
# An entry is only as current as what it was made from (the stamp rule of
# views/vw/src/catalog.rs). The reviewed entry of apk changes and its file does not: the
# next ordinary build makes that entry again, and no other.
cp -r "$SEED/reviewed" "$tmp/u/reviewed" && chown -R "$user" "$tmp/u/reviewed"
sed -i 's/^apk "[^"]*"/apk "A changed summary of the package manager"/' "$tmp/u/reviewed"/*.cat
out=$(as_user "vw catalog build --reviewed $tmp/u/reviewed --out $tmp/u/full" 2>&1); rc=$?
shown=$(vw catalog show --dir "$tmp/u/full" apk 2>&1 | head -n 1)
if [ $rc -eq 0 ] && echo "$out" | grep -q "; 1 built, $((built - 1)) unchanged\$" && echo "$shown" | grep -q '^apk "A changed summary of the package manager"'; then
	ok "a reviewed entry changes, the file of its command does not: $(echo "$out" | sed -n 's/^catalog: .*; //p'), and show prints: $shown"
else
	bad "after a change to the reviewed entry of apk (exit $rc): $(echo "$out" | head -n 2 | tr '\n' ' '); show: $shown"
fi
# built.cat is removed and built.stamps is left: the stamps vouch for a file that is not
# there, so nothing of that directory is kept. What the seed holds is not built again (it
# lives there); the changed apk is. Every command counted as covered is there to show.
rm -f "$tmp/u/full/built.cat"
out=$(as_user "vw catalog build --reviewed $tmp/u/reviewed --out $tmp/u/full" 2>&1); rc=$?
shown=$(vw catalog show --dir "$tmp/u/full" --dir "$SEED" apk 2>&1 | head -n 1; vw catalog show --dir "$tmp/u/full" --dir "$SEED" ls 2>&1 | head -n 1)
if [ $rc -eq 0 ] && echo "$out" | head -n 1 | grep -q 'does not match its stamps: nothing of it is kept$' \
	&& echo "$out" | grep -q "; 1 built, $((built - 1)) unchanged\$" && [ "$(heads "$tmp/u/full/built.cat")" = apk ] \
	&& echo "$shown" | grep -q '^apk "A changed summary' && echo "$shown" | grep -q '^ls "'; then
	ok "built.cat removed, built.stamps left: the build says so ($(echo "$out" | sed -n 's/^catalog: .*; //p')) and show prints: $(echo "$shown" | tr '\n' ' ')"
	coverage "after built.cat was removed, the output and the seed" "$tmp/u/full/built.cat" "$SEED/built.cat"
else
	bad "after built.cat was removed (exit $rc): $(echo "$out" | head -n 3 | tr '\n' ' '); show: $shown"
fi
# The same as root: the programs then run as nobody.
t0=$(now_ms)
out=$(vw catalog build --full --out "$tmp/root-full" 2>&1); rc=$?
t1=$(now_ms)
ran=$(echo "$out" | sed -n 's/^help: \([0-9]*\) programs run with --help in the sandbox.*/\1/p')
if [ $rc -eq 0 ] && [ -n "$ran" ] && [ "$ran" -gt 0 ]; then
	ok "a full build as root, $((t1 - t0)) ms: $(echo "$out" | grep '^help: ')"
else
	bad "a full build as root (exit $rc): $(echo "$out" | tail -n 3 | tr '\n' ' ')"
fi
# No program that was run for --help is still there: as root they ran as nobody, a user
# that has no process of its own in this image.
left=$(ps -o user,pid,args | awk '$1 == "nobody"')
[ -z "$left" ] && ok "no process of the user nobody is left after the builds" || bad "left running after the builds: $left"

# --- clause 4: find wifi list returns nmcli in the top 3 ------------------------------------
# core-vm has no NetworkManager, so nmcli is not on the PATH of the image this runs in. Then a
# small second root is made here in which the package networkmanager-cli owns
# /usr/bin/nmcli (an empty file: it is never run, a root that is not the running one has
# none of its programs run). Its entry is built from the image's reviewed entries into the
# layer of a user, and find reads that layer and the real seed of the image: nmcli is
# ranked against every entry of the image.
home=$tmp/home
mkdir -p "$home"
if command -v nmcli > /dev/null; then
	what="the nmcli of the image"
	find_path=$PATH
else
	what="a stand-in nmcli (this image has no NetworkManager)"
	fix=$tmp/fix
	mkdir -p "$fix/usr/bin" "$fix/lib/apk/db"
	: > "$fix/usr/bin/nmcli" && chmod 755 "$fix/usr/bin/nmcli"
	printf 'P:networkmanager-cli\nV:1.54.0-r0\nT:NetworkManager command-line client\nF:usr/bin\nR:nmcli\n\n' > "$fix/lib/apk/db/installed"
	out=$(vw catalog build --root "$fix" --reviewed "$SEED/reviewed" --out "$home/.local/share/$ID/catalog" 2>&1) \
		|| bad "building the entry of the stand-in nmcli: $out"
	echo "$out" | sed 's/^/  | /'
	find_path=$PATH:$fix/usr/bin
fi
found=$(HOME=$home PATH=$find_path vw catalog find wifi list); rc=$?
echo "$found" | sed 's/^/  | /'
rank=$(echo "$found" | grep -v '^ ' | awk '$1 == "nmcli" { print NR }')
count=$(echo "$found" | grep -c -v '^ ')
if [ $rc -eq 0 ] && [ -n "$rank" ] && [ "$rank" -le 3 ] && [ "$count" -le 5 ]; then
	ok "vw catalog find wifi list: nmcli is entry $rank of $count ($what)"
else
	bad "vw catalog find wifi list: nmcli is not in the top 3 (exit $rc, entry ${rank:-none} of $count, $what)"
fi
echo "$found" | grep -q '^  tsv -t ' && ok "the entry found says how nmcli prints machine-readable output: $(echo "$found" | grep '^  tsv ' | head -n 1 | sed 's/^ *//')" \
	|| bad "the nmcli entry found has no tsv line"
# The other verbs, on the real seed: show prints one entry, an unknown word finds nothing.
out=$(vw catalog show apk); rc=$?
[ $rc -eq 0 ] && echo "$out" | head -n 1 | grep -q '^apk "' && ok "vw catalog show apk: $(echo "$out" | head -n 1)" || bad "vw catalog show apk (exit $rc): $out"
out=$(vw catalog find zzzqqq xyzzyx); rc=$?
[ $rc -eq 1 ] && [ -z "$out" ] && ok "vw catalog find with a word nothing matches: no output, exit 1" || bad "find with no match: exit $rc: $out"
out=$(vw catalog find disk usage); rc=$?
[ $rc -eq 0 ] && [ "$(echo "$out" | grep -c -v '^ ')" -le 5 ] && echo "$out" | grep -q '^df "' \
	&& ok "vw catalog find disk usage: at most 5 entries, df among them ($(echo "$out" | grep -v '^ ' | awk '{ print $1 }' | tr '\n' ' '))" \
	|| bad "vw catalog find disk usage (exit $rc): $out"
exit $fail
