"""T09.17 (D09.17) on two installed disks. Run by test/remote.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/remote.py).

The git server runs here, beside the machines: git's own http-backend behind https, at 10.0.2.2 for
a guest. It wants a login for everything, but for the repositories open-*, which anybody can read.
The login, the certificate of the server and later the copy of the key travel on a stick, as a
person carries them to a new machine. The first disk fills the three remotes; the second one is
another installed system, with an empty home, that gets everything back. A remote by ssh is in the
first machine itself.
"""
import base64
import hashlib
import http.server
import os
import re
import secrets
import ssl
import subprocess
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  how a check is printed
import vault  # noqa: E402  its Machine: the person, console 12, and the passphrase of the copy
from power import SLOW, check, field  # noqa: E402

OUT = "/work/out/test/remote"
STICK = f"{OUT}-stick.img"
GIT = "/srv/git"
LOGIN = secrets.token_hex(16)
THREE = ("system", "config", "vault")
served = []  # every request, and whether it came with the login


class Server(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def body(self):
        if self.headers.get("Transfer-Encoding") != "chunked":
            return self.rfile.read(int(self.headers.get("Content-Length") or 0))
        got = b""
        while n := int(self.rfile.readline(), 16):
            got += self.rfile.read(n)
            self.rfile.readline()
        self.rfile.readline()
        return got

    def do_GET(self):
        path, _, query = self.path.partition("?")
        body = self.body()
        known = self.headers.get("Authorization") == "Basic " + base64.b64encode(f"me:{LOGIN}".encode()).decode()
        served.append((self.path, known))
        if not known and not (path.startswith("/open-") and "git-receive-pack" not in self.path):
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="git"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        env = {"PATH": os.environ["PATH"], "GIT_PROJECT_ROOT": GIT, "GIT_HTTP_EXPORT_ALL": "1", "REQUEST_METHOD": self.command,
               "PATH_INFO": path, "QUERY_STRING": query, "CONTENT_TYPE": self.headers.get("Content-Type", ""), "CONTENT_LENGTH": str(len(body)),
               "HTTP_CONTENT_ENCODING": self.headers.get("Content-Encoding", ""), "GIT_PROTOCOL": self.headers.get("Git-Protocol", "")}
        if known:
            env["REMOTE_USER"] = "me"
        out = subprocess.run(["git", "http-backend"], input=body, env=env, stdout=subprocess.PIPE, check=False).stdout
        head, _, rest = out.partition(b"\r\n\r\n")
        lines = [line.split(": ", 1) for line in head.decode().split("\r\n") if ": " in line]
        self.send_response(int(dict(lines).get("Status", "200").split()[0]))
        for name, value in lines:
            if name != "Status":
                self.send_header(name, value)
        self.send_header("Content-Length", str(len(rest)))
        self.end_headers()
        self.wfile.write(rest)

    do_POST = do_GET


def sh(script, **env):
    subprocess.run(["sh", "-ec", script], env={**os.environ, **env}, check=True)


def on_server(name, *args):
    done = subprocess.run(["git", "--git-dir", f"{GIT}/{name}.git", *args], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, encoding="utf-8", errors="replace", check=False)
    return done.stdout.strip()


def head(name):
    return on_server(name, "rev-parse", "-q", "--verify", "refs/heads/main")


def serve():
    """The server, and the stick. The port the server listens on."""
    sh("""
apk add -q --no-progress git-daemon openssl dosfstools mtools
for n in system config vault; do git init -q --bare -b main "$GIT/$n.git"; git init -q --bare -b main "$GIT/open-$n.git"; done
cd /tmp; openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -keyout server.key -out server.crt -days 30 -subj /CN=git-server -addext subjectAltName=IP:10.0.2.2 2>/dev/null
""", GIT=GIT)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain("/tmp/server.crt", "/tmp/server.key")
    server.socket = tls.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]
    with open("/tmp/login", "w", encoding="utf-8") as f:
        f.write(f"https://me:{LOGIN}@10.0.2.2:{port}\n")
    sh('mkfs.vfat "$STICK" >/dev/null; mcopy -i "$STICK" /tmp/server.crt ::server.crt; mcopy -i "$STICK" /tmp/login ::login', STICK=STICK)
    return port


