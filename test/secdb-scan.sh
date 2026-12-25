#!/bin/sh
# T09.6 end-to-end: the security database scan (D09.10 layer 1) and `rang audit` (layer 3).
# Needs `./build.sh all` and test/variants.sh first (they leave out/bin/rang and the SBOM of
# every variant: out/<PRODUCT_ID>.cdx.json for the recipe's own, out/<variant>/ for the
# others), python3, curl and the network (the real database); with /dev/kvm and docker it
# also boots the image (test/run.sh).
#
# The scan: every apk package of every variant's SBOM is compared with a security database
# by `rang audit --sbom <sbom> --db <database>`, the same code that audits a machine (the
# static out/bin/rang runs here as it is). It exits 1 when a package is below a version with
# security fixes, 4 when there is no verdict, 0 when none is.
#
# Part (a), fixtures (the Done-check). A database written here from each variant's own SBOM:
# the "vulnerable" one lists a version one revision above the installed one for the packages
# built from $FIX_ORIGIN, the "clean" one lists nothing above what is installed (the
# installed version itself, a lower one, the "0" entry, a package that is not installed).
#   - the scan fails (exit 1) on the vulnerable fixture and prints exactly the affected
#     packages with the CVE identifiers and the fixed version; exit 0 on the clean fixture;
#     exit 4 (no verdict) on a truncated database, on one of another branch, on a missing
#     SBOM, and on an SBOM with a version that is not a version (text and --json: nothing
#     on stdout, one line on stderr naming the package and the version);
#   - in the booted image `rang audit --db <fixture>` prints the same lines for the packages
#     of the running system and exits 1; 0 on the clean fixture; 4 on the truncated one;
#     `--json` is one JSON object naming the same packages; a download that fails (a host
#     that does not exist) is exit 4, and wget is not run as root.
#
# Part (b), the real scan: this build's SBOMs against the database Alpine publishes for the
# recipe's branch ($SECDB_URL/<branch>/{main,community}.json), and `rang audit` with no
# argument in the booted image, which must agree with the scan of the same variant.
#   - A database that cannot be fetched or understood, one that lists none of the image's
#     packages (so it is not the database expected), or an SBOM that is missing, is a FAIL.
#   - An affected package is reported, not failed: a line per finding here (WARN, and a
#     GitHub warning annotation) and a table in the job summary. D09.10 fails the *release*
#     on a known CVE with a fix; a pull request did not cause what Alpine published today,
#     and its test must not turn red for it. SECDB_STRICT=1 makes a finding a FAIL: that is
#     what the release job sets. No verdict is a FAIL with or without it.
#
# Environment: RANG (default out/bin/rang), SECDB_URL (default https://secdb.alpinelinux.org),
# SECDB_STRICT (see above), FIX_ORIGIN (default busybox).
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT" || exit 1
unset VARIANT
. ./recipe.conf

RANG=${RANG:-out/bin/rang}
SECDB_URL=${SECDB_URL:-https://secdb.alpinelinux.org}
FIX_ORIGIN=${FIX_ORIGIN:-busybox}
work=out/test/secdb

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }
note() { echo "note - $*"; }
# show <file>: a report, indented, so that none of its lines reads as a check of this test.
show() { sed 's/^/    | /' "$1"; }

# sbom_of <variant>: where build.sh puts that variant's SBOM.
sbom_of() { if [ "$1" = "$VARIANT" ]; then echo "out/$PRODUCT_ID.cdx.json"; else echo "out/$1/$PRODUCT_ID.cdx.json"; fi; }

# scan_all <tag> <database>: the scan. Every variant's SBOM against <database>; "%v" in it
# stands for the variant (the fixtures are written per variant). Each report goes to
# $work/scan/<tag>/<variant>.out (stdout), .err and .rc. Returns 0 if no package of any
# variant is affected, 1 if one is, 4 if any variant has no verdict.
scan_all() {
  sa_tag=$1 sa_rc=0
  mkdir -p "$work/scan/$sa_tag"
  for sa_v in $VARIANTS; do
    sa_db=$(printf %s "$2" | sed "s/%v/$sa_v/g")
    "$RANG" audit --sbom "$(sbom_of "$sa_v")" --db "$sa_db" \
      > "$work/scan/$sa_tag/$sa_v.out" 2> "$work/scan/$sa_tag/$sa_v.err"
    sa_one=$?
    echo "$sa_one" > "$work/scan/$sa_tag/$sa_v.rc"
    case $sa_one in
      0) ;;
      1) [ "$sa_rc" -eq 4 ] || sa_rc=1 ;;
      *) sa_rc=4 ;;
    esac
  done
  return $sa_rc
}
# findings <file>: the lines of a report that name a package (all but the summary line).
findings() { grep -v '^rang audit: ' "$1"; }

