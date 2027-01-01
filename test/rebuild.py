"""T11.19 (D11.10): a machine installed from the /etc repository of another one. Run by
test/rebuild.sh in the QEMU container (test/qemu.py drive /image/<medium> /work/test/rebuild.py).

One start of the live medium with two blank disks. The first disk is the old machine: installed,
then changed inside its own root, as `ao` and an editor do. Its repository goes out as the bundle
root makes there, and by a push to the git server here (the one of test/remote.py), which wants a
login; beside it are some made of it that must be refused. The second disk is installed from the
server; then the first one is made blank again and installed from the bundle, for which the old machine
is not needed any more. Both are started.
"""
import os
import re
import ssl
import http.server
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402
import remote  # noqa: E402  the git server and its login
from power import SLOW, check  # noqa: E402

GIT = remote.GIT
NEEDLE = remote.LOGIN
OLD, NEW = "/dev/vda", "/dev/vdb"  # on the medium: the extra disks come first (test/qemu.py)
LIMIT = int(400 * SLOW)


def field(out, name):
    return power.field(out, name) or ""


def serve():
    remote.sh("""
apk add -q --no-progress git-daemon openssl; git init -q --bare -b main "$GIT/system.git"
cd /tmp; openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout server.key -out server.crt -days 30 -subj /CN=git-server -addext subjectAltName=IP:10.0.2.2 2>/dev/null
printf 'me\\n%s\\n' "$LOGIN" > login; printf 'me\\nwrong\\n' > no-login; printf '%s\\n' "$LOGIN" > needle
""", GIT=GIT, LOGIN=NEEDLE)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), remote.Server)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain("/tmp/server.crt", "/tmp/server.key")
    server.socket = tls.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server.server_address[1]


def repositories():
    """The repository behind the login, and those that must be refused."""
    remote.sh(r"""
cd "$GIT"; export GIT_AUTHOR_NAME=x GIT_AUTHOR_EMAIL=x GIT_COMMITTER_NAME=x GIT_COMMITTER_EMAIL=x
# new <name>: a copy; put <mode> <path>: stdin is that file or link; made: a commit of it.
new() { cp -R system.git "open-$1.git"; export GIT_DIR="$GIT/open-$1.git" GIT_INDEX_FILE=/tmp/index; rm -f /tmp/index; git read-tree main; }
put() { git update-index --add --cacheinfo "$1,$(git hash-object -w --stdin),$2"; }
made() { git update-ref refs/heads/main "$(git commit-tree -p main -m made "$(git write-tree)")"; }
new kinds; git update-index --add --cacheinfo "160000,$(git rev-parse main),mod"; printf /tmp/x | put 120000 hostname; printf /etc/x | put 120000 periodic; made
new secret; echo 'root:x:1::::::' | put 100644 shadow; made; git read-tree main~1; made
new key; echo other | put 100644 apk/keys/other.rsa.pub; made
new gone; git show main:apk/world.lock | sed 's/^jq=[^ ]*/jq=0.1-r0/' > /tmp/lock; put 100644 apk/world.lock < /tmp/lock; made
new nozones; for f in world world.lock; do git show main:apk/$f | sed '/^tzdata/d; /^# world:/s/ tzdata\( \|$\)/\1/' > /tmp/lock; put 100644 apk/$f < /tmp/lock; done; made
""", GIT=GIT)


SH = r"""
@PRIVATE@
. /etc/os-release
open() {
	cryptsetup luksOpen --key-file /tmp/pass "$1"2 test && mkdir -p /tmp/m && mount /dev/mapper/test /tmp/m && mount "$1"1 /tmp/m/boot/efi &&
		mount --bind /dev /tmp/m/dev && mount -t proc proc /tmp/m/proc; echo "OPEN: $?"
}
shut() { sync; umount /tmp/m/proc /tmp/m/dev /tmp/m/boot/efi /tmp/m && cryptsetup luksClose test; echo "SHUT: $?"; }
# Every file and link of /etc: what is in it, mode, owner, name.
list() {
	(cd /tmp/m/etc && find . -path ./.git -prune -o -type f -print | while read -r f; do echo "$(sha256sum < "$f" | cut -c1-20) $(stat -c '%a %u:%g' "$f") $f"; done
	find . -path ./.git -prune -o -type l -print | while read -r f; do echo "$(readlink "$f") - - $f"; done) | sort -k4
}
# The opened disk beside the old machine: the files of /etc that differ, and the lock.
compare() {
	list > /tmp/new.list; diff /tmp/old.list /tmp/new.list | grep '^[-+][^-+]' | awk '{ print substr($1, 1, 1) $4 }' | sort | xargs echo "DIFF:"
	cmp /tmp/old.lock /tmp/m/etc/apk/world.lock; echo "LOCK: $?"
}
answers() { printf '%s\n' "disk = \"$1\"" "confirm_name = \"${1#/dev/}\"" 'passphrase_file = "/tmp/pass"' "hostname = \"$2\"" 'user_password_file = "/tmp/userpass"' 'serial_console = "yes"'; }
"""


