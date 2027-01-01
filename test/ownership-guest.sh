# What somebody other than root may change on the installed system outside /home, or run as root
# (T10.12, F158). Not a program: the shell of root on the installed disk reads it, from
# test/ownership.sh and from test/desktop_installed.py (the disk with the desktop).
#
# audit <TAG>: one "<TAG>: <path>" line for each entry of the filesystem of / that
#   - belongs to another account than root;
#   - may be written by everybody, but for a directory with the sticky bit (/tmp), or by a group
#     other than root's. A link has no mode of its own;
#   - is a program with the set-user-ID or set-group-ID bit.
# find's own errors are lines too, and fail the gate. Then "<TAG>_RC=<find's status>", and
# "INFO <mode> <owner>:<group> <path>" for a person who reads the log.
audit() {
	found=$(find / -xdev ! -path "/home/*" \( ! -user 0 \
		-o ! -type l \( -perm -0002 ! \( -type d -perm -1000 \) -o -perm -0020 ! -group 0 \) \
		-o -type f -perm /6000 \) 2>&1); rc=$?
	[ -z "$found" ] || printf '%s\n' "$found" | sed "s|^|$1: |"
	echo "$1_RC=$rc"
	printf '%s\n' "$found" | while IFS= read -r path; do stat -c 'INFO %A %U:%G %n' "$path" 2>/dev/null; done
}
