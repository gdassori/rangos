#!/bin/sh
# T01.5: the telemetry policy page (docs/telemetry.md) against the decision it states
# (D01.9 in plan/design/01-product.md) and against the tree. Needs no VM and no build.
#
# Usage: test/telemetry-doc.sh [page]     (default: docs/telemetry.md)
#
#   - the field classes are read from the design, not written here: the first column of the
#     table of D01.9 ("Class | Fields"). The page must have, for each class, a section whose
#     heading is the class's name (case and backticks aside) with a table of at least one
#     field in it. A copy of the page without one class's heading must be refused, for every
#     class, so a check that lets anything through fails too;
#   - the page points at the schema file by the path the design gives;
#   - the page says nothing exists that does not: while the tree has no schema file, the
#     page must say that nothing is collected or sent today and that the file does not exist
#     yet; once the file is there, a page that still says that it does not exist, or that
#     nothing described on the page exists, fails. The same for the `telemetry` verb of
#     `rang`, read from docs/man/rang.1 (cli/ tests that the man page is the verb table);
#   - README.md links the page.
# Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
set -u
ROOT=$(cd "$(dirname "$0")/.." && pwd)
# A page given as an argument is relative to where the caller is; the rest is read from the tree.
PAGE=docs/telemetry.md
if [ $# -ge 1 ]; then
  case $1 in /*) PAGE=$1 ;; *) PAGE=$PWD/$1 ;; esac
fi
cd "$ROOT" || exit 1
DESIGN=plan/design/01-product.md
SCHEMA=telemetry/schema.json
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail=0
ok() { echo "ok   - $*"; }
bad() { echo "FAIL - $*"; fail=1; }

# A name as it is compared: no backticks, lower case.
norm() { tr -d '`' | tr '[:upper:]' '[:lower:]'; }

# The classes of D01.9, one per line: the first cell of each row of the first table of
# the section, after its header row (which must be "Class") and the |---| row.
design_classes() {
  awk '
    /^### D01\.9 / { sec = 1; next }
    sec && /^##+ / { exit }
    sec && /^[ \t]*\|/ {
      split($0, c, "|"); cell = c[2]
      gsub(/^[ \t]+|[ \t]+$/, "", cell)
      row++
      if (row == 1) { if (cell != "Class") exit 3; next }
      if (cell ~ /^:?-+:?$/) next
      print cell
      next
    }
    sec && row { exit }
  ' "$DESIGN"
}

# The sections of a page, one per line: "<number of table rows with a field> <heading>",
# the heading normalized. A table row with a field is a |...| line that is neither the
# first of its table nor the |---| row.
page_sections() {
  awk '
    function flush() { if (head != "") print rows " " head }
    /^#+ / { flush(); head = $0; sub(/^#+ +/, "", head); rows = 0; intable = 0; next }
    /^[ \t]*\|/ {
      if (!intable) { intable = 1; next }
      if ($0 ~ /^[ \t]*\|[ \t]*:?-+:?[ \t]*\|/) next
      rows++; next
    }
    { intable = 0 }
    END { flush() }
  ' "$1" | norm
}

# has_class <page> <class>: 0 if the page has that class's section with a field in it,
# 1 if the section is missing, 2 if it has no field.
has_class() {
  want=$(printf '%s\n' "$2" | norm)
  page_sections "$1" | awk -v want="$want" '
    { n = $1; sub(/^[0-9]+ /, "") }
    $0 == want { found = 1; if (n > 0) full = 1 }
    END { exit full ? 0 : (found ? 2 : 1) }
  '
}

# says <page> <text>: the page contains the text, however its lines are wrapped.
says() { tr '\n' ' ' < "$1" | tr -s ' ' | grep -qF -- "$2"; }

[ -f "$PAGE" ] || { bad "$PAGE does not exist"; exit 1; }

echo "== the field classes of D01.9"
design_classes > "$tmp/classes"; rc=$?
count=$(grep -c . "$tmp/classes")
if [ "$rc" -ne 0 ] || [ "$count" -eq 0 ]; then
  bad "no table 'Class | Fields' found under '### D01.9' in $DESIGN"
else
  ok "$DESIGN, D01.9: $count field classes"
  while IFS= read -r class; do
    has_class "$PAGE" "$class"
    case $? in
      0) ok "the page has the class '$class' with its fields" ;;
      2) bad "the page has a section '$class' without a table of fields" ;;
      *) bad "the page has no section for the class '$class'" ;;
    esac
    # The same page without that heading must be refused.
    want=$(printf '%s\n' "$class" | norm)
    awk -v want="$want" '
      /^#+ / { h = $0; sub(/^#+ +/, "", h); gsub(/`/, "", h); if (tolower(h) == want) next }
      { print }
    ' "$PAGE" > "$tmp/without.md"
    if has_class "$tmp/without.md" "$class"; then
      bad "a copy of the page without the heading of '$class' is not refused"
    else
      ok "a copy of the page without the heading of '$class' is refused"
    fi
  done < "$tmp/classes"
fi

echo "== the schema file"
n=$(grep -c -- "$SCHEMA" "$PAGE")
if [ "$n" -ge 1 ]; then ok "the page points at $SCHEMA ($n lines)"; else bad "the page does not name $SCHEMA"; fi

echo "== the page against the tree"
today='nothing is collected or sent today'
nothing='nothing described on this page exists yet'
nofile='The file does not exist yet'
if [ -e "$SCHEMA" ]; then
  if says "$PAGE" "$nothing" || says "$PAGE" "$nofile"; then
    bad "$SCHEMA exists, and the page still says '$nothing' or '$nofile': update the page"
  else
    ok "$SCHEMA exists, and the page does not say that it is missing"
  fi
else
  if says "$PAGE" "$today"; then
    ok "no $SCHEMA in the tree, and the page says '$today'"
  else
    bad "no $SCHEMA in the tree, and the page does not say '$today'"
  fi
  if says "$PAGE" "$nofile"; then
    ok "the page says of the schema file: '$nofile'"
  else
    bad "no $SCHEMA in the tree, and the page does not say '$nofile'"
  fi
fi
noverb='`rang` has no `telemetry` command'
if grep -qx -- '\.B telemetry' docs/man/rang.1; then
  if says "$PAGE" "$noverb"; then
    bad "rang has a telemetry verb (docs/man/rang.1), and the page still says '$noverb': update the page"
  else
    ok "rang has a telemetry verb, and the page does not deny it"
  fi
elif says "$PAGE" "$noverb"; then
  ok "rang has no telemetry verb (docs/man/rang.1), and the page says so"
else
  bad "rang has no telemetry verb (docs/man/rang.1), and the page does not say '$noverb'"
fi

echo "== the link"
if grep -qF -- '(docs/telemetry.md)' README.md; then
  ok "README.md links docs/telemetry.md"
else
  bad "README.md does not link docs/telemetry.md"
fi

[ "$fail" -eq 0 ] && echo "PASS - telemetry-doc" || echo "FAIL - telemetry-doc"
exit $fail