class Medium:
    def __init__(self, q, image):
        self.q = q
        self.vm = q.Vm(image, net=True)
        self.passphrase = q.secret_from("PASSPHRASE_FILE")

    def run(self, script, timeout=LIMIT, confirm=""):
        with open("/work/test/private-install.sh", encoding="utf-8") as f:
            script = SH.replace("@PRIVATE@", f.read()) + script
        out, _ = self.q.run_capture(self.vm, script, timeout=timeout, confirm=confirm)
        return out if out is not None else "(no answer in time)\n" + self.vm.text()[-3000:]


def prepare(m, port):
    """What a person brings to the medium: the passwords, the login, the certificate of the server."""
    files = {os.environ["PASSPHRASE_FILE"]: "pass", os.environ["LOGIN_PASS_FILE"]: "userpass", "/tmp/server.crt": "server.crt",
             "/tmp/login": "login", "/tmp/no-login": "no-login", "/tmp/needle": "needle"}
    if not m.vm.wait_for(r"(?m)^OS-READY", m.q.BOOT_TIMEOUT) or not m.q.prime(m.vm) or not all(m.q.push_file(m.vm, src, f"/tmp/{dst}") for src, dst in files.items()):
        return check("the medium starts", False, m.vm.text()[-2000:])
    out = m.run(m.q.NET_WAIT + "; cat /tmp/server.crt >> /etc/ssl/certs/ca-certificates.crt; echo \"DISKS: $(blockdev --getsize64 /dev/vda) $(blockdev --getsize64 /dev/vdb)\"")
    return check("the medium starts, with two disks", field(out, "DISKS") == " ".join([str(1536 << 20)] * 2), out)


def the_old_one(m, port):
    out = m.run(f"""
{{ answers {OLD} old; echo 'user = "{os.environ["LOGIN_USER"]}"'; }} > /tmp/old.toml
private_install installer run --answers /tmp/old.toml > /tmp/o 2>&1; echo "INSTALLED: $?"; tail -n 5 /tmp/o
""")
    if not check("the old machine is installed", field(out, "INSTALLED") == "0", out):
        return ""
    # `age` is of the installer's own packages, and this machine does without it.
    out = m.run(rf"""
open {OLD}
in_old() {{ chroot /tmp/m "$@"; }}
g() {{ in_old git -C /etc "$@"; }}
cp /etc/resolv.conf /tmp/m/etc/resolv.conf
in_old /usr/libexec/os/ao-priv add jq openssh-server 2>&1 | tail -n 2; in_old /usr/libexec/os/ao-priv rm age 2>&1 | tail -n 2
in_old ssh-keygen -A >/dev/null; in_old dbus-uuidgen --ensure=/etc/machine-id
ln -s /etc/init.d/sshd /tmp/m/etc/runlevels/default/sshd
echo 'permit nopass :wheel as root cmd /usr/bin/uptime' > /tmp/m/etc/doas.d/30-uptime.conf
in_old adduser -D -s /bin/sh visitor
echo 'motd ident' > /tmp/m/etc/.gitattributes  # by this git would write a name of its own for $Id$
echo 'changed $Id$' > /tmp/m/etc/motd; (umask 077; echo mine > /tmp/m/etc/app.conf); rm /tmp/m/etc/securetty; echo "RM: $?"
g add -A && g commit -q -m "changed by hand"; echo "COMMIT: $(g rev-parse HEAD)"; echo "COUNT: $(g rev-list --count HEAD)"
in_old /usr/libexec/os/ao-priv etc-bundle > /tmp/etc.bundle; echo "BUNDLE: $?"
(umask 077; echo "username=me"; echo "password=$(cat /tmp/needle)") > /tmp/m/tmp/login; cp /tmp/server.crt /tmp/m/tmp/server.crt
g -c http.sslCAInfo=/tmp/server.crt -c 'credential.helper=!f() {{ cat /tmp/login; }}; f' push -q https://10.0.2.2:{port}/system.git HEAD:refs/heads/main; echo "SENT: $?"; rm /tmp/m/tmp/login /tmp/m/tmp/server.crt
rm /tmp/m/etc/resolv.conf; list > /tmp/old.list; cp /tmp/m/etc/apk/world.lock /tmp/old.lock; echo "LOCK: $(sha256sum < /tmp/old.lock | cut -d' ' -f1) $(grep -c '^jq=' /tmp/old.lock) $(grep -c '^age=' /tmp/old.lock)"
echo "OWN: $(cat /tmp/m/etc/fstab /tmp/m/etc/machine-id /tmp/m/etc/ssh/ssh_host_ed25519_key.pub | tr '\n\t' '  ')"
echo "HOME: $(stat -c '%a %u:%g' /tmp/m/home/{os.environ["LOGIN_USER"]})"
shut
""")
    check("and changed: packages added and taken away, files changed, added and removed, a second account, a service, a rule for doas",
          all(field(out, k) == "0" for k in ("OPEN", "RM", "BUNDLE", "SENT", "SHUT")) and field(out, "LOCK").endswith(" 1 0"), out)
    return out


