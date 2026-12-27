#!/bin/sh
# The command blocks of docs/recovery.md, for the tests that run them as they are written there
# (test/recovery.sh, test/esp-boot.sh). Sourced, with $PAGE set.

# step_names: the step names of the page, in its order, one per line.
step_names() { sed -n 's/^<!-- recovery-step: \([a-z-]*\) -->$/\1/p' "$PAGE"; }
# page_wellformed: every step marker is followed by one `sh` block, every `sh` block has a
# marker, and a block holds only command lines (no blank line, no comment).
page_wellformed() {
	awk '
		/^<!-- recovery-step: [a-z-]+ -->$/ { if (want) wrong = 1; want = 1; steps++; next }
		/^```sh$/ { if (!want) wrong = 1; want = 0; inblock = 1; n = 0; next }
		/^```$/ && inblock { if (n == 0) wrong = 1; inblock = 0; next }
		inblock { n++; if ($0 == "" || $0 ~ /^[ \t]*#/) wrong = 1; next }
		want && $0 != "" { wrong = 1 }
		END { exit (wrong || want || inblock || steps == 0) ? 1 : 0 }
	' "$PAGE"
}
# step_lines <step>: the command lines of that block.
step_lines() {
	awk -v step="$1" '
		/^<!-- recovery-step: [a-z-]+ -->$/ { name = $3; next }
		/^```sh$/ { inblock = 1; next }
		/^```$/ { inblock = 0; name = ""; next }
		inblock && name == step { print }
	' "$PAGE"
}
# transcript <label> <step>...: guest text that runs the lines of those blocks, in order.
# Each line is shown first, as "[<label>/<step>.<n>] $ <line>", then run exactly as the page
# has it, then its exit status is recorded as "[<label>/<step>.<n>] rc=<status>".
transcript() {
	t_label=$1
	shift
	for t_step; do
		step_lines "$t_step" | awk -v id="$t_label/$t_step" '{
			printf "cat <<'\''PAGE_LINE'\''\n[%s.%d] $ %s\nPAGE_LINE\n", id, NR, $0
			printf "%s\n", $0
			printf "echo \"[%s.%d] rc=$?\"\n", id, NR
		}'
	done
}
