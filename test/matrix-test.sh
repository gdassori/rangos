#!/bin/sh
# T10.4 end-to-end: the matrix runner (test/matrix) and the pull-request tier of the real
# matrix (test/matrix.toml). Two parts:
#   1. the runner on a fixture matrix whose cells are plain commands
#      (test/fixtures/matrix.toml), no VM: `list`; a tier that passes exits 0; a failing
#      cell makes `run` exit 1 after every cell has run, with a table that names it; a
#      cell with a FAIL marker and exit 0 also fails (F163); a cell
#      that cannot run (exit 77) and a cell killed at its timeout are failures; a cell that
#      is not implemented is never run and never counted as passed; a matrix file with a
#      mistake (not TOML, TOML of another shape, a value of the wrong type) is refused
#      with exit 2 and one line, never a traceback. Then the real file: it loads, and its cells and
#      tiers are those of the table of D10.2 in plan/design/10-quality.md. The fixture
#      runs' own output is kept out of this test's output (it holds planted FAIL lines)
#      and shown only when a check on it fails.
#   2. `test/matrix run --pr` on the real matrix: the smoke suite (test/smoke.sh) in every
#      cell of the pull-request tier, on the images `./build.sh all` and test/variants.sh
#      left in out/ (CI runs both before this test). Needs docker and /dev/kvm; without
#      them the cells cannot run, which is a failure here too, by the runner's own rule.
# --host runs the fixture and matrix inventory checks only, without booting VMs.
set -u
case "${1:-}" in
  '') [ "$#" -eq 0 ] || exit 2 ;;
  --host) [ "$#" -eq 1 ] || exit 2 ;;
  *) echo "usage: $0 [--host]" >&2; exit 2 ;;
esac
TESTDIR=$(cd "$(dirname "$0")" && pwd)
ROOT=$(dirname "$TESTDIR")
cd "$ROOT" || exit 1
. ./recipe.conf
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
FIX=test/fixtures/matrix.toml

fail=0
ok() { echo "ok   - $1"; }
# The output of the run under test, marked so that none of its lines reads as a check.
bad() { echo "FAIL - $1"; fail=1; printf '%s\n' "$out" | sed 's/^/    | /'; }
# run <command...>: its output (both streams) in $out, its exit status in $rc.
run() { out=$("$@" 2>&1); rc=$?; }
has() { printf '%s\n' "$out" | grep -qF -- "$1"; }
# row <cell> <tier> <result> <ok> <FAIL> <skip> <note>: that row is in the table, whatever
# its seconds ("-" for a count means the cell was not run).
row() { printf '%s\n' "$out" | grep -qxE -- "\| $1 \| $2 \| $3 \| [0-9-]+ \| $4 \| $5 \| $6 \| $7 \|"; }
# expect <description> <exit status> <check...>: the last run ended with that status and
# the check holds.
expect() {
  desc=$1 want=$2; shift 2
  if [ "$rc" -eq "$want" ] && "$@"; then ok "$desc"; else bad "$desc (exit $rc, wanted $want)"; fi
}

echo "== the runner on the fixture matrix ($FIX)"
run test/matrix list --matrix "$FIX"
expect "list: the cells of each tier, nothing run" 0 eval '
  has "pr (every pull request):" && has "core-vm-qemu-iso  true" &&
  has "core-hw-qemu-efi  not implemented: T99.9: a fixture cell with nothing to run" &&
  has "9 cells, 7 implemented, 2 not implemented" && ! has "== cell"'

run test/matrix run --pr --matrix "$FIX"
expect "run --pr: every cell passes, exit 0, the table counts the cells' ok and skip lines" 0 eval '
  row core-vm-qemu-efi pr pass 2 0 1 "" && row core-vm-qemu-iso pr pass 0 0 0 "" &&
  has "matrix: 3 cell(s): 2 passed, 0 failed, 0 could not run, 1 not implemented"'
expect "run --pr: the cell that is not implemented is in the table as such, and was not run" 0 eval '
  row core-hw-qemu-efi pr "not implemented" - - - "T99.9: a fixture cell with nothing to run" &&
  ! has "== cell core-hw-qemu-efi"'