# In every script: $U is the server; `g` is git on /etc, as root; `r <name> <words>` is `rang remote`
# without a terminal to ask on, with its output and exit status under that name.
SH = r"""
U=https://10.0.2.2:@PORT@
g() { doas git -C /etc "$@"; }
r() { as=$1; shift; rang remote "$@" </dev/null >/tmp/r 2>&1; echo "RC $as: $?"; sed "s/^/$as| /" /tmp/r; }
"""


# The two questions of a push.
ANYONE = r"send it all the same\? \[y/N\] "
CLOSED = r"send them\? \[y/N\] "


class Machine(vault.Machine):
    def __init__(self, q, disk, port):
        power.Machine.__init__(self, q, disk, ["-drive", f"file={STICK},if=virtio,format=raw", "-nic", "user,model=virtio-net-pci"])
        self.port = port

    def run(self, script, timeout=90, confirm="", deny=""):
        """A question that matches <confirm> is answered with y, at the terminal; the first one that
        matches <deny> with n."""
        if deny:
            pos = len(self.vm.text())
            threading.Thread(target=lambda: self.vm.wait_for(deny, timeout * SLOW, pos) and self.vm.send("n\n"), daemon=True).start()
        script = vault.SH.replace("@LONG@", str(int(60 * SLOW))) + SH.replace("@PORT@", str(self.port)) + script
        out, _ = self.q.run_capture(self.vm, script.replace("@USER@", self.user), timeout=timeout * SLOW, doas_secret=self.password, confirm=confirm)
        return out if out is not None else "(no answer in time)\n" + self.vm.text()[-3000:]

    def settle(self):
        """What a person does on a new machine: the stick, and a login that git finds by itself."""
        out = self.run(r"""
doas mkdir -p /mnt/stick && doas mount -o "uid=$(id -u),umask=077" /dev/vdb /mnt/stick; echo "STICK: $?"
cp /mnt/stick/server.crt ~/server.crt; git config --global http.sslCAInfo '~/server.crt'
(umask 077; cat /mnt/stick/login > ~/.git-credentials); git config --global credential.helper store
# Whatever the person has set up runs as the person: each hook says who it is.
mkdir ~/hooks; for h in pre-push reference-transaction post-index-change pre-commit post-checkout post-merge; do printf '#!/bin/sh\nid -u >> /tmp/ran\n' > ~/hooks/$h; done
chmod +x ~/hooks/*; git config --global core.hooksPath ~/hooks; git config --global core.fsmonitor ~/hooks/pre-push
i=0; until git ls-remote $U/system.git >/tmp/net 2>&1 || [ $i -ge 60 ]; do i=$((i + 1)); sleep 1; done; cat /tmp/net; echo "SERVER: $(git ls-remote $U/system.git >/dev/null 2>&1; echo $?)"
""", 150)
        return check("the stick is there, and git reaches the server with the login on it", field(out, "STICK") == "0" and field(out, "SERVER") == "0", out)


def said(out, name):
    return "\n".join(re.findall(rf"^{name}\| (.*)$", out, re.M))


def rc(out, name):
    return field(out, f"RC {name}")


