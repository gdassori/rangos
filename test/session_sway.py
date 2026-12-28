"""How session-sway (D08.3) starts and ends what is its own. Run by test/session-sway.sh in a
container, as root. The script gets a terminal of its own, as a login gives it one; dbus-daemon
is the real one, and sway and rang are the stand-ins below."""
import os
import pty
import select
import shutil
import signal
import subprocess
import sys
import time

ID = os.environ["PRODUCT_ID"]
SCRIPT = "/usr/libexec/os/session-sway"
HOME, RUN = "/home/u", f"/tmp/run-{os.getpid()}"
LOG = f"{HOME}/.local/state/{ID}/sway.log"
SEEN = "/tmp/seen"
STANDINS = {
    # What the session gives its sway; it stays until it gets a TERM, or a status to end with.
    "sway": f"""#!/bin/sh
echo "a word of sway"
trap 'echo TERM >> {SEEN}/end; exit 0' TERM
grep SigIgn /proc/self/status > {SEEN}/signals
ls -l /proc/self/fd > {SEEN}/fds 2>/dev/null
echo $$ > {SEEN}/pid
env > {SEEN}/new && mv {SEEN}/new {SEEN}/env
while [ ! -s {SEEN}/status ]; do sleep 0.1; done
exit "$(cat {SEEN}/status)"
""",
    "rang": f"""#!/bin/sh
echo "$XDG_CONFIG_HOME: $*" >> {SEEN}/rang
echo "os-light (light), scale 1"
""",
}
fails = 0


def check(desc, cond, why=""):
    global fails
    print(("ok   - " if cond else "FAIL - ") + desc, flush=True)
    if not cond:
        fails += 1
        print("\n".join("  | " + line for line in str(why).split("\n")[-30:]), flush=True)


def read(path):
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            return f.read()
    except OSError:
        return ""


def write(path, text, mode=0o644):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    os.chmod(path, mode)


def running(what):
    """The processes whose command line has these words."""
    found = []
    for pid in filter(str.isdigit, os.listdir("/proc")):
        if what in read(f"/proc/{pid}/cmdline").replace("\0", " ") and int(pid) != os.getpid():
            found.append(int(pid))
    return found


BUS = f"dbus-daemon --session --address=unix:path={RUN}/bus"


def answers():
    """Whether a bus answers at the address of the session."""
    return subprocess.run(["dbus-send", f"--bus=unix:path={RUN}/bus", "--print-reply", "--dest=org.freedesktop.DBus", "/",
                           "org.freedesktop.DBus.GetId"], capture_output=True, check=False, user=1000).returncode == 0


def wait_for(what, seconds=20):
    end = time.time() + seconds
    while not what() and time.time() < end:
        time.sleep(0.05)


def fresh():
    shutil.rmtree(SEEN, ignore_errors=True)
    os.makedirs(SEEN)
    os.chmod(SEEN, 0o777)


class Session:
    def __init__(self):
        self.said, self.code = "", None
        self.pid, self.tty = pty.fork()
        if self.pid == 0:
            # As a login has them: python ignores two, and a container is started now and then
            # with SIGHUP ignored.
            for number in (signal.SIGHUP, signal.SIGPIPE, signal.SIGXFSZ):
                signal.signal(number, signal.SIG_DFL)
            os.setgid(1000)
            os.setuid(1000)
            os.execve(SCRIPT, [SCRIPT], {"HOME": HOME, "SHELL": "/bin/sh", "XDG_RUNTIME_DIR": RUN, "PATH": "/usr/bin:/bin"})

    def up(self):
        """Waits for its sway."""
        end = time.time() + 20
        while not os.path.exists(f"{SEEN}/env") and time.time() < end and self.status(0) is None:
            time.sleep(0.05)
        return os.path.exists(f"{SEEN}/env")

    def status(self, seconds=20):
        """Its exit status (128 + the signal when one killed it), or None while it runs."""
        end = time.time() + seconds
        while self.code is None:
            while select.select([self.tty], [], [], 0)[0]:
                try:
                    self.said += os.read(self.tty, 4096).decode(errors="replace")
                except OSError:
                    break
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid:
                code = os.waitstatus_to_exitcode(status)
                self.code = 128 - code if code < 0 else code
            elif time.time() >= end:
                return None
            else:
                time.sleep(0.05)
        return self.code