[ -x "$RANG" ] || { echo "FAIL - no $RANG: run ./build.sh all first"; exit 1; }
for v in $VARIANTS; do
  [ -s "$(sbom_of "$v")" ] || { echo "FAIL - no $(sbom_of "$v"): run ./build.sh all and test/variants.sh first"; exit 1; }
done
rm -rf "$work"; mkdir -p "$work"
ok "$RANG and the SBOM of every variant ($VARIANTS) are there"

# --- (a) fixtures ----------------------------------------------------------------------------
echo "== (a) fixture databases"
# One fixture set per variant, from its own SBOM: <dir>/vuln.json, clean.json, truncated.json,
# other-branch.json, and expected.txt (the finding lines the vulnerable one must give).
cat > "$work/mkfixture.py" <<'EOF'
import json, re, sys

sbom, origin_name, branch, outdir = sys.argv[1:5]
with open(sbom, encoding="utf-8") as f:
    doc = json.load(f)


def origin(c):
    for p in c.get("properties", []):
        if p["name"].endswith(":apk:origin"):
            return p["value"]
    return c["name"]


mine = sorted((c["name"], c["version"]) for c in doc["components"]
              if c.get("purl", "").startswith("pkg:apk/") and origin(c) == origin_name)
if not mine:
    sys.exit(f"no package built from {origin_name} in {sbom}")
versions = {v for _, v in mine}
if len(versions) != 1:
    sys.exit(f"the packages built from {origin_name} have more than one version: {sorted(versions)}")
installed = versions.pop()
m = re.fullmatch(r"(.+)-r(\d+)", installed)
if not m:
    sys.exit(f"{origin_name} {installed}: no -r<n> revision to raise")
above = f"{m.group(1)}-r{int(m.group(2)) + 1}"
ids = ["CVE-2099-10001", "CVE-2099-10002"]


def db(secfixes):
    return {
        "apkurl": "{{urlprefix}}/{{distroversion}}/{{reponame}}/{{arch}}/{{pkg.name}}-{{pkg.ver}}.apk",
        "archs": ["x86_64"],
        "reponame": "main",
        "urlprefix": "https://fixture.invalid/alpine",
        "distroversion": branch,
        "packages": [
            {"pkg": {"name": origin_name, "secfixes": secfixes}},
            {"pkg": {"name": "no-such-package-in-the-image", "secfixes": {"99.0-r0": ["CVE-2099-10005"]}}},
        ],
    }