run test/matrix run --nightly --matrix "$FIX"
expect "run --nightly: one failing cell, exit 1, the table names it" 1 eval '
  row core-hw-qemu-iso nightly FAIL 1 1 0 "exit 3" && has "matrix: FAIL: core-hw-qemu-iso (exit 3)"'
expect "run --nightly: the cells before and after the failing one ran and passed" 1 eval '
  row core-vm-qemu-installed nightly pass 1 0 0 "" && row desktop-qemu-iso nightly pass 1 0 0 "" &&
  has "matrix: 3 cell(s): 2 passed, 1 failed, 0 could not run, 0 not implemented"'

# F163: a test can accidentally print a failed assertion yet return success.
# Count both streams and continue to the next cell; prose and a longer word
# beginning with FAIL are not markers.
cat > "$tmp/false-pass.toml" <<'EOF'
[[cell]]
variant = "core-vm"
target = "qemu"
medium = "efi"
tier = "pr"
run = "echo 'FAIL - first'; echo 'FAIL - second' >&2; exit 0"

[[cell]]
variant = "core-vm"
target = "qemu"
medium = "iso"
tier = "pr"
run = "echo 'ok - next'; echo 'diagnostic mentions FAIL'; echo 'FAILURE is not a marker'"
EOF
run test/matrix run --pr --matrix "$tmp/false-pass.toml"
expect "F163: two FAIL markers with exit 0 fail the cell; later cell passes" 1 eval '
  row core-vm-qemu-efi pr FAIL 0 2 0 "2 FAIL line[(]s[)] despite exit 0" &&
  row core-vm-qemu-iso pr pass 1 0 0 "" &&
  has "matrix: 2 cell(s): 1 passed, 1 failed, 0 could not run, 0 not implemented" &&
  has "matrix: FAIL: core-vm-qemu-efi (2 FAIL line(s) despite exit 0)"'

run test/matrix run --weekly --matrix "$FIX"
expect "run --weekly: a cell that cannot run here is reported as such and fails the run" 1 eval '
  row desktop-qemu-installed weekly "cannot run" 0 0 0 "no fixture device" &&
  has "matrix: cannot run: desktop-qemu-installed (no fixture device)"'

start=$(date +%s)
run test/matrix run --release --matrix "$FIX"
expect "run --release: a cell still running at its timeout is killed and fails the run" 1 eval '
  row core-hw-laptop-iso release FAIL 1 0 0 "killed at its timeout of 1 s" && [ $(($(date +%s) - start)) -lt 30 ]'

run test/matrix run --report --matrix "$FIX"
expect "run --report: only a cell that is not implemented, nothing run, exit 0" 0 \
  has "matrix: 1 cell(s): 0 passed, 0 failed, 0 could not run, 1 not implemented"
run test/matrix run --report --strict --matrix "$FIX"
expect "run --report --strict: a cell that is not implemented fails the run" 1 \
  has "matrix: not implemented: core-hw-community-any (T99.9: never run here)"
run test/matrix run --cell core-hw-qemu-efi --matrix "$FIX"
expect "run --cell <a cell that is not implemented>: exit 1" 1 \
  has "matrix: not implemented: core-hw-qemu-efi"
run test/matrix run --pr --cell core-hw-qemu-iso --matrix "$FIX"
expect "run --pr --cell <failing cell>: both selections run, exit 1" 1 eval '
  row core-vm-qemu-efi pr pass 2 0 1 "" && row core-hw-qemu-iso nightly FAIL 1 1 0 "exit 3"'

run test/matrix run --cell no-such-cell --matrix "$FIX"
expect "run --cell <unknown name>: exit 2, nothing run" 2 eval 'has "no such cell: no-such-cell" && ! has "== cell"'
run test/matrix run --matrix "$FIX"
expect "run without a selection: usage, exit 2" 2 has "Usage:"
run test/matrix run --pr --matrix "$tmp/missing.toml"
expect "a matrix file that does not exist: exit 2" 2 has "missing.toml"

