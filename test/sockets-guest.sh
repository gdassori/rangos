# T03.3: the sockets that wait for somebody on the network, on the local machine too. For root
# in the guest: test/services.sh, test/installed-network.sh and test/sockets.sh put this file
# into what they run there and call sockets_report. Sourced on its own it does nothing.

# Every socket allowed, one per line: protocol, program, lowest and highest port, in how many
# of twelve samples a second apart it may be, and why. Anything else is a listener.
ALLOWED="
udp chronyd 32768 65535 8 looks up its NTP servers: a new port each time, for 5 s at most; it answers nobody
"

# sockets: one line each, now: <protocol> <address:port> <program>. core-vm has no ss.
sockets() {
	if command -v ss >/dev/null; then
		ss -H -lntup | awk '{ p = $7; sub(/^users:\(\("/, "", p); sub(/".*/, "", p)
			if (gsub(/\(/, "", $7) > 2) p = p "+"; print $1, $5, p == "" ? "?" : p }'
	else
		netstat -lntup | awk '/^(tcp|udp)/ { sub(/6$/, "", $1); p = $NF; sub(/^[0-9]*\//, "", p); print $1, $4, p }'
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

# sockets_report: LISTENING=<how many are not allowed>, then the control: two listeners of its
# own, which have to be found: PLANTED=2.
sockets_report() {
	n=0
	while [ "$n" -lt 12 ]; do sockets; n=$((n + 1)); sleep 1; done > /tmp/sockets
	echo '$ listening sockets, twelve times (samples, socket)'
	sort /tmp/sockets | uniq -c
	found=$(not_allowed < /tmp/sockets)
	echo "listeners: ${found:-none}"
	echo "LISTENING=$(printf '%s' "$found" | grep -c .)"
	nc -l -p 40000 > /dev/null 2>&1 & planted=$!
	nc -u -l -p 40001 > /dev/null 2>&1 & planted="$planted $!"
	sleep 1
	echo "PLANTED=$(sockets | not_allowed | grep -cE '^(tcp|udp) [^ ]*:4000[01] ')"
	kill $planted 2>/dev/null
	rm -f /tmp/sockets
}