# Not above the installed version: the installed version itself, a lower one, the "0" entry.
not_above = {installed: ["CVE-2099-10003"], "0.0.1-r0": ["CVE-2099-10006"], "0": ["CVE-2099-10004"]}
vuln = json.dumps(db({above: ids, **not_above}), indent=1)
files = {
    "vuln.json": vuln,
    "clean.json": json.dumps(db(not_above), indent=1),
    "truncated.json": vuln[: len(vuln) // 2],
    "other-branch.json": vuln.replace(f'"{branch}"', '"v0.0"'),
    "expected.txt": "".join(
        f"{name} {installed}{'' if name == origin_name else f' (from {origin_name})'}: fixed in {above}: {' '.join(ids)}\n"
        for name, _ in mine
    ),
    "above": above + "\n",
}
for name, text in files.items():
    with open(f"{outdir}/{name}", "w", encoding="utf-8") as f:
        f.write(text if text.endswith("\n") else text + "\n")
EOF
for v in $VARIANTS; do
  mkdir -p "$work/fixture/$v"
  python3 "$work/mkfixture.py" "$(sbom_of "$v")" "$FIX_ORIGIN" "$ALPINE_BRANCH" "$work/fixture/$v" \
    || { echo "FAIL - cannot write the fixture databases for $v"; exit 1; }
done
fx=$work/fixture/$VARIANT
ok "fixtures written: $FIX_ORIGIN fixed in $(cat "$fx/above") (one revision above the installed one), $(wc -l < "$fx/expected.txt") package(s) of $VARIANT built from it"

scan_all vuln "$work/fixture/%v/vuln.json"; rc=$?
if [ "$rc" -eq 1 ]; then
  ok "the scan fails on the vulnerable fixture: exit 1"
else
  bad "the scan on the vulnerable fixture: exit $rc, wanted 1"
fi
for v in $VARIANTS; do
  out=$work/scan/vuln/$v.out
  if [ "$(cat "$work/scan/vuln/$v.rc")" = 1 ] && findings "$out" | cmp -s - "$work/fixture/$v/expected.txt"; then
    ok "$v, vulnerable fixture: exit 1, the affected packages with the CVE ids and the fixed version, nothing else:"
  else
    bad "$v, vulnerable fixture: exit $(cat "$work/scan/vuln/$v.rc"), or other lines than expected:"
    show "$work/fixture/$v/expected.txt"; cat "$work/scan/vuln/$v.err"
  fi
  show "$out"
done

scan_all clean "$work/fixture/%v/clean.json"; rc=$?
if [ "$rc" -eq 0 ]; then
  ok "the scan passes on the clean fixture: exit 0"
else
  bad "the scan on the clean fixture: exit $rc, wanted 0"
fi
for v in $VARIANTS; do
  out=$work/scan/clean/$v.out
  if [ "$(cat "$work/scan/clean/$v.rc")" = 0 ] && [ "$(wc -l < "$out")" -eq 1 ] && grep -q '^rang audit: none of the ' "$out"; then
    ok "$v, clean fixture: exit 0, $(cat "$out")"
  else
    bad "$v, clean fixture: exit $(cat "$work/scan/clean/$v.rc")"; show "$out"; cat "$work/scan/clean/$v.err"
  fi
done

# no_verdict <tag> <description> <database>: exit 4 for every variant, nothing on stdout.
no_verdict() {
  scan_all "$1" "$3"; nv_rc=$?
  nv_out=$(cat "$work/scan/$1"/*.out)
  if [ "$nv_rc" -eq 4 ] && [ -z "$nv_out" ] && ! grep -qvx 4 "$work/scan/$1"/*.rc; then
    ok "$2: exit 4, nothing on stdout ($(head -n1 "$work/scan/$1/$VARIANT.err"))"
  else
    bad "$2: exit $nv_rc, wanted 4 with nothing on stdout"; cat "$work/scan/$1"/*.out "$work/scan/$1"/*.err
  fi
}
no_verdict truncated "a truncated database is no verdict" "$work/fixture/%v/truncated.json"
no_verdict branch "a database of another branch is no verdict" "$work/fixture/%v/other-branch.json"
no_verdict absent "a database that is not there is no verdict" "$work/fixture/%v/absent.json"
"$RANG" audit --sbom "$work/no-such.cdx.json" --db "$fx/clean.json" > "$work/nosbom.out" 2> "$work/nosbom.err"; rc=$?
if [ "$rc" -eq 4 ] && [ ! -s "$work/nosbom.out" ]; then
  ok "an SBOM that is not there is no verdict: exit 4 ($(head -n1 "$work/nosbom.err"))"
else
  bad "an SBOM that is not there: exit $rc, wanted 4"
fi
# A package list that cannot be compared: the SBOM with the version of $FIX_ORIGIN, which the
# vulnerable fixture is above, made into something that is not a version.
python3 - "$(sbom_of "$VARIANT")" "$FIX_ORIGIN" "$work/bad-version.cdx.json" <<'EOF'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    doc = json.load(f)
for c in doc["components"]:
    if c["name"] == sys.argv[2] and c.get("purl", "").startswith("pkg:apk/"):
        c["version"] += "x"
with open(sys.argv[3], "w", encoding="utf-8") as f:
    json.dump(doc, f)
EOF
for flag in "" --json; do
  # shellcheck disable=SC2086
  "$RANG" audit $flag --sbom "$work/bad-version.cdx.json" --db "$fx/vuln.json" > "$work/badver.out" 2> "$work/badver.err"; rc=$?
  if [ "$rc" -eq 4 ] && [ ! -s "$work/badver.out" ] && [ "$(wc -l < "$work/badver.err")" -eq 1 ] \
    && grep -q "^rang audit: no verdict: .*: package $FIX_ORIGIN: not a version: \"[^\"]*x\"\$" "$work/badver.err"; then
    ok "an SBOM with a version that is not one is no verdict${flag:+ ($flag)}: exit 4, nothing on stdout ($(cat "$work/badver.err"))"
  else
    bad "an SBOM with a version that is not one${flag:+ ($flag)}: exit $rc, wanted 4, nothing on stdout, one line on stderr"
    cat "$work/badver.out" "$work/badver.err"
  fi
done
# Packages of an unknown branch: the SBOM without the property that states it. The clean
# fixture is a good database, but nothing says it is the one for these packages: no verdict,
# and the same list is clean once the branch is named.
python3 - "$(sbom_of "$VARIANT")" "$work/no-branch.cdx.json" <<'EOF'
import json, sys
with open(sys.argv[1], encoding="utf-8") as f:
    doc = json.load(f)
props = doc["metadata"]["properties"]
kept = [p for p in props if not p["name"].endswith(":alpine-branch")]
assert len(kept) == len(props) - 1, "the SBOM states its branch once"
doc["metadata"]["properties"] = kept
with open(sys.argv[2], "w", encoding="utf-8") as f:
    json.dump(doc, f)
EOF
"$RANG" audit --sbom "$work/no-branch.cdx.json" --db "$fx/clean.json" > "$work/nobranch.out" 2> "$work/nobranch.err"; rc=$?
"$RANG" audit --sbom "$work/no-branch.cdx.json" --db "$fx/clean.json" --branch "$ALPINE_BRANCH" > "$work/named.out" 2> "$work/named.err"; rc2=$?
if [ "$rc" -eq 4 ] && [ ! -s "$work/nobranch.out" ] && [ "$(wc -l < "$work/nobranch.err")" -eq 1 ] \
  && grep -q "^rang audit: no verdict: cannot tell the Alpine branch .* --branch" "$work/nobranch.err" && [ "$rc2" -eq 0 ]; then
  ok "packages of an unknown branch are no verdict against a database given with --db: exit 4, nothing on stdout; with --branch $ALPINE_BRANCH: exit 0"
else
  bad "packages of an unknown branch: exit $rc, wanted 4 with nothing on stdout and one line on stderr; with --branch: exit $rc2, wanted 0"
  cat "$work/nobranch.out" "$work/nobranch.err" "$work/named.err"
fi

# --- (b) the real database -------------------------------------------------------------------
echo "== (b) the real database: $SECDB_URL/$ALPINE_BRANCH"
real=$work/real
mkdir -p "$real"
real_ok=1
# What a fetched file is, for the log: python3's own reading of it, apart from rang's.
cat > "$work/dbfacts.py" <<'EOF'
import json, sys
try:
    with open(sys.argv[1], encoding="utf-8") as f:
        d = json.load(f)
    p = d["packages"]
    fixed = sum(len(x["pkg"].get("secfixes") or {}) for x in p)
    print(f"distroversion {d.get('distroversion')}, {len(p)} packages, {fixed} fixed versions listed")
except Exception as e:
    print(f"python3 cannot read it: {e!r}")
EOF
for f in main.json community.json; do
  if curl -fsSL --retry 3 --retry-delay 2 --max-time 120 -o "$real/$f" "$SECDB_URL/$ALPINE_BRANCH/$f" 2> "$work/curl.err" \
    && [ -s "$real/$f" ]; then
    ok "fetched $SECDB_URL/$ALPINE_BRANCH/$f: $(wc -c < "$real/$f") bytes, sha256 $(sha256sum "$real/$f" | cut -c1-16)..., $(python3 "$work/dbfacts.py" "$real/$f")"
  else
    bad "cannot fetch $SECDB_URL/$ALPINE_BRANCH/$f: $(head -n1 "$work/curl.err")"
    real_ok=0
  fi
done

summary=$work/summary.md
{
  echo "### Security database scan (test/secdb-scan.sh)"
  echo
  echo "Every variant's SBOM against \`$SECDB_URL/$ALPINE_BRANCH\`."
  echo
} > "$summary"
if [ "$real_ok" = 1 ]; then
  scan_all real "$real"; rc=$?
  echo "| variant | packages below a version with security fixes |" >> "$summary"
  echo "|---|---|" >> "$summary"
  for v in $VARIANTS; do
    out=$work/scan/real/$v.out
    one=$(cat "$work/scan/real/$v.rc")
    # A listed version that could not be compared is a warning of rang's, shown as it is.
    [ ! -s "$work/scan/real/$v.err" ] || show "$work/scan/real/$v.err"
    # A database that lists none of the image's packages is not the database expected,
    # whatever it says: the base packages all have a history of fixes.
    listed=$(sed -n 's/^rang audit: .*; it lists \([0-9][0-9]*\) of them).*/\1/p' "$out")
    if [ "$one" -le 1 ] && [ "${listed:-0}" -eq 0 ]; then
      bad "$v, real database: it lists none of the packages of the SBOM: $(tail -n1 "$out")"
      echo "| $v | no verdict (the database lists none of its packages) |" >> "$summary"
      real_ok=0
      continue
    fi
    case $one in
      0)
        ok "$v, real database: $(cat "$out")"
        echo "| $v | none |" >> "$summary" ;;
      1)
        n=$(findings "$out" | cut -d' ' -f1 | sort -u | wc -l)
        findings "$out" | while IFS= read -r line; do
          echo "WARN - $v: $line"
          echo "::warning title=Security database scan ($v)::$line"
        done
        echo "| $v | $(findings "$out" | sed 's/|/\\|/g; s/$/<br>/' | tr -d '\n') |" >> "$summary"
        if [ -n "${SECDB_STRICT:-}" ]; then
          bad "$v, real database: $n package(s) below a version with security fixes (SECDB_STRICT is set)"
        else
          ok "$v, real database: the scan ran; $n package(s) below a version with security fixes are reported above and in the job summary, not failed (see the top of this file; SECDB_STRICT=1 fails)"
        fi ;;
      *)
        bad "$v, real database: no verdict (exit $one)"
        echo "| $v | no verdict (exit $one) |" >> "$summary" ;;
    esac
  done
  [ "$rc" -ne 4 ] || real_ok=0
