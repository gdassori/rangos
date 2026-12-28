#!/usr/bin/env python3
"""Tests of how a test sends a command and a file to a guest (F123): run_capture and push_file of
test/qemu.py, over a line that damages what is sent. In the place of the machine there is a
shell on a terminal of this one: `sh`, which the live medium has on its serial line, and
`bash`, which an installed system has there. Needs no VM and no image; runs in a minute.

Usage: test/guest-command-test.py [every]
  <every>: damage every so many-th character of what is sent (default 61; 1 takes more than an hour)

  1. A line that loses, doubles or changes one character, wherever it is: the command runs once,
     as it was written, with its output and its exit status; a file arrives as it is.
  2. A line that damages every attempt: the command is not run at all, and the reason is said.
     So is a file, an empty one too. A guest that gets nothing at all costs no more than the
     time the command has; the client of `qemu.py serve` waits longer than that, and says it if
     there is no answer.
  3. A command longer than one line of a terminal; the prompts of a command are answered.
Prints one `ok`/`FAIL` line per check; exits 1 if any failed.
"""
import contextlib
import io
import os
import pty
import signal
import socket
import sys
import tempfile
import threading
import time
import types

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import qemu  # noqa: E402

fails = 0
TIMEOUT = 6.0  # for a command, its delivery included


def check(desc, cond, detail=""):
    global fails
    if cond:
        print(f"ok   - {desc}", flush=True)
    else:
        print(f"FAIL - {desc}" + (f": {detail}" if detail else ""), flush=True)
        fails += 1


KINDS = {
    "lost": lambda c: "",
    "doubled": lambda c: c + c,
    "changed": lambda c: "A" if c != "A" else "B",
    "changed to a quote": lambda c: "'",
}


class Shell(qemu.Vm):
    """A shell on a terminal, behind a line that damages what is sent."""

    def __init__(self, shell, home):
        pid, fd = pty.fork()
        if pid == 0:
            os.chdir(home)
            os.execvpe(shell[0], shell, {"PATH": os.environ["PATH"], "HOME": home, "PS1": "$ ", "TERM": "vt100"})
        self.pid, self.fd = pid, fd
        self.buf, self.log, self.lock = b"", None, threading.Lock()
        self.p = types.SimpleNamespace(poll=lambda: None)
        self.calm()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        with contextlib.suppress(OSError):  # the shell has ended
            while b := os.read(self.fd, 65536):
                with self.lock:
                    self.buf += b

    def calm(self):
        self.sent, self.change, self.places = 0, None, ()

    def damage(self, kind, places):
        """From now on: the characters with these numbers arrive as KINDS[kind] says."""
        self.sent, self.change, self.places = 0, KINDS[kind], places

    def send(self, s):
        arrives = "".join(self.change(c) if self.sent + i in self.places else c for i, c in enumerate(s)) if self.change else s
        self.sent += len(s)
        data = arrives.encode()
        while data:
            data = data[os.write(self.fd, data):]

    def close(self):
        os.kill(self.pid, signal.SIGKILL)
        os.waitpid(self.pid, 0)
        os.close(self.fd)


class Always:
    """The numbers of every so many-th character, without an end."""

    def __init__(self, step):
        self.step = step

    def __contains__(self, n):
        return n % self.step == self.step - 1


def capture(vm, *args, **how):
    """run_capture: (output, exit status, what it said on stderr)"""
    said = io.StringIO()
    with contextlib.redirect_stderr(said):
        out, rc = qemu.run_capture(vm, *args, timeout=TIMEOUT, **how)
    return out, rc, said.getvalue()