def config(m):
    out = m.run(r"""
r none status; r nothing push
r login set config https://me:not-shown@10.0.2.2/config.git; r clear set config http://10.0.2.2/config.git
mkdir -p ~/.config ~/.ssh; printf 'color = %s\n' "$(head -c 8 /dev/urandom | od -An -tx1 | tr -d ' ')" > ~/.config/x; printf 'one\ntwo\n' > ~/.tool
ssh-keygen -q -t ed25519 -N "" -f ~/.ssh/id_ed25519
t=ghp_$(head -c 100 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 36); printf 'user = me\ntoken = %s\n' "$t" > ~/.config/y
r add add ~/.config/x ~/.tool; r key add ~/.ssh/id_ed25519; r token add ~/.config/y; r dir add ~/.config
echo "TOKEN-SHOWN: $(cat /tmp/r | grep -c "$t")"
r set set config $U/config.git; r push push config; r state status
echo "SUM x: $(sha256sum < ~/.config/x | cut -d' ' -f1)"
""")
    check("without a remote rang remote status says so three times, and push sends nothing", len(re.findall(r"^(?:system|config|vault) +no remote", said(out, "none"), re.M)) == 3 and rc(out, "nothing") == "1", out)
    check("an address with a login in it is refused and not repeated, and so is http", (rc(out, "login"), rc(out, "clear")) == ("2", "2") and "not-shown" not in out and "in clear" in said(out, "clear"), out)
    check("Done-check: rang remote add puts a file under config, and that file alone", rc(out, "add") == "0" and on_server("config", "ls-tree", "-r", "--name-only", "main").split() == [".config/x", ".tool"], out)
    check("Done-check: a file with a private key is refused by name", rc(out, "key") == "1" and ".ssh/id_ed25519 has a private key in line 1" in said(out, "key"), out)
    check("Done-check: a file with a token is refused by name, with the line and without the token", rc(out, "token") == "1" and ".config/y has a GitHub token in line 2" in said(out, "token") and field(out, "TOKEN-SHOWN") == "0", out)
    check("a directory is refused: files are named one by one", rc(out, "dir") == "1" and "one by one" in said(out, "dir"), out)
    check("Done-check: rang remote set config and push config: the server has it", (rc(out, "set"), rc(out, "push")) == ("0", "0") and head("config"), out)
    check("the content on the server is that of the file", hashlib.sha256((on_server("config", "show", "main:.config/x") + "\n").encode()).hexdigest() == field(out, "SUM x"), out)
    check("Done-check: rang remote status shows the address, and nothing left to send", re.search(r"^config +https://10\.0\.2\.2:\d+/config\.git +the same", said(out, "state"), re.M), out)


def the_vault(m):
    """A vault with one entry, and the copy of its key on the stick. (the passphrase, the entry's sum)"""
    m.run("ask init init /mnt/stick/copy")
    m.question("rang vault init asks on console 12", "vault-init /mnt/stick/copy")
    m.yes()
    passphrase = m.written_down()
    m.type("\n")
    m.type_back(passphrase)
    out = m.run(r"""
answer init; (umask 077; head -c 15 /dev/urandom | base64 > $S/s1); rang vault add bank/card < $S/s1; echo "ADD: $?"
r set set vault $U/vault.git; r push push vault; echo "SUM: $(sha256sum < $S/s1 | cut -d' ' -f1)"
""")
    check("Done-check: rang remote set vault and push vault: the server has the entry, encrypted", (field(out, "ADD"), rc(out, "set"), rc(out, "push")) == ("0", "0", "0")
          and "bank/card.age" in on_server("vault", "ls-tree", "-r", "--name-only", "main").split() and on_server("vault", "show", "main:bank/card.age").startswith("age-encryption.org"), out)
    return passphrase, field(out, "SUM")