else
  echo "The database could not be fetched: no scan." >> "$summary"
fi
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || cat "$summary" >> "$GITHUB_STEP_SUMMARY"

# --- the booted image ------------------------------------------------------------------------
if [ ! -e /dev/kvm ]; then
  note "no /dev/kvm here: \`rang audit\` in the booted image not run (CI does it)"
  [ "$fail" = 0 ] && echo "PASS - test/secdb-scan.sh" || echo "FAIL - test/secdb-scan.sh"
  exit $fail
fi
echo "== rang audit in the booted image"
# One boot, with a NIC (the last two commands download). Each command is followed by a
# marker line with its exit status; section <name> is what it printed (stdout and stderr).
cat > "$work/guest.sh" <<'EOF'
end() { echo "AUDIT-END $1 rc=$2"; }
rang audit --db /tmp/secdb-vuln.json; end vuln $?
rang audit --db /tmp/secdb-clean.json; end clean $?
rang audit --db /tmp/secdb-truncated.json; end truncated $?
rang audit --json --db /tmp/secdb-vuln.json; end json $?
rang audit --db https://secdb.invalid/nowhere; end nohost $?
mkdir -p /tmp/stand-in
printf '#!/bin/sh\necho "uid=$(id -u) gid=$(id -g) groups=$(id -G)" >&2\nexit 1\n' > /tmp/stand-in/wget
chmod 755 /tmp/stand-in /tmp/stand-in/wget
echo "shell: uid=$(id -u)"
PATH=/tmp/stand-in:$PATH rang audit; end wgetid $?
rang audit; end real $?
EOF
guest=$work/guest.out
NET=1 CMD_TIMEOUT=${CMD_TIMEOUT:-180} \
  GUEST_FILES="$fx/vuln.json:/tmp/secdb-vuln.json $fx/clean.json:/tmp/secdb-clean.json $fx/truncated.json:/tmp/secdb-truncated.json" \
  test/run.sh "$(cat "$work/guest.sh")" | tr -d '\r' > "$guest"