def test_damage(vm, name, home, every):
    ran = os.path.join(home, "ran")
    command = f"echo once >> {ran}\necho \"it's $((40 + 2)) of $#\"\necho err >&2\nexit 7"
    want = "it's 42 of 0\nerr\n", 7

    def runs():
        with contextlib.suppress(OSError), open(ran, encoding="utf-8") as f:
            return f.read()
        return ""

    def once():
        with contextlib.suppress(OSError):
            os.remove(ran)
        return capture(vm, command)

    vm.damage("lost", ())
    out, rc, said = once()
    length = vm.sent
    check(f"{name}: a command over a good line: its output, its exit status, no word of trouble",
          (out, rc) == want and runs() == "once\n" and not said, repr((out, rc, said)))
    left = [f for f in os.listdir(home) if f != "ran" and not f.startswith(".")]
    check(f"{name}: nothing of it is left in the guest", not left, str(left))
    for first, kind in enumerate(KINDS):  # not at the same places
        wrong = []
        for place in range(first, length, every):
            vm.damage(kind, (place,))
            out, rc, said = once()
            if (out, rc) != want or runs() != "once\n":
                wrong.append((place, out, rc, runs()))
                vm.calm()
                vm.send("\x03")
                qemu.prime(vm)
        check(f"{name}: one character {kind}, at {len(range(first, length, every))} places of {length}: the command runs once, as it was written",
              not wrong, f"wrong at {len(wrong)} places, the first: {wrong[:1]}")
    vm.damage("lost", Always(50))
    out, rc, said = once()
    check(f"{name}: a line that loses characters all the time: the command is not run, and that is said",
          (out, rc, runs()) == (None, None, "") and "it was not run" in said, repr((out, rc, runs(), said)))
    vm.damage("lost", Always(1))
    start = time.time()
    out, rc, said = once()
    took = time.time() - start
    check(f"{name}: a guest that gets nothing: the command is not run, and its time is not overdrawn",
          (out, rc) == (None, None) and "it was not run" in said and took < TIMEOUT + 1, f"{took:.1f} s, {said}")
    vm.calm()
    vm.send("\x03")
    out, rc, said = once()
    check(f"{name}: the next command runs", (out, rc) == want and runs() == "once\n", repr((out, rc, said)))


def test_long(vm, name):
    text = "".join(f"line {i} of a long command\n" for i in range(800))
    vm.damage("lost", (9000,))
    out, rc, _ = capture(vm, f"cat <<'EOF'\n{text}EOF")
    vm.calm()
    check(f"{name}: a command of {len(text)} characters that loses one: whole in the second attempt", (out, rc) == (text, 0), f"{rc} {(out or '')[:200]}")


def test_prompts(vm, name):
    ask = r"""
printf 'doas (user@machine) password: '; read -r a; [ "$a" = 'a secret' ] && echo right
printf 'Go on? [y/N] '; read -r b; echo "[$b]"; exit 3"""
    vm.damage("changed", (30,))
    out, rc, _ = capture(vm, ask, doas_secret="a secret", confirm=r"\[y/N\] ")
    vm.calm()
    check(f"{name}: the prompts of a command are answered, once each", rc == 3 and "right" in (out or "") and "[y]" in out, repr((out, rc)))


def test_file(vm, name, home, every):
    src, dst = os.path.join(home, "secret"), os.path.join(home, "arrived")
    data = b"made-up words of a test \xf0\x9f\n" * 5
    with open(src, "wb") as f:
        f.write(data)
    vm.damage("lost", ())
    qemu.push_file(vm, src, dst)
    wrong, length = [], vm.sent
    for first, kind in enumerate(KINDS):  # not at the same places
        for place in range(first, length, every):
            with contextlib.suppress(OSError):
                os.remove(dst)
            vm.damage(kind, (place,))
            with contextlib.redirect_stderr(io.StringIO()):
                good = qemu.push_file(vm, src, dst)
            got = b""
            with contextlib.suppress(OSError), open(dst, "rb") as f:
                got = f.read()
            if not good or got != data or os.stat(dst).st_mode & 0o777 != 0o600:
                wrong.append((kind, place, good, got[:60]))
                vm.calm()
                vm.send("\x03")
                qemu.prime(vm)
    vm.calm()
    check(f"{name}: a file whose line is damaged arrives as it is, readable by its owner alone", not wrong, f"wrong {len(wrong)} times, the first: {wrong[:1]}")
    check(f"{name}: its content is not on the serial line", "made-up" not in vm.text() and "bWFkZS11c" not in vm.text())