# refused <description> <text of the message> <matrix file content>: exit 2 with that
# message as the one line of output (no traceback), nothing run.
one_line() { [ "$(printf '%s\n' "$out" | wc -l)" -eq 1 ] && case $out in "matrix: "*) ;; *) return 1 ;; esac; }
refused() {
  msg=$2
  printf '%s\n' "$3" > "$tmp/bad.toml"
  run test/matrix run --pr --matrix "$tmp/bad.toml"
  expect "refused: $1" 2 eval 'has "$msg" && one_line && ! has "== cell"'
}
cell='[[cell]]
variant = "core-vm"
target = "qemu"
medium = "efi"
tier = "pr"'
refused "a cell with neither run nor pending" "needs exactly one of run and pending" "$cell"
refused "a cell with both run and pending" "needs exactly one of run and pending" "$cell
run = \"true\"
pending = \"T99.9\""
refused "the same cell twice" "cell core-vm-qemu-efi: defined twice" "$cell
run = \"true\"
$cell
run = \"true\""
refused "an unknown key" "unknown key 'image'" "$cell
run = \"true\"
image = \"x\""
refused "a variant the recipe does not have" "variant = 'nosuch'" "[[cell]]
variant = \"nosuch\"
target = \"qemu\"
medium = \"efi\"
tier = \"pr\"
run = \"true\""
refused "an unknown tier" "tier = 'hourly'" "[[cell]]
variant = \"core-vm\"
target = \"qemu\"
medium = \"efi\"
tier = \"hourly\"
run = \"true\""
refused "a file that is not TOML" "bad.toml" "[[cell]
variant ="
# Valid TOML of the wrong shape: every one a refusal, none a traceback.
not_table="not a table (a cell is written as [[cell]] and its keys)"
refused "a cell that is a number (cell=[1])" "cell 1: $not_table" 'cell=[1]'
refused "a cell that is a string" "cell 1: $not_table" 'cell=["x"]'
refused "a cell that is an array (nested arrays)" "cell 1: $not_table" 'cell=[[1]]'
refused "a number after a table in the cell array" "cell 2: $not_table" \
  'cell = [{variant = "core-vm", target = "qemu", medium = "efi", tier = "pr", run = "true"}, 2]'