section() {
  awk -v n="$1" '/^AUDIT-END / { if ($2 == n) { printf "%s", buf; exit } buf = ""; next } { buf = buf $0 "\n" }' "$guest"
}
rc_of() { sed -n "s/^AUDIT-END $1 rc=//p" "$guest"; }

section vuln > "$work/guest-vuln.out"
if [ "$(rc_of vuln)" = 1 ] && findings "$work/guest-vuln.out" | cmp -s - "$fx/expected.txt" \
  && grep -q '^rang audit: .* of this system are below a version with security fixes' "$work/guest-vuln.out"; then
  ok "booted image, vulnerable fixture: \`rang audit\` exits 1 and prints the CVE ids and the fixed version:"
else
  bad "booted image, vulnerable fixture: exit '$(rc_of vuln)', wanted 1 and the lines of $fx/expected.txt"
fi
show "$work/guest-vuln.out"

section clean > "$work/guest-clean.out"
if [ "$(rc_of clean)" = 0 ] && [ "$(wc -l < "$work/guest-clean.out")" -eq 1 ] \
  && grep -q '^rang audit: none of the .* packages of this system is below' "$work/guest-clean.out"; then
  ok "booted image, clean fixture: exit 0, $(cat "$work/guest-clean.out")"
else
  bad "booted image, clean fixture: exit '$(rc_of clean)', wanted 0"; show "$work/guest-clean.out"
