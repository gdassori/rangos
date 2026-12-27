# T03.3: the sockets that wait for somebody on the network, on the local machine too. For root
# in the guest: test/services.sh, test/installed-network.sh and test/sockets.sh put this file
# into what they run there, call sockets_report and judge what it prints with sockets_proven.
# Sourced on its own it does nothing.

# Every socket allowed, one per line: protocol, program, lowest and highest port, in how many
# of twelve samples a second apart it may be, and why. Anything else is a listener.
ALLOWED="
udp chronyd 32768 65535 8 looks up its NTP servers: a new port each time, for 5 s at most; it answers nobody
"

# sockets: one line each, now: <protocol> <address:port> <program>. No line is a good answer;
# the exit status says whether they could be read. core-vm has no ss.
sockets() {
	if command -v ss >/dev/null; then
		raw=$(ss -H -lntup) || return 1
		printf '%s\n' "$raw" | awk 'NF { p = $7; sub(/^users:\(\("/, "", p); sub(/".*/, "", p)
			if (gsub(/\(/, "", $7) > 2) p = p "+"; print $1, $5, p == "" ? "?" : p }'
	else
		raw=$(netstat -lntup) || return 1
		printf '%s\n' "$raw" | awk '/^(tcp|udp)/ { sub(/6$/, "", $1); p = $NF; sub(/^[0-9]*\//, "", p); print $1, $4, p }'
	fi
}

# not_allowed: reads the samples of `sockets`, prints the ones that are not on the list.
not_allowed() {
	awk -v list="$ALLOWED" '
		BEGIN { n = split(list, rule, "\n") }
		{ seen[$0]++ }
		END { for (s in seen) {
			split(s, f, " "); port = f[2]; sub(/.*:/, "", port); fine = 0
			for (i = 1; i <= n; i++) { split(rule[i], r, " ")
				if (f[1] == r[1] && f[3] == r[2] && port + 0 >= r[3] + 0 && port + 0 <= r[4] + 0 && seen[s] <= r[5] + 0) fine = 1 }
			if (!fine) print s } }'
}

# sockets_report: SAMPLES=<how many of the twelve could be read>, LISTENING=<how many sockets
# are not allowed>, then the control: two listeners of its own, which have to be found.
sockets_report() {
	samples=$(mktemp) n=0 good=0
	while [ "$n" -lt 12 ]; do
		if sockets >> "$samples"; then good=$((good + 1)); fi
		n=$((n + 1)); sleep 1
	done
	echo '$ listening sockets, twelve times (samples, socket)'
	sort "$samples" | uniq -c
	found=$(not_allowed < "$samples")
	rm -f "$samples"
	echo "listeners: ${found:-none}"
	echo "SAMPLES=$good"
	echo "LISTENING=$(printf '%s' "$found" | grep -c .)"
	nc -l -p 40000 > /dev/null 2>&1 & planted=$!
	nc -u -l -p 40001 > /dev/null 2>&1 & planted="$planted $!"
	sleep 1
	if control=$(sockets); then
		echo "PLANTED=$(printf '%s\n' "$control" | sed -n 's/^\([a-z]*\) [^ ]*:\(4000[01]\) .*/\1:\2/p' | sort | tr '\n' ' ')"
	else
		echo "PLANTED=not read"
	fi
	kill $planted 2>/dev/null
}

# sockets_proven <output>: for the test, on its own side: true if sockets_report read all
# twelve samples, none has a listener, and its two were found, one row each.
sockets_proven() {
	for l in SAMPLES=12 LISTENING=0 "PLANTED=tcp:40000 udp:40001 "; do
		printf '%s\n' "$1" | grep -qxF -- "$l" || return 1
	done
}