def test_empty_file(vm, name, home):
    src, dst = os.path.join(home, "empty"), os.path.join(home, "arrived")
    open(src, "w").close()
    with open(dst, "w", encoding="utf-8") as f:
        f.write("what was there\n")
    said = io.StringIO()
    with contextlib.redirect_stderr(said):
        good = qemu.push_file(vm, src, dst)
    check(f"{name}: an empty file arrives, at the first attempt", good and os.path.getsize(dst) == 0 and not said.getvalue(), said.getvalue())


def test_client(vm, name, home):
    """The two halves of `serve`: a command on a socket, and the answer."""
    path = os.path.join(home, "socket")
    server = socket.socket(socket.AF_UNIX)
    server.bind(path)
    server.listen(1)

    def ask(cmd, serve=True):
        """(exit status, stdout and stderr of the client); an exception is the caller's."""
        if serve:
            threading.Thread(target=lambda: qemu._handle(vm, server.accept()[0], threading.Lock()), daemon=True).start()
        said = io.StringIO()
        with contextlib.redirect_stderr(said), contextlib.redirect_stdout(said):
            try:
                return qemu.client(path, cmd), said.getvalue()
            except OSError as e:
                return None, f"{type(e).__name__}: {e}"

    limit = qemu.CMD_TIMEOUT
    # The end of the first attempt is lost: nothing says so but the silence.
    vm.damage("lost", ())
    capture(vm, "sleep 2; echo done; exit 4")
    whole = vm.sent - len(f". {qemu.CMD}.sh\n")
    vm.damage("lost", (whole - 1,))
    rc, said = ask("sleep 2; echo done; exit 4")
    check(f"{name}, by a client: delivered at the second attempt, then long: its answer", rc == 4 and said.endswith("done\n") and "attempt 1" in said, repr((rc, said)))
    vm.damage("lost", Always(50))
    rc, said = ask("echo done")
    check(f"{name}, by a client: a command that does not arrive is a failure, and says so", rc == 1 and "did not reach the guest" in said, repr((rc, said)))
    vm.calm()
    qemu.CMD_TIMEOUT = -9.0  # the client adds 10
    rc, said = ask("echo done", serve=False)
    qemu.CMD_TIMEOUT = limit
    check(f"{name}, by a client: a server that does not answer in time is a failure, and no traceback", rc == 1 and "FAIL: no answer from" in said, repr((rc, said)))
    server.close()


def main():
    if len(sys.argv) > 2 or not all(a.isdigit() and int(a) for a in sys.argv[1:]):
        print(f"usage: {sys.argv[0]} [every]", file=sys.stderr)
        return 2
    every = int(sys.argv[1]) if len(sys.argv) > 1 else 61
    qemu.ANSWER = 1.0
    qemu.CMD_TIMEOUT = TIMEOUT
    qemu.run_capture.__defaults__ = (TIMEOUT, *qemu.run_capture.__defaults__[1:])
    for name, shell in (("sh", ["sh", "-i"]), ("bash", ["bash", "--norc", "--noprofile", "-i"])):
        with tempfile.TemporaryDirectory(prefix="guest-command-test") as home:
            qemu.CMD = os.path.join(home, "cmd")
            vm = Shell(shell, home)
            try:
                if not qemu.prime(vm):
                    check(f"{name}: a shell on a terminal", False, vm.text()[-300:])
                    continue
                test_damage(vm, name, home, every)
                test_long(vm, name)
                test_prompts(vm, name)
                test_file(vm, name, home, every)
                test_empty_file(vm, name, home)
                test_client(vm, name, home)
            finally:
                vm.close()
    print(f"guest-command-test: {fails} failure(s)" if fails else "guest-command-test: all checks passed")
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