fi

section truncated > "$work/guest-truncated.out"
if [ "$(rc_of truncated)" = 4 ] && grep -q 'no verdict' "$work/guest-truncated.out" \
  && ! grep -q 'below a version' "$work/guest-truncated.out"; then
  ok "booted image, truncated database: exit 4 ($(head -n1 "$work/guest-truncated.out"))"
else
  bad "booted image, truncated database: exit '$(rc_of truncated)', wanted 4"; show "$work/guest-truncated.out"
fi

section json > "$work/guest-json.out"
if [ "$(rc_of json)" = 1 ] && python3 - "$work/guest-json.out" "$fx/expected.txt" "$(cat "$fx/above")" <<'EOF'
import json, sys
lines = open(sys.argv[1], encoding="utf-8").read().splitlines()
assert len(lines) == 1, lines
d = json.loads(lines[0])
want = [l.split(" ")[0] for l in open(sys.argv[2], encoding="utf-8")]
assert [a["package"] for a in d["affected"]] == want, d["affected"]
for a in d["affected"]:
    assert [f["version"] for f in a["fixes"]] == [sys.argv[3]], a
    assert a["fixes"][0]["ids"] == ["CVE-2099-10001", "CVE-2099-10002"], a
assert d["packages"] > len(want) and d["uncomparable"] == [], d
EOF
then
  ok "booted image, --json: exit 1, one JSON object naming the same packages, fixed version and CVE ids"
else
  bad "booted image, --json: exit '$(rc_of json)', or not the object expected"; show "$work/guest-json.out"
fi

section nohost > "$work/guest-nohost.out"
if [ "$(rc_of nohost)" = 4 ] && grep -q 'cannot download https://secdb.invalid/nowhere/main.json' "$work/guest-nohost.out" \
  && grep -q 'no verdict' "$work/guest-nohost.out" && ! grep -q 'below a version' "$work/guest-nohost.out"; then
  ok "booted image, a download that fails: exit 4 ($(head -n1 "$work/guest-nohost.out"))"
else
  bad "booted image, a download that fails: exit '$(rc_of nohost)', wanted 4"; show "$work/guest-nohost.out"
fi

section wgetid > "$work/guest-wgetid.out"
if [ "$(rc_of wgetid)" = 4 ] && grep -q '^shell: uid=0$' "$work/guest-wgetid.out" \
  && grep -q 'wget: uid=65534 gid=65534 groups=65534$' "$work/guest-wgetid.out"; then
  ok "booted image: started by root, the download runs as nobody ($(grep -o 'uid=65534.*' "$work/guest-wgetid.out"))"
else
  bad "booted image: the download does not run as nobody"; show "$work/guest-wgetid.out"
fi

section real > "$work/guest-real.out"
grc=$(rc_of real)
show "$work/guest-real.out"
findings "$work/guest-real.out" > "$work/findings.guest"
if [ "$grc" != 0 ] && [ "$grc" != 1 ]; then
  bad "booted image, real database: \`rang audit\` exits '$grc', wanted 0 or 1 (a verdict)"
elif [ "$real_ok" != 1 ]; then
  bad "booted image, real database: exit $grc, but there is no scan of the $VARIANT SBOM to compare it with"
else
  findings "$work/scan/real/$VARIANT.out" > "$work/findings.host"
  if [ "$grc" = "$(cat "$work/scan/real/$VARIANT.rc")" ] && cmp -s "$work/findings.guest" "$work/findings.host"; then
    ok "booted image, real database: \`rang audit\` downloads it and exits $grc, the same verdict and findings as the scan of the $VARIANT SBOM"
  else
    bad "booted image, real database: exit $grc, the scan of the $VARIANT SBOM exit $(cat "$work/scan/real/$VARIANT.rc"), or other findings"
    diff "$work/findings.host" "$work/findings.guest" | head -n 20
  fi
fi

[ "$fail" = 0 ] && echo "PASS - test/secdb-scan.sh" || echo "FAIL - test/secdb-scan.sh"
exit $fail