no_cells="expected [[cell]] tables and nothing else"
refused "cell is a number, not an array" "$no_cells" 'cell = 1'
refused "cell is one table, not an array of tables" "$no_cells" '[cell]
variant = "core-vm"'
refused "an empty array of cells" "$no_cells" 'cell = []'
refused "an empty file" "$no_cells" ''
refused "a top-level key beside the cells" "$no_cells" "limit = 1
$cell
run = \"true\""
# with <key> <TOML value> [<line to add>]: the cell above with that key's value replaced.
with() { printf '%s\n' "$cell" | sed "s|^$1 = .*|$1 = $2|"; [ $# -lt 3 ] || printf '%s\n' "$3"; }
refused "a number where the variant is expected" "cell 1: variant = 1, expected one of:" "$(with variant 1 'run = "true"')"
refused "a list where the target is expected" "cell 1: target = ['qemu'], expected one of:" "$(with target '["qemu"]' 'run = "true"')"
refused "a table where the medium is expected" "cell 1: medium = {'a': 1}, expected one of:" "$(with medium '{a = 1}' 'run = "true"')"
refused "a boolean where the tier is expected" "cell 1: tier = True, expected one of:" "$(with tier true 'run = "true"')"
refused "a variant of two lines" "cell 1: variant = 'a\\nb', expected one of:" "$(with variant '"a\\nb"' 'run = "true"')"
one_text="cell core-vm-qemu-efi: run or pending must be one line of text"
refused "a number where the command is expected" "$one_text" "$cell
run = 5"
refused "a list where the command is expected" "$one_text" "$cell
run = [\"true\"]"
refused "an empty command" "$one_text" "$cell
run = \"\""
refused "a command of two lines" "$one_text" "$cell
run = \"a\\nb\""
refused "a table where the pending note is expected" "$one_text" "$cell
pending = {task = \"T99.9\"}"
seconds="cell core-vm-qemu-efi: timeout must be a whole number of seconds, 1 to 86400"
for value in '"5"' '[5]' 1.5 true 0 -3 99999999999999999999 nan; do
  refused "timeout = $value" "$seconds" "$cell
run = \"true\"
timeout = $value"
done
printf '[[cell]]\nvariant = "\377\376"\n' > "$tmp/bad.toml"
run test/matrix run --pr --matrix "$tmp/bad.toml"
expect "refused: a file that is not UTF-8" 2 eval 'has "bad.toml" && one_line'
python3 -c 'print("cell = " + "[" * 100000 + "]" * 100000)' > "$tmp/bad.toml"
run test/matrix run --pr --matrix "$tmp/bad.toml"
expect "refused: arrays nested 100000 deep" 2 eval 'has "nested too deeply" && one_line'
run test/matrix run --pr --matrix "$tmp"
expect "refused: a directory given as the matrix file" 2 one_line
run test/matrix list --matrix "$tmp/bad.toml"
expect "list refuses a bad matrix file the same way" 2 one_line

echo "== the real matrix (test/matrix.toml)"
run test/matrix list
expect "test/matrix.toml loads" 0 has "pr (every pull request):"
listed=$out
# The table of D10.2 as "<tier> <cell>" lines; a cell text it does not know is "? <text>".
python3 - plan/design/10-quality.md > "$tmp/design" <<'PY'
import re, sys
COLS = {"QEMU efi": "qemu-efi", "QEMU iso (live)": "qemu-iso", "QEMU installed": "qemu-installed",
        "Reference laptop iso": "laptop-iso", "Reference laptop installed": "laptop-installed",
        "Community": "community-any"}
TIERS = (("every PR", "pr"), ("nightly", "nightly"), ("weekly", "weekly"),
         ("each release candidate", "release"), ("per report", "report"))
head = None
with open(sys.argv[1], encoding="utf-8") as f:
    section = f.read().split("### D10.2 ", 1)[1].split("\n### ", 1)[0]
for line in section.splitlines():
    if not line.startswith("|"):
        if head:
            break
        continue
    fields = [x.strip() for x in line.strip().strip("|").split("|")]
    if head is None:
        head = [COLS.get(x, "? " + x) for x in fields[1:]]
    elif not re.fullmatch(r"-+", fields[0]):
        for col, text in zip(head, fields[1:]):
            if text == "n/a":
                continue
            tier = next((t for prefix, t in TIERS if text.startswith(prefix)), "? " + text)
            print(tier, f"{fields[0]}-{col}")
PY
printf '%s\n' "$listed" | awk '/^[a-z]+( \(.*\))?:$/ { sub(/[ :].*/, ""); tier = $0; next } /^  / { print tier, $1 }' | sort > "$tmp/matrix"
sort -o "$tmp/design" "$tmp/design"
out=$(diff "$tmp/design" "$tmp/matrix" 2>&1); rc=$?
expect "its cells and tiers are those of the table of D10.2 ($(grep -c . "$tmp/design") cells; '<' the design, '>' the file)" 0 test -s "$tmp/design"
img=out/desktop/$PRODUCT_ID.iso
if [ -e "$img" ]; then
  echo "$img exists: the missing-image case of the real suite is not checked here"
else
  run test/matrix run --cell desktop-qemu-iso
  expect "a real cell whose image is not built ($img) cannot run, and that is a failure" 1 eval '
    has "| desktop-qemu-iso | nightly | cannot run | " && has "no $img"'
fi

if [ "${1:-}" != --host ]; then
  echo "== the pull-request tier of the real matrix: test/matrix run --pr"
  test/matrix run --pr
  rc=$?
  out="(the output of that run is above)"
  expect "test/matrix run --pr: every cell of the pull-request tier passes" 0 true
fi

if [ "$fail" -eq 0 ]; then echo "matrix-test.sh: all checks passed"; else echo "matrix-test.sh: FAILURES above" >&2; fi
exit "$fail"