def system(m):
    out = m.run(r"""
r set set system $U/system.git; k=${K#/etc/}/secrets/vault.key; before=$(g rev-parse HEAD)
g add -f $k; g commit -q -m in; g rm -q --cached $k; g commit -q -m out; echo "TIP: $(g ls-tree -r --name-only HEAD | grep -c vault.key)"
r old push system
g branch side; g reset -q $before; r side push system; g branch -q -D side
t=glpat-$(head -c 100 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 20); printf '\n\nkey=%s\n' "$t" | doas tee /etc/app.conf >/dev/null
g add app.conf; g commit -q -m app; r token push system; echo "TOKEN-SHOWN: $(grep -c "$t" /tmp/r)"
g reset -q $before; doas rm /etc/app.conf
""", 240)
    check("Done-check: a push of system is refused while a secret file is in an old commit, and names it", field(out, "TIP") == "0" and rc(out, "old") == "1" and "secrets/vault.key" in said(out, "old") and "nothing was sent" in said(out, "old"), out)
    check("Done-check: and while only another branch has it", rc(out, "side") == "1" and "secrets/vault.key" in said(out, "side"), out)
    check("and while a commit has a token in a file: file, line and commit are named, not the token", rc(out, "token") == "1" and re.search(r"/etc/app\.conf has a GitLab token in line 3 \(commit \w+\)", said(out, "token")) and field(out, "TOKEN-SHOWN") == "0", out)
    check("nothing of it is on the server", head("system") == "" and on_server("system", "count-objects") == "0 objects, 0 kilobytes")
    out = m.run(r"""
echo x | doas tee /etc/app.conf >/dev/null; g add app.conf; g commit -q -m in; g rm -q app.conf; g commit -q -m out
r closed push system
""", 240)
    print("\n".join("  | " + line for line in said(out, "closed").split("\n")))
    asked = said(out, "closed")
    check("Files only root can read are named before they are sent; without a terminal the push is refused, with the reason",
          rc(out, "closed") == "1" and "/etc/doas.conf\n" in asked and "/etc/passwd" not in asked and "and files that were removed since are in the commits that are sent:\n  /etc/app.conf\n" in asked and "cannot be taken back. There is no terminal" in asked, out)
    check("and nothing is sent", head("system") == "")
    out = m.run('rang remote push system; echo "RC no: $?"', 240, deny=CLOSED)
    check("a no at the terminal sends nothing", rc(out, "no") == "1" and "rang remote: system: nothing was sent" in out and head("system") == "", out)
    out = m.run(r"""
rang remote push system; echo "RC push: $?"; echo "HEAD: $(g rev-parse HEAD)"
""", 240, confirm=CLOSED)
    check("Done-check: rang remote push system, after a yes: the server has the history of /etc", rc(out, "push") == "0" and head("system") == field(out, "HEAD") != "", out)
    out = m.run(r"""
r same push system
(umask 077; echo x > /tmp/app.secret); doas cp /tmp/app.secret /etc/app.secret; doas chmod 600 /etc/app.secret; g add app.secret; g commit -q -m new; r new push system
g rm -q --cached app.secret; g commit -q -m gone; r gone push system; g reset -q HEAD~1
""", 240)
    check("the same files are not asked about again", rc(out, "same") == "0" and "first time" not in said(out, "same"), out)
    check("a new file of mode 600 is, and it alone", rc(out, "new") == "1" and "/etc/app.secret" in said(out, "new") and "doas.conf" not in said(out, "new") and "removed since" not in said(out, "new"), out)
    check("a file that came and went between two pushes is named too", rc(out, "gone") == "1" and "are sent:\n  /etc/app.secret\n" in said(out, "gone") and "origin/main..main" in said(out, "gone") and "first time" not in said(out, "gone"), out)
    out = m.run(r"""
rang remote push system; echo "RC push: $?"; echo "HEAD: $(g rev-parse HEAD)"; r state status
echo "RAN: $(sort -u /tmp/ran | tr '\n' ' ')"; echo "ME: $(id -u) "; ls -A ~/.local/share/*/remote/system.git | sed 's/^/LEFT: /'
setsid sh -c 'rang remote push system </dev/null' >/tmp/r 2>&1; echo "RC alone: $?"
""", 240, confirm=CLOSED)
    check("after a yes the server has it too", rc(out, "push") == "0" and head("system") == field(out, "HEAD"), out)
    check("the hooks of the person ran, and none of them as root", field(out, "RAN") == field(out, "ME") != "", out)
    check("the file root wrote is gone again", "LEFT: HEAD" in out and "LEFT: etc.bundle" not in out, out)
    check("a program without a terminal cannot have root hand it out", rc(out, "alone") == "1", out)