def refused(m, port, commit):
    url = f"https://10.0.2.2:{port}"
    script = rf"""
answers {NEW} new > /tmp/new.toml
try() {{ as=$1; shift; installer run --answers /tmp/new.toml "$@" </dev/null > /tmp/o 2>&1; echo "RC $as: $?"; sed "s/^/$as| /" /tmp/o; }}
try bundle --from /tmp/etc.bundle
try other --from /tmp/etc.bundle --from-commit {"0" * 40}
for n in kinds secret key gone; do try $n --from {url}/open-$n.git; done
try newest --from {url}/open-gone.git --from-packages newest
try nozones --from {url}/open-nozones.git --timezone Europe/Rome
try wrong --from {url}/system.git --from-login-file /tmp/no-login
try desktop --from /tmp/etc.bundle --desktop yes
try inside --from https://me:not-shown@10.0.2.2/system.git
cmp {NEW} /dev/zero 2>&1 | sed 's/^/CMP: /'; ls /tmp | sed 's/^/TMP: /'
"""
    out = m.run(script, 3 * LIMIT)
    said, rc = remote.said, remote.rc
    print("\n".join("  | " + line for line in said(out, "bundle").split("\n")))
    look = said(out, "bundle")
    check("a bundle without a yes: nothing is installed, and the id is there to say yes with", rc(out, "bundle") == "1" and f'from_commit = "{commit}"' in look and "refusing before touching the disk" in look, out)
    new = look.partition("  NEW there:")[2].partition("  NOT compared:")
    check("the review names what decides who is root and is not in a fresh installation, and nothing else",
          sorted(line.strip() for line in new[0].split("\n") if line.strip()) == ["a rule in doas.d/30-uptime.conf: permit nopass :wheel as root cmd /usr/bin/uptime", "a second account that can log in: visitor (it gets no password here)", "a service that starts: default/sshd"], look)
    check("and says what it does not look at", "IN scripts and settings" in new[2] and "as in a fresh installation" not in look, look)
    names = re.sub(r" \(\d+\)", "", look.partition("(without the desktop) does not have: ")[2].partition("\n")[0])
    check("and names every file that a fresh installation does not have, and no other (its files are in cli/data/fresh/files)",
          names == ".gitattributes app.conf conf.d/sshd doas.d/30-uptime.conf init.d/sshd runlevels/default/sshd -> /etc/init.d/sshd ssh/", look)
    check("and the files that changed since the first commit", all(f" {f}" in look.partition("changed since its first commit")[2] for f in ("app.conf", "motd", "securetty", "apk/world.lock")), look)
    check("another commit than the one that was looked at is refused", rc(out, "other") == "1" and f"is {commit}, not the 0000" in said(out, "other"), out)
    check("a submodule and links where the installation writes or the review looks are refused, by name", rc(out, "kinds") == "1" and "periodic is a link" in said(out, "kinds") and "mod is a repository of its own" in said(out, "kinds") and "hostname is a link" in said(out, "kinds"), out)
    check("Done-check: a repository with a secret in an old commit is refused, by name", rc(out, "secret") == "1" and "shadow: " in said(out, "secret"), out)
    check("a key only the repository brings is refused until the person allows it", rc(out, "key") == "1" and "other.rsa.pub, NOT a key of this medium" in said(out, "key") and "from_keys" in said(out, "key"), out)
    check("a version that is gone from the mirror is named, and nothing is installed", rc(out, "gone") == "1" and "gone: jq-0.1-r0" in said(out, "gone") and "from_packages" in said(out, "gone"), out)
    check("with the newest versions instead it says that it is not the same world.lock", rc(out, "newest") == "1" and "this will NOT be the world.lock" in said(out, "newest") and "from_commit = " in said(out, "newest"), out)
    check("a time zone for a repository without the package of them: it is added, and that is said before the question",
          rc(out, "nozones") == "1" and re.search(r"the other one did not have:.* tzdata( |$)", said(out, "nozones"), re.M) and "from_commit = " in said(out, "nozones"), out)
    check("a wrong login is refused by the server, and git asks nothing", rc(out, "wrong") == "1" and "Authentication failed" in said(out, "wrong"), out)
    check("the answer desktop is refused beside a repository, which says it itself", rc(out, "desktop") == "1" and "desktop does not go with --from" in said(out, "desktop"), out)
    check("an address with a login in it is refused and not repeated", rc(out, "inside") == "1" and "not-shown" not in out and "login in it" in said(out, "inside"), out)
    check("after all of that nothing is written on the disk", "EOF on" in field(out, "CMP") and NEW in field(out, "CMP"), out)
    check("and nothing is left in memory", "TMP: tmp." not in out, out)

    # At the terminal: git asks for the login, the installer for a yes. "y" is none.
    pos = len(m.vm.text())

    def person():
        for asks, answer in ((r"Username for ", "me"), (r"Password for ", NEEDLE)):
            if m.vm.wait_for(asks, LIMIT, pos):
                m.vm.send(answer + "\n")
    threading.Thread(target=person, daemon=True).start()
    out = m.run(f"installer run --answers /tmp/new.toml --from {url}/system.git; echo \"RC: $?\"; cmp {NEW} /dev/zero 2>&1 | sed 's/^/CMP: /'", confirm=r"Type yes: ")
    check("at the terminal git asks for the login, and only a yes erases the disk", field(out, "RC") == "1" and f"its last commit: {commit}" in out and "that was no yes" in out and "EOF on" in field(out, "CMP"), out)