def main():
    subprocess.run(["adduser", "-D", "-u", "1000", "u"], check=True)
    for where, name in ((SCRIPT, "session-sway"), ("/etc/xdg/foot/foot.ini", "foot.ini"), ("/etc/xdg/foot/launcher.ini", "launcher.ini")):
        write(where, read(f"/src/cli/data/session/{name}").replace("@PRODUCT_ID@", ID), 0o755)
    for name, text in STANDINS.items():
        write(f"/usr/bin/{name}", text, 0o755)
    os.makedirs(RUN)
    os.chown(RUN, 1000, 1000)

    fresh()
    s = Session()
    env = read(f"{SEEN}/env") if s.up() else ""
    check("sway starts, and the bus it is told answers by then", f"DBUS_SESSION_BUS_ADDRESS=unix:path={RUN}/bus\n" in env and answers(), f"{env}\n{s.said}\n{read(LOG)}")
    ignored = int((read(f"{SEEN}/signals").split() or ["", "0"])[1], 16)
    check("Ctrl-C and Ctrl-Z work in what sway starts: it ignores no signal", ignored == 0, hex(ignored))
    check("rang theme and sway have the same configuration directory, ~/.config",
          f"XDG_CONFIG_HOME={HOME}/.config\n" in env and read(f"{SEEN}/rang").split("\n")[:2] == [f"{HOME}/.config: theme", f"{HOME}/.config: theme os-light"],
          f"{env}\n{read(f'{SEEN}/rang')}")
    check("foot reads the file of the system", "XDG_CONFIG_DIRS" not in env, env)

    before = running(BUS)
    second = Session()
    status = second.status()
    check("a second session of the account is refused, with the reason on its console",
          status == 1 and "a desktop session of this account runs already" in second.said, f"{status}: {second.said}")
    check("and the first one keeps its bus, its sway and its log",
          len(before) == 1 and running(BUS) == before and answers() and s.status(0) is None and "a word of sway" in read(LOG), f"{before} {running(BUS)}")

    write(f"{SEEN}/status", "7")
    status = s.status()
    check("the session ends with the exit status of sway, and says so", status == 7 and "sway ended with status 7" in s.said, f"{status}: {s.said}")
    check("what sway said is in the log and not on the console", "a word of sway" in read(LOG) and "a word of sway" not in s.said, f"{s.said}\n{read(LOG)}")
    check("its bus has ended with it, before the login is over", not running(BUS), running(BUS))

    # Two that start in the same moment: the login shell of each waits for both to be in it, or
    # for the other to be refused.
    fresh()
    write(f"{HOME}/.profile", f"echo \"login $$\"; echo $$ >> {SEEN}/in; while [ ! -e {SEEN}/go ]; do sleep 0.05; done\n")
    first = Session()
    wait_for(lambda: read(f"{SEEN}/in"))
    second = Session()
    wait_for(lambda: read(f"{SEEN}/in").count("\n") > 1 or second.status(0) is not None)
    status = second.code
    write(f"{SEEN}/go", "")
    up = first.up()
    time.sleep(1)
    check("of two sessions that start at once the second is refused, before its login shell starts",
          status == 1 and "a desktop session of this account runs already" in second.said, f"{status}: {second.said}\n{read(f'{SEEN}/in')}")
    check("and the first one runs whole: one bus, which answers, one sway, and its log from the start",
          up and len(running(BUS)) == 1 and answers() and len(running("/usr/bin/sway")) == 1 and read(LOG).startswith(f"login {read(f'{SEEN}/in').split()[0]}\n"),
          f"{running(BUS)} {running('/usr/bin/sway')}\n{read(LOG)}")
    write(f"{SEEN}/status", "0")
    first.status()
    if status is None:
        second.status()
    for pid in running(BUS):
        os.kill(pid, signal.SIGTERM)

    # What outlives a session: a program that .profile left in the background.
    fresh()
    write(f"{HOME}/.profile", "setsid sleep 7201 &\n")
    s = Session()
    up = s.up()
    fds = read(f"{SEEN}/fds")
    write(f"{SEEN}/status", "0")
    status = s.status()
    os.remove(f"{HOME}/.profile")
    check("sway does not get the lock of the session", up and "session-sway.lock" not in fds, fds)
    left = len(running("sleep 7201"))
    fresh()
    s = Session()
    check("a program that .profile started outlives the session, and the next login starts all the same",
          status == 0 and left == 1 and s.up() and answers(), f"{status} {left}\n{s.said}\n{read(LOG)}")

    # What the bus starts for a service has the file descriptors of its own only.
    service = f"{HOME}/.local/share/dbus-1/services/test.Fds.service"
    write("/usr/bin/service", f"#!/bin/sh\nls -l /proc/self/fd > {SEEN}/new && mv {SEEN}/new {SEEN}/service\n", 0o755)
    write(service, "[D-BUS Service]\nName=test.Fds\nExec=/usr/bin/service\n")
    ask = ["dbus-send", f"--bus=unix:path={RUN}/bus", "--print-reply", "--dest=org.freedesktop.DBus", "/", "org.freedesktop.DBus"]
    subprocess.run(ask[:-1] + [ask[-1] + ".ReloadConfig"], capture_output=True, check=False, user=1000)
    subprocess.run(ask[:-1] + [ask[-1] + ".StartServiceByName", "string:test.Fds", "uint32:0"], capture_output=True, check=False, user=1000)
    wait_for(lambda: os.path.exists(f"{SEEN}/service"))
    fds = read(f"{SEEN}/service")
    # Only the account itself may look into its processes here.
    locked = [subprocess.run(["readlink", f"/proc/{pid}/fd/9"], capture_output=True, text=True, check=False, user=1000, group=1000).stdout.strip()
              for pid in running(BUS)]
    check("the bus has the lock of the session, and a service that it starts does not",
          locked == [f"{RUN}/session-sway.lock"] and fds and "session-sway.lock" not in fds, f"{locked}\n{fds}")
    os.remove(service)

    # A KILL of the script leaves its sway and its bus: no session starts beside them.
    os.kill(s.pid, signal.SIGKILL)
    s.status()
    second = Session()
    status = second.status()
    check("after a KILL of the script its bus runs on, and a login is refused", status == 1 and len(running(BUS)) == 1 and "runs already" in second.said, f"{status}: {second.said}")
    for pid in running("/usr/bin/sway") + running(BUS) + running("sleep 7201"):
        os.kill(pid, signal.SIGTERM)
    wait_for(lambda: not running(BUS) and not running("/usr/bin/sway"))

    # The same KILL before the bus listens: there is nothing at the address, and the lock says it.
    os.rename("/usr/bin/dbus-daemon", "/usr/bin/dbus-daemon.real")
    fresh()
    write("/usr/bin/dbus-daemon", f"#!/bin/sh\ntouch {SEEN}/held\nwhile [ ! -e {SEEN}/go ]; do sleep 0.05 9>&-; done\nexec /usr/bin/dbus-daemon.real \"$@\"\n", 0o755)
    s = Session()
    wait_for(lambda: os.path.exists(f"{SEEN}/held"))
    os.kill(s.pid, signal.SIGKILL)
    s.status()
    left = len(running(BUS))
    os.rename("/usr/bin/dbus-daemon.real", "/usr/bin/dbus-daemon")
    second = Session()
    wait_for(lambda: second.status(0) is not None or os.path.exists(f"{SEEN}/env"))
    check("after a KILL of the script before its bus listens a login is refused",
          left == 1 and second.code == 1 and "runs already" in second.said, f"{left} {second.code}: {second.said}")
    if second.code is None:
        os.kill(second.pid, signal.SIGTERM)
    for pid in running(BUS):
        os.kill(pid, signal.SIGTERM)
    wait_for(lambda: not running(BUS) and second.status(0) is not None)
    fresh()
    s = Session()
    check("and when that bus has ended, a session starts", s.up() and answers(), f"{s.said}\n{read(LOG)}")
    write(f"{SEEN}/status", "0")
    s.status()

    # Another bus of the account, at an address of its own.
    other = subprocess.Popen(["dbus-daemon", "--session", f"--address=unix:path={RUN}/other", "--nofork", "--nopidfile"], user=1000, group=1000)
    for sig, name in ((signal.SIGTERM, "TERM"), (signal.SIGHUP, "HUP")):
        fresh()
        s = Session()
        up = s.up()
        os.kill(s.pid, sig)
        status = s.status()
        check(f"{name} to the script ends its sway and its bus, and waits for both",
              up and status == 128 + sig and read(f"{SEEN}/end") == "TERM\n" and not running("/usr/bin/sway") and not running(BUS),
              f"{status}: {s.said}\n{running('/usr/bin/sway')} {running(BUS)}\n{read(LOG)}")
    check("a bus that is not its own runs on", other.poll() is None)
    other.terminate()
    other.wait()

    # The directory of the login persists, with a socket nobody listens on.
    stale = subprocess.Popen(["dbus-daemon", "--session", f"--address=unix:path={RUN}/bus", "--nofork", "--nopidfile", "--print-address"],
                             user=1000, group=1000, stdout=subprocess.PIPE)
    stale.stdout.readline()
    stale.kill()
    stale.wait()
    left = os.path.exists(f"{RUN}/bus") and not answers()
    fresh()
    settings = f"{HOME}/my settings"
    write(f"{HOME}/.profile", f"export XDG_CONFIG_HOME='{settings}'\n")
    s = Session()
    env = read(f"{SEEN}/env") if s.up() else ""
    check("a login after it finds a socket that nobody listens on, and starts all the same", left and answers(), f"{left}\n{s.said}\n{read(LOG)}")
    check("a configuration directory that the login shell sets is the one of rang theme and of sway",
          f"XDG_CONFIG_HOME={settings}\n" in env and read(f"{SEEN}/rang").split("\n")[:2] == [f"{settings}: theme", f"{settings}: theme os-light"],
          f"{env}\n{read(f'{SEEN}/rang')}")
    dirs = [line.split("=", 1)[1].split(":") for line in env.split("\n") if line.startswith("XDG_CONFIG_DIRS=")]
    foot = read(dirs[0][0] + "/foot/foot.ini") if dirs else ""
    check("and foot gets a file that includes the colours from there, with the rest of the system's own",
          dirs and dirs[0][1:] == ["/etc/xdg"] and [line for line in foot.split("\n") if line and line[0] != "#"]
          == [f"include={settings}/{ID}/theme/foot.ini", "pad=10x8"], f"{dirs}\n{foot}")
    launcher = read(dirs[0][0] + "/foot/launcher.ini") if dirs else ""
    check("and so does the launcher's window", f"\ninclude={settings}/{ID}/theme/launcher.ini\n" in "\n" + launcher and "~/.config" not in launcher, launcher)
    write(f"{SEEN}/status", "0")
    status = s.status()
    check("a session that ends well says nothing on the console", status == 0 and not s.said.strip(), f"{status}: {s.said}")
    os.remove(f"{HOME}/.profile")

    # A bus that does not come up: one that ends at once, and one that never says that it listens.
    os.rename("/usr/bin/dbus-daemon", "/usr/bin/dbus-daemon.real")
    for what, text in (("ends at once", "#!/bin/sh\necho 'no bus today' >&2\nexit 1\n"), ("never listens", "#!/bin/sh\nexec sleep 3600\n"), ("is not there", None)):
        fresh()
        if text:
            write("/usr/bin/dbus-daemon", text, 0o755)
        else:
            os.remove("/usr/bin/dbus-daemon")
        start = time.time()
        s = Session()
        status = s.status(30)
        check(f"a bus that {what}: no sway, and a line on the console that says why ({time.time() - start:.0f} s)",
              status == 1 and "the bus of the session did not start" in s.said and not os.path.exists(f"{SEEN}/env") and not running("sleep 3600"),
              f"{status}: {s.said}\n{read(LOG)}")
    os.rename("/usr/bin/dbus-daemon.real", "/usr/bin/dbus-daemon")
    print("session-sway.sh: " + ("FAILURES above" if fails else "all checks passed"), flush=True)
    return 1 if fails else 0


if __name__ == "__main__":
    sys.exit(main())