def anyone(m):
    """Remotes that can be read without a login, and one of which that cannot be told."""
    out = m.run(r"""
for n in system config vault; do rang remote set $n $U/open-$n.git >/dev/null; r $n push $n; done
rang vault sync </dev/null >/tmp/r 2>&1; echo "RC sync: $?"; sed 's/^/sync| /' /tmp/r
rang remote set config https://10.0.2.2:1/config.git; r down push config; rang remote set config $U/open-config.git
""", 240)
    for n in THREE:
        check(f"Done-check: a push of {n} to a remote anyone can read is refused, with the reason", rc(out, n) == "1" and "ANYONE CAN READ" in said(out, n) and head(f"open-{n}") == "", out)
    check("rang vault sync is no way around it", rc(out, "sync") == "1" and "ANYONE CAN READ" in said(out, "sync"), out)
    check("where it cannot be told the push is refused too, and says why", rc(out, "down") == "1" and "it cannot be told" in said(out, "down"), out)
    out = m.run("""for n in system config vault; do rang remote push $n; echo "RC $n: $?"; done
for n in system config vault; do r back-$n set $n $U/$n.git; r known-$n pull $n; r again-$n push $n; done""", 240, confirm=f"(?:{ANYONE}|{CLOSED})")
    check("Done-check: confirmed at the terminal, each of the three is sent", all(rc(out, n) == "0" and head(f"open-{n}") == head(n) != "" for n in THREE), out)
    check("and back to the remotes with a login: after a pull it is known what they have, and nothing is asked", all(rc(out, f"again-{n}") == "0" for n in THREE), out)


def by_ssh(m):
    out = m.run(r"""
doas ssh-keygen -A >/dev/null; for u in keyed open; do doas adduser -D $u; doas -u $u git init -q --bare -b main /home/$u/config.git; done
doas sed -i 's/^keyed:!/keyed:*/; s/^open:!:/open::/' /etc/shadow
doas -u keyed mkdir -m 700 ~keyed/.ssh; doas -u keyed tee ~keyed/.ssh/authorized_keys < ~/.ssh/id_ed25519.pub >/dev/null
doas /usr/sbin/sshd -o PermitEmptyPasswords=yes -o PasswordAuthentication=yes; sleep 2
rang remote set config keyed@127.0.0.1:config.git; r stranger push config
ssh-keyscan 127.0.0.1 >> ~/.ssh/known_hosts 2>/dev/null; r keyed push config; echo "KEYED: $(doas -u keyed git -C ~keyed/config.git rev-parse main)"
rang remote set config open@127.0.0.1:config.git; r open push config
rang remote set config $U/config.git; doas pkill -x sshd; echo "MINE: $(git --git-dir ~/.local/share/*/remote/config.git rev-parse main)"
""", 180)
    check("by ssh, with a key: sent without a question", rc(out, "keyed") == "0" and field(out, "KEYED") == field(out, "MINE") != "", out)
    check("by ssh, to an account that wants no login: refused, with the reason", rc(out, "open") == "1" and "ANYONE CAN READ" in said(out, "open"), out)
    check("by ssh, to a server whose key is not known: it cannot be told", rc(out, "stranger") == "1" and "it cannot be told" in said(out, "stranger"), out)


def first(m):
    config(m)
    passphrase, entry = the_vault(m)
    system(m)
    anyone(m)
    by_ssh(m)
    out = m.run(r"""echo "SUMS: $(cat ~/.config/x ~/.tool | sha256sum)"; echo "ETC: $(g log -1 --format=%h)"
sync; doas umount /mnt/stick; echo "UMOUNT: $?" """)
    check("the stick is taken out", field(out, "UMOUNT") == "0", out)
    return passphrase, entry, field(out, "SUMS"), field(out, "ETC")


