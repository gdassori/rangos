"""A time server for test/clock.sh, where the guest reaches none of the Internet's (T03.5).
  ntp.py serve         answers every NTP request with this machine's time, on UDP port 123
  ntp.py ask <server>  asks <server>, three times at most: exit status 0 if it answers
"""
import socket
import struct
import sys
import time


def now():
    t = time.time() + 2208988800  # NTP counts from 1900
    return struct.pack("!II", int(t), int(t % 1 * 2**32))


def serve():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.bind(("", 123))
    while True:
        request, client = s.recvfrom(1024)
        if len(request) >= 48:
            # The version asked for, mode 4 (server); stratum 1; the client's own time stamp back.
            head = struct.pack("!BBbbII4s", request[0] & 0x38 | 4, 1, 4, -20, 0, 0, b"TEST")
            s.sendto(head + now() + request[40:48] + now() + now(), client)


def ask(server):
    for _ in range(3):
        try:
            s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
            s.settimeout(3)
            s.connect((server, 123))
            s.send(b"\x23" + bytes(47))
            return 0 if len(s.recv(1024)) >= 48 else 1
        except OSError as e:
            print(f"{server}: {e}")
    return 1


sys.exit(serve() if sys.argv[1] == "serve" else ask(sys.argv[2]))