def the_same(out, said, more=()):
    """What `compare` found on a new machine, and what the installer said of it; `more`: what else differs."""
    check("Done-check: the same world.lock, and the installer says so", field(out, "LOCK") == "0" and "world.lock: the same as in the repository" in said, out)
    product = re.search(r"(\w+)/secrets/db.key", field(out, "DIFF"))
    product = product.group(1) if product else "?"
    here = {"fstab", "hostname", "kernel/cmdline", "shadow", *(f"{product}/secrets/{role}.{part}" for role in ("PK", "KEK", "db") for part in ("key", "crt"))}
    want = {f"{sign}./{f}" for f in here | {"app.conf"} for sign in "+-"} | set(more)
    # The machine id, the SSH host keys (made at its first start) and the backups of the account tools (X22).
    differ = {d for d in field(out, "DIFF").split() if not re.fullmatch(r"[+-]\./(machine-id|shadow-|ssh/ssh_host_\w+_key(\.pub)?)", d)}
    check("Done-check: the same /etc, file by file with modes and owners, but for what is this machine's own", differ == want, f"more: {differ - want}, missing: {want - differ}\n{out}")


def the_new_one(m, port, commit, old):
    out = m.run(rf"""
leaks() {{ cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr -c 'a-f0-9' '\n' | grep -cF -f /tmp/needle; }}
sh -c 'sleep 5; :' "$(cat /tmp/needle)" & sleep 1; echo "SEES: $(leaks)"; wait
(while [ ! -e /tmp/stop ]; do leaks; sleep 0.2; done > /tmp/leaks) &
private_install installer run --answers /tmp/new.toml --from https://10.0.2.2:{port}/system.git --from-commit {commit} --from-login-file /tmp/login </dev/null > /tmp/o 2>&1; echo "INSTALLED: $?"
: > /tmp/stop; wait; echo "LEAKS: $(sort -u /tmp/leaks | xargs) in $(wc -l < /tmp/leaks)"
sed 's/^/new| /' /tmp/o; echo "LOG: $(grep -cF -f /tmp/needle /tmp/o)"
open {NEW}
compare; grep ' ./app.conf$' /tmp/new.list | sed 's/^/APP: /'; echo "HOME: $(stat -c '%a %u:%g' /tmp/m/home/{os.environ["LOGIN_USER"]})"
echo "SHADOW: $(awk -F: '$2 !~ /^[!*]/ {{ print $1 }}' /tmp/m/etc/shadow | xargs)"
echo "LEFT: $(ls -A /tmp/m | grep -c rebuild) $(ls -A /tmp | grep -c '^tmp\.')"
echo "DISK: $(tr '\0' '\n' < /dev/mapper/test | grep -cF -f /tmp/needle)"
shut
""", 2 * LIMIT)
    said = remote.said(out, "new")
    print("\n".join("  | " + line for line in said.split("\n") if not line.startswith("(")))
    if not check("Done-check: installer run --from <git url> on a blank disk ends well", field(out, "INSTALLED") == "0" and field(out, "OPEN") == "0", out):
        return False
    the_same(out, said)
    check("a file whose mode git does not keep is the same, readable by all, and named", " 644 0:0 ./app.conf" in field(out, "APP") and re.search(r"only in the repository: .*app\.conf", said), out)
    check("a .gitattributes of the repository changes no byte of a file", "./motd" not in field(out, "DIFF") and "./.gitattributes" not in field(out, "DIFF"), out)
    check("the home is made as on the old machine", field(out, "HOME") == field(old, "HOME") != "", out)
    check("only the account of the person has a password", field(out, "SHADOW") == os.environ["LOGIN_USER"], out)
    check("the login is in no arguments and no environment of a process (one put there is seen)", field(out, "SEES") not in ("", "0") and re.fullmatch(r"0 in \d+", field(out, "LEAKS")), out)
    check("nor in what the installer prints, nor on the new disk", field(out, "LOG") == "0" and field(out, "DISK") == "0", out)
    check("nothing of the work is left, on the disk or in memory", field(out, "LEFT") == "0 0", out)
    return field(out, "SHUT") == "0"