def second(m, passphrase, entry, sums, etc):
    out = m.run(r"""
echo "EMPTY: $(ls -d ~/.passage ~/.local/share/*/remote ~/.tool 2>/dev/null | wc -l) $(ls /var/lib/*/vault.pub 2>/dev/null | wc -l)"; echo "ETC: $(g rev-parse HEAD) $(g status --porcelain | sha256sum)"
r no-key set vault $U/vault.git; ask import import /mnt/stick/copy
""")
    check("the second disk has nothing of it", field(out, "EMPTY") == "0 0" and rc(out, "no-key") == "1" and "rang vault import" in said(out, "no-key"), out)
    was = field(out, "ETC")
    m.question("rang vault import asks on console 12", "vault-import")
    m.yes()
    m.type_back(passphrase)
    out = m.run(r"""
answer import; for n in system config vault; do r set-$n set $n $U/$n.git; done
mkdir -p ~/.config; echo mine > ~/.config/x
r pull pull --yes; echo "KEPT: $(cat ~/.config/x) $(ls ~/.tool 2>&1 | grep -c 'No such')"; rang vault list | sed 's/^/LIST: /'
r ask pull config --theirs ~/.config/x; r theirs pull config --yes --theirs ~/.config/x
echo "SUMS: $(cat ~/.config/x ~/.tool | sha256sum)"; echo "MODE: $(stat -c %a ~/.tool)"; cat "$(sed -n 's/^config: .* is now //p' /tmp/r)" | sed 's/^/ASIDE: /'
echo "ETC: $(g rev-parse HEAD) $(g status --porcelain | sha256sum)"; r push push config vault; r state status
ask show show --pipe bank/card
""", 240)
    for name in ("pull", "theirs", "state"):
        print("\n".join("  | " + line for line in said(out, name).split("\n")))
    check("Done-check: on a second disk the three addresses are set", m.rc("import", out) == "0" and all(rc(out, f"set-{n}") == "0" for n in THREE), out)
    check("a file that is another one here is named, and nothing is written", rc(out, "pull") == "1" and "~/.config/x: another one here than there" in said(out, "pull") and field(out, "KEPT") == "mine 1", out)
    check("without a terminal and without --yes the files are only named", rc(out, "ask") == "1" and "~/.tool" in said(out, "ask") and "--yes" in said(out, "ask"), out)
    check("Done-check: the configuration files are back, as they were on the first disk", rc(out, "theirs") == "0" and field(out, "SUMS") == sums and sums, out)
    check("a new file is the user's alone, and the one that was replaced is kept", field(out, "MODE") == "600" and field(out, "ASIDE") == "mine", out)
    check("Done-check: rang remote pull shows what system has on the server, and changes nothing in /etc", re.search(rf"^  {etc} ", said(out, "pull"), re.M) and field(out, "ETC") == was, out)
    check("a push from the second disk goes through, and then both sides are the same", rc(out, "push") == "0" and len(re.findall(r"^(?:config|vault) .* the same", said(out, "state"), re.M)) == 2, out)
    m.question("the entry of the vault", "vault-show bank/card")
    m.yes()
    out = m.run('answer show; echo "SUM: $(sha256sum < $S/show.out | cut -d" " -f1)"; doas umount /mnt/stick')
    check("Done-check: the vault is back: the entry opens, with its secret", m.rc("show", out) == "0" and field(out, "SUM") == entry and entry, out)


def main(q, image):
    port = serve()
    got = ()
    for name, disk, part in (("the first disk", image, first), ("the second disk", f"{OUT}-disk2.img", second)):
        m = Machine(q, disk, port)
        try:
            if m.start(name) and m.login() and m.settle():
                got = part(m, *got)
                m.vm.send("rang power off\n")
                m.ends(f"{name}: the machine is turned off", "guest-shutdown")
                check("the login of the server was never on the screen", LOGIN not in m.vm.text())
        finally:
            m.vm.close()
        if not got:
            break
    check("the server never got the login in an address", served and not any(LOGIN in path or "@" in path for path, _ in served))
    print("remote.py: the end", flush=True)
    return 1 if power.fails else 0
