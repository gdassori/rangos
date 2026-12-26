#!/bin/sh
# F68, test scaffolding only: records the graphical session of the smoke test, from inside
# the guest (sway runs there on its headless backend, so the display of the virtual machine
# shows nothing of it). test/mkinstalled.sh (DESKTOP=1) puts this file on the test disk as
# /usr/local/bin/smoke-recorder.sh, and wf-recorder with it; neither is ever in the image
# or on a disk the installer makes for a person.
#
# Usage: smoke-recorder.sh start    from sway's configuration, before the driver: records
#                                   until it is told to stop, or a bound below is reached
#        smoke-recorder.sh stop     from the driver, after its last step: ends the file and
#                                   waits for it, five seconds at most
#
# Leaves in /tmp/smoke: desktop.mkv; recorder.log, what wf-recorder said; desktop.status,
# one line written when it ended: its exit status, the guest's uptime at its start and at
# its end, and `asked` (the driver stopped it) or `alone` (it ended by itself, or at the
# bound of its length). Nothing here can fail a step of the smoke test: without a whole
# recording test/qemu.py says why and the film of the run shows the pictures instead.
#
# Why wf-recorder and not a picture taken by grim every tenth of a second: measured with
# the driver of the smoke test on two processors, a session of 20 s that costs 2.4 s of
# processor time by itself: grim manages 4 pictures a second for 2.6 s more (PNG, 4.6 MiB
# in 81 files) or 1.6 s more (JPEG, 6.2 MiB in 92); wf-recorder makes 10 frames a second for
# 2.0 s more and one file of 0.3 MiB, which can leave the guest through its serial line.
# It copies the screen only when something on it changed.
OUT=/tmp/smoke
REC=$OUT/desktop.mkv
STATUS=$OUT/desktop.status
ASKED=$OUT/desktop.asked
# The bounds. The session lasts about 20 s, and 150 s if every step runs into its timeout.
# At MAX_SECONDS the recorder is asked to end, and the file is whole; a file of MAX_KIB kills
# it (SIGXFSZ), and the recording is given up. The second bound cannot be less than one
# frame of the screen, 3.6 MiB: it holds for the memory wf-recorder shares with sway, too.
MAX_SECONDS=180
MAX_KIB=6144
uptime_s() { cut -d' ' -f1 /proc/uptime; }

case ${1:-} in
start)
	mkdir -p "$OUT"
	rm -f "$REC" "$STATUS" "$ASKED"
	ulimit -c 0
	ulimit -f $((MAX_KIB * 2)) # in blocks of 512 bytes
	begun=$(uptime_s)
	# nice: the session goes first. 10 frames a second is what the film has. out_range=pc:
	# wf-recorder marks its file as using the full range of brightness, so the frames must
	# too (white came out as light grey without it).
	timeout -s INT -k 5 "$MAX_SECONDS" nice -n 19 wf-recorder -y -f "$REC" -r 10 \
		-F scale=out_range=pc -x yuv420p \
		-c libx264 -p preset=veryfast -p crf=26 -p threads=1 </dev/null >"$OUT/recorder.log" 2>&1
	rc=$?
	how=alone
	[ -e "$ASKED" ] && how=asked
	echo "$rc $begun $(uptime_s) $how" >"$STATUS"
	;;
stop)
	[ ! -e "$STATUS" ] || exit 0 # it has ended already
	: >"$ASKED"
	pkill -INT -x wf-recorder 2>/dev/null
	i=0
	while [ "$i" -lt 25 ] && [ ! -s "$STATUS" ]; do
		sleep 0.2
		i=$((i + 1))
	done
	[ -s "$STATUS" ] || pkill -KILL -x wf-recorder 2>/dev/null
	;;
*)
	echo "usage: $0 start|stop" >&2
	exit 2
	;;
esac
exit 0