def from_the_bundle(m, commit):
    """By the other name of the command, with the bundle as the only source of /etc, and a time zone."""
    out = m.run(rf"""
head -c {1536 << 20} /dev/zero > {OLD}; sync; cmp {OLD} /dev/zero 2>&1 | sed 's/^/CMP: /'
answers {OLD} bundled > /tmp/bundled.toml; printf 'from = "/tmp/etc.bundle"\nfrom_commit = "{commit}"\ntimezone = "Europe/Rome"\n' >> /tmp/bundled.toml
private_install rang rebuild --answers /tmp/bundled.toml </dev/null > /tmp/o 2>&1; echo "INSTALLED: $?"
sed 's/^/bundled| /' /tmp/o
open {OLD}
compare
shut
""", 2 * LIMIT)
    said = remote.said(out, "bundled")
    print("\n".join("  | " + line for line in said.split("\n") if not line.startswith("(")))
    if not check("Done-check: rang rebuild with the bundle of the old machine, on a disk that is blank, ends well",
                 "EOF on" in field(out, "CMP") and OLD in field(out, "CMP") and field(out, "INSTALLED") == "0" and field(out, "OPEN") == "0", out):
        return False
    the_same(out, said, ("+./localtime", "+./timezone"))
    return field(out, "SHUT") == "0"


