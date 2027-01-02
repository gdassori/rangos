"""T11.19 (D11.10): a machine installed from the /etc repository of another one. Run by
test/rebuild.sh in the QEMU container (test/qemu.py drive /image/<medium> /work/test/rebuild.py).

Here are only the machines and the git server: the live medium with two blank disks, then each of
the two disks that were installed. What is done in them, and every check, is in
test/guest-check/src/rebuild.rs, whose first lines say what its parts are.

With the disk of the notes (test/rebuild.sh repeat, T10.15): machine A, its changes, its way
back, then B and C made from its repository. The same there: test/guest-check/src/repeat.rs.
"""
import http.server
import os
import re
import ssl
import subprocess
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402
import remote  # noqa: E402  the git server and its login
from power import SLOW, check  # noqa: E402


def serve():
    """The git server, its certificate, and the login as files. Its port."""
    remote.sh("""
apk add -q --no-progress git-daemon openssl; git init -q --bare -b main "$GIT/system.git"
cd /tmp; openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout server.key -out server.crt -days 30 -subj /CN=git-server -addext subjectAltName=IP:10.0.2.2 2>/dev/null
printf 'me\\n%s\\n' "$LOGIN" > login; printf 'me\\nwrong\\n' > no-login; printf '%s\\n' "$LOGIN" > needle
""", GIT=remote.GIT, LOGIN=remote.LOGIN)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), remote.Server)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain("/tmp/server.crt", "/tmp/server.key")
    server.socket = tls.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_address[1]


def on_the_medium(q, image, port):
    """What the old machine had, for the first start of the new ones; None if it went wrong."""
    files = {os.environ["PASSPHRASE_FILE"]: "pass", os.environ["LOGIN_PASS_FILE"]: "userpass", "/tmp/server.crt": "server.crt",
             "/tmp/login": "login", "/tmp/no-login": "no-login", "/tmp/needle": "needle"}
    vm = q.Vm(image, net=True, extra=q.GUEST_CHECK)
    user = os.environ["LOGIN_USER"]
    try:
        if not check("the medium starts", vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT) and q.prime(vm)
                     and all(q.push_file(vm, src, f"/tmp/{dst}") for src, dst in files.items()), vm.text()[-2000:]):
            return None
        good = q.guest_check(vm, "rebuild-old", user, 600, more=port)
        good = good and subprocess.run(["/work/out/test/guest-check", "rebuild-repositories", user, "1", remote.GIT], check=False).returncode == 0
        good = good and q.guest_check(vm, "rebuild-new", user, 1800, more=port)
        check("test/guest-check rebuild-old, rebuild-repositories and rebuild-new ran to their end with every check passing", good)
        kept = re.search(r"^KEEP: (.*)$", vm.text(), re.M)
        return kept[1] if good and kept else None
    finally:
        vm.close()


def its_first_start(q, disk, name, old):
    print(f"# the first start of {name}", flush=True)
    m = power.Machine(q, disk, ["-nic", "user,model=virtio-net-pci", *q.GUEST_CHECK])
    try:
        asked = m.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)
        m.vm.send(q.secret_from("PASSPHRASE_FILE") + "\n")
        if check("Done-check: the new machine starts from its own disk", asked and m.vm.wait_for(rf"{name} login:", 60 * SLOW), m.vm.text()[-3000:]) and m.login():
            check("test/guest-check rebuild-start ran to its end with every check passing",
                  q.guest_check(m.vm, "rebuild-start", m.user, 180, m.password, more=f"{name} {old}"))
    finally:
        m.vm.close()


NOTES = "/work/out/test/rebuild-notes.img"


def repeat(q, image):
    """Each step is a start of a machine, and one part of test/guest-check. The notes go with it."""
    user, a, b = os.environ["LOGIN_USER"], "/image/extra-disk.img", "/image/extra-disk2.img"
    notes = ["-drive", f"file={NOTES},format=raw,if=none,id=notes", "-device", "virtio-blk-pci,drive=notes,serial=notes", *q.GUEST_CHECK]
    card = ["-nic", "user,model=virtio-net-pci"]

    def medium(what):
        os.environ["LIVE_FIRST"] = "1"  # the second time a disk beside it can be started too
        vm = q.Vm(image, net=True, extra=notes)
        try:
            return (check("the medium starts", vm.wait_for(r"(?m)^OS-READY", q.BOOT_TIMEOUT) and q.prime(vm)
                          and all(q.push_file(vm, os.environ[src], f"/tmp/{dst}") for src, dst in (("PASSPHRASE_FILE", "pass"), ("LOGIN_PASS_FILE", "userpass"))), vm.text()[-2000:])
                    and q.guest_check(vm, what, user, 900))
        finally:
            vm.close()

    def machine(disk, name, what, net, more=""):
        m = power.Machine(q, disk, [*net, *notes])
        try:
            asked = m.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)
            m.vm.send(q.secret_from("PASSPHRASE_FILE") + "\n")
            return (check(f"{name} starts from its own disk", asked and m.vm.wait_for(rf"{name} login:", 60 * SLOW), m.vm.text()[-3000:])
                    and m.login() and q.guest_check(m.vm, what, user, 400, m.password, more=more))
        finally:
            m.vm.close()

    steps = [("repeat-first", lambda w: medium(w)), ("repeat-change", lambda w: machine(a, "a", w, card)), ("repeat-back", lambda w: machine(a, "a", w, [])),
             ("repeat-again", lambda w: medium(w)), ("repeat-compare b", lambda _: machine(b, "b", "repeat-compare", card, "b")),
             ("repeat-compare c", lambda _: machine(a, "c", "repeat-compare", card, "c"))]
    # Each one needs what the one before has left.
    return all(check(f"test/guest-check {what} ran to its end with every check passing", step(what)) for what, step in steps)


def main(q, image):
    if os.path.exists(NOTES):
        good = repeat(q, image)
        print("rebuild.py: the end", flush=True)
        return 0 if good and not power.fails else 1
    old = on_the_medium(q, image, serve())
    if old:
        its_first_start(q, "/image/extra-disk2.img", "new", old)
        its_first_start(q, "/image/extra-disk.img", "bundled", old)
    print("rebuild.py: the end", flush=True)
    return 0 if old and not power.fails else 1