def its_first_start(q, disk, name, commit, old):
    print(f"# the first start of {name}", flush=True)
    m = power.Machine(q, disk, ["-nic", "user,model=virtio-net-pci"])
    try:
        asked = m.vm.wait_for(r"[Pp]assphrase.*:", 60 * SLOW)
        m.vm.send(m.q.secret_from("PASSPHRASE_FILE") + "\n")
        if not check("Done-check: the new machine starts from its own disk", asked and m.vm.wait_for(rf"{name} login:", 60 * SLOW), m.vm.text()[-3000:]) or not m.login():
            return
        out = m.run(rf"""
g() {{ doas git -C /etc "$@"; }}
doas rang diff > /tmp/diff 2>&1; echo "DIFF: $? $(wc -c < /tmp/diff)"; cat /tmp/diff  # root: nothing is left out
echo "NAME: $(hostname)"; echo "ZONE: $(date +%Z) $(cat /etc/timezone 2>/dev/null)"; echo "LOCK: $(sha256sum < /etc/apk/world.lock | cut -d' ' -f1)"
echo "STATUS: $(g status --porcelain | wc -l)"; echo "OWN: $(g diff --name-only {commit} HEAD | xargs)"; echo "COUNT: $(g rev-list --count HEAD)"
i=0; until [ -s /etc/ssh/ssh_host_ed25519_key.pub ] || [ $i -ge {int(30 * SLOW)} ]; do i=$((i + 1)); sleep 1; done
echo "ID: $(cat /etc/machine-id)"; echo "KEY: $(cut -d' ' -f2 /etc/ssh/ssh_host_ed25519_key.pub)"
echo "UUIDS: $(grep -o 'UUID=[^[:space:]]*' /etc/fstab | xargs)"; echo "REAL: $(doas blkid | grep -o ' UUID="[^"]*"' | tr -d '" ' | xargs)"
echo "RUNS: $(echo $(jq -n 1) $(doas -n /usr/bin/uptime >/dev/null 2>&1; echo $?) $(command -v age) $(cat /etc/motd) $(ls /etc/securetty 2>&1 | grep -c 'No such'))"
""", 180)
        check("Done-check: rang diff is clean on the first start", field(out, "DIFF") == "0 0", out)
        check("Done-check: the world.lock is still that of the old machine", field(out, "LOCK") == field(old, "LOCK").split()[0], out)
        check("Done-check: the name that was asked for", field(out, "NAME") == name, out)
        zone = name == "bundled"
        check("its clock has the time zone that was given" if zone else "its clock is that of the old machine, UTC",
              re.fullmatch("CES?T Europe/Rome", field(out, "ZONE")) if zone else field(out, "ZONE").strip() == "UTC", out)
        uuids = field(out, "UUIDS").split()
        check("Done-check: new UUIDs, those of this disk", len(uuids) == 2 and set(uuids) <= set(field(out, "REAL").split()) and not any(u in field(old, "OWN") for u in uuids), out)
        check("Done-check: a new machine id and new SSH host keys", all(len(field(out, k)) >= 32 and field(out, k) not in field(old, "OWN") for k in ("ID", "KEY")), out)
        check("the history of the old machine, and one commit with what is this machine's own", field(out, "COUNT") == str(int(field(old, "COUNT")) + 1) and field(out, "OWN") == "fstab hostname kernel/cmdline" + zone * " localtime timezone" and field(out, "STATUS") == "0", out)
        check("the package, the rule for doas and the files of the old machine are there, and what it did without is not", field(out, "RUNS") == "1 0 changed $Id$ 1", out)
    finally:
        m.vm.close()


def main(q, image):
    port = serve()
    m = Medium(q, image)
    old = commit = ""
    ready = []
    try:
        if prepare(m, port):
            old = the_old_one(m, port)
            commit = field(old, "COMMIT")
            if commit:
                repositories()
                refused(m, port, commit)
                if the_new_one(m, port, commit, old):
                    ready.append(("/image/extra-disk2.img", "new"))
                if from_the_bundle(m, commit):
                    ready.append(("/image/extra-disk.img", "bundled"))
        check("the login of the server was never on the screen", NEEDLE not in m.vm.text())
    finally:
        m.vm.close()
    for disk, name in ready:
        its_first_start(q, disk, name, commit, old)
    print("rebuild.py: the end", flush=True)
    return 0 if len(ready) == 2 and not power.fails else 1
