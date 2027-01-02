"""T09.16 (D09.16) on two installed disks. Run by test/vault-use.sh in the QEMU container
(test/qemu.py drive /image/<disk> /work/test/vault-use.py).

The first machine makes the vault, pushes with git to an HTTPS server that runs here, in this
process, and keeps its Wi-Fi networks. The second gets the key and the vault from the stick, and
the networks from the vault. The user, the person and `ask`/`answer` are those of test/vault.py.
"""
import base64
import hashlib
import http.server
import os
import re
import ssl
import subprocess
import sys
import threading

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import power  # noqa: E402  how a check is printed
import vault  # noqa: E402  its Machine: the stick, the passphrase, console 12
from power import SLOW, check, field  # noqa: E402

TWO = "/work/out/test/vault-use-two.img"
STICK = "/work/out/test/vault-use-stick.img"
PORT = 8443
HOST = f"10.0.2.2:{PORT}"  # this container, as the machine sees it
REPO = "/tmp/r.git"

# `there <text>` waits for it in the tmux of the user. A Wi-Fi network is `net <uuid> <what>` of NetworkManager.
SH = r"""
there() { i=0; until tmux capture-pane -p -t t | grep -q "$1" || [ $i -ge @LONG@ ]; do i=$((i + 1)); sleep 1; done; tmux capture-pane -p -t t | sed 's/^/PANE: /'; }
start() { tmux kill-session -t t 2>/dev/null; tmux new-session -d -s t -x 150 -y 30 "$1; echo \"ENDS \$?\"; sleep 1000"; }
# nmcli now and then has no passphrase of a profile that has one (D09.16): it is asked again.
net() { i=0; until net=$(doas nmcli -s -e no -g "$2" connection show uuid "$1" 2>/dev/null) && [ -n "$net" ] || [ $i -ge 4 ]; do i=$((i + 1)); done; printf '%s\n' "$net"; }
sum() { printf '%s' "$1" | sha256sum | cut -d' ' -f1; }
"""


class Machine(vault.Machine):
    def __init__(self, q, disk):
        power.Machine.__init__(self, q, disk, ["-drive", f"file={STICK},if=virtio,format=raw", "-nic", "user,model=virtio-net-pci"])

    def run(self, script, timeout=120):
        return super().run(SH.replace("@LONG@", str(int(60 * SLOW))) + script, timeout)


class Git(http.server.BaseHTTPRequestHandler):
    """A repository behind a login, as `git help http-protocol` has it."""
    token = ""   # the SHA-256 of the password that is right
    logins = []  # what came: the user, and whether that was the password

    def answer(self, status, kind="text/plain", body=b""):
        self.send_response(status)
        if status == 401:
            self.send_header("WWW-Authenticate", 'Basic realm="test"')
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def known(self):
        got = self.headers.get("Authorization", "")
        if not got.startswith("Basic "):
            return False
        user, _, password = base64.b64decode(got[6:]).decode().partition(":")
        right = hashlib.sha256(password.encode()).hexdigest() == self.token
        Git.logins.append((user, right))
        return right

    def receive(self, *more, data=b""):
        return subprocess.run(["git", "receive-pack", "--stateless-rpc", *more, REPO], input=data, capture_output=True, check=False).stdout

    def do_GET(self):
        if not self.known():
            return self.answer(401)
        first = b"# service=git-receive-pack\n"
        return self.answer(200, "application/x-git-receive-pack-advertisement", b"%04x" % (len(first) + 4) + first + b"0000" + self.receive("--advertise-refs"))

    def do_POST(self):
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if not self.known():
            return self.answer(401)
        return self.answer(200, "application/x-git-receive-pack-result", self.receive(data=data))

    def log_message(self, *_):
        pass


def server():
    """Starts it. Its certificate, for the machine to trust."""
    subprocess.run(["apk", "add", "-q", "git", "openssl"], check=True)
    subprocess.run(["git", "init", "-q", "--bare", "-b", "main", REPO], check=True)
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes", "-days", "3650", "-subj", "/CN=test",
                    "-addext", "subjectAltName=IP:10.0.2.2", "-keyout", "/tmp/key.pem", "-out", "/tmp/cert.pem"], check=True, capture_output=True)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain("/tmp/cert.pem", "/tmp/key.pem")
    http_server = http.server.ThreadingHTTPServer(("0.0.0.0", PORT), Git)
    http_server.socket = context.wrap_socket(http_server.socket, server_side=True)
    threading.Thread(target=http_server.serve_forever, daemon=True).start()
    with open("/tmp/cert.pem", encoding="ascii") as f:
        return f.read()


def pushed():
    return subprocess.run(["git", "-C", REPO, "rev-parse", "-q", "--verify", "main"], capture_output=True, text=True, check=False).stdout.strip()


def flat(text):
    """Without the lines of the console, which is narrower than some words."""
    return re.sub(r"\s", "", text)


def init(m):
    m.run(r"""
doas mkfs.vfat /dev/vdb >/dev/null 2>&1; doas mkdir -p /mnt/stick; doas mount -o "uid=$(id -u)" /dev/vdb /mnt/stick
ask init init /mnt/stick/copy""")
    m.question("a vault is made", "vault-init /mnt/stick/copy")
    m.yes()
    passphrase = m.written_down()
    m.type("\n")
    m.type_back(passphrase)
    out = m.run("answer init")
    check("the vault is there", m.rc("init", out) == "0", out)
    return passphrase


def git(m, certificate):
    out = m.run(f"cat > /tmp/ca.pem <<'X'\n{certificate}X\n" + r"""
(umask 077; head -c 15 /dev/urandom | base64 | tr '/+' 'xy' > $S/token; printf '%s\nlogin: someone\n' "$(cat $S/token)" > $S/entry)
echo "TOKEN: $(sum "$(cat $S/token)")"; echo "GIT: $(git --version)"
rang vault add git/@HOST@ < $S/entry; echo "ADD: $?"
git config --global http.sslCAInfo /tmp/ca.pem; git config --global credential.helper '!rang vault git'; git config --global --add credential.helper store
git init -q -b main ~/work; cd ~/work; git -c user.name=t -c user.email=t@example.org commit -q --allow-empty -m one; git remote add origin https://@HOST@/r.git
echo "HEAD: $(git rev-parse HEAD)"
login() { printf 'protocol=%s\nhost=%s\n%s\n' "$1" "$2" "$3" | rang vault git "$4" 2>&1 | tr '\n' ' '; }
echo "OTHER: [$(login https git.example.org "" get)]"; echo "PLAIN: [$(login http @HOST@ "" get)]"
echo "OLD: [$(login https @HOST@ "" get)]"; echo "STORE: [$(login https @HOST@ "" store)]"; echo "ERASE: [$(login https @HOST@ "" erase)]"
echo "ACTIVE: $(doas cat /sys/class/tty/tty0/active)"
start 'cd ~/work; git push -q origin main'
""".replace("@HOST@", HOST))
    Git.token = field(out, "TOKEN")
    version = tuple(int(n) for n in re.findall(r"\d+", field(out, "GIT") or "")[:2])
    check(f"the git of this system can be told not to hand a login on: {field(out, 'GIT')}, and it takes 2.46", version >= (2, 46), out)
    check("an entry for the server is added", field(out, "ADD") == "0", out)
    check("for a host without an entry the vault says nothing, and git goes on as without it", field(out, "OTHER") == "[]", out)
    check("for an address that is not encrypted it says why it has nothing", "is not encrypted" in (field(out, "PLAIN") or "") and "quit" not in field(out, "PLAIN"), out)
    check("a git that is too old for that gets no login, and ends", "older than 2.46" in (field(out, "OLD") or "") and "quit=1" in field(out, "OLD") and "credential=" not in field(out, "OLD"), out)
    check("store does nothing; erase only says what to do", field(out, "STORE") == "[]" and "rang vault add --replace git/" in (field(out, "ERASE") or ""), out)
    check("nobody was asked for any of that", field(out, "ACTIVE") == "tty1", out)

    text = m.question("Done-check: git push asks on console 12", "vault-git")
    print("\n".join("  | " + line for line in re.sub(r"(words of this machine: ).*", r"\1<the three words>", text).rstrip().split("\n")))
    check("Done-check: the question names the host and the entry", f"loginforhttps://{HOST},inclear:thesecretofgit/{HOST}" in flat(text), text)
    m.type("d")
    out = m.run("there ENDS; ls -a ~ | sed 's/^/HOME: /'")
    check("Done-check: with the question denied git fails, and does not ask in the terminal", re.search(r"^PANE: ENDS [1-9]", out, re.M) and "denied" in out and not re.search(r"Username|Password", out), out)
    check("and nothing was sent", not pushed() and not Git.logins, str(Git.logins))
    m.rested()
    out = m.run("start 'cd ~/work; git -c credential.helper= push -q origin main'; there Username")
    check("(without the vault it does ask there)", f"Username for 'https://{HOST}'" in out, out)

    head = m.run("start 'cd ~/work; git push -q origin main'; echo \"HEAD: $(git -C ~/work rev-parse HEAD)\"")
    m.question("git push again", "vault-git")
    m.yes()
    out = m.run(r"""there ENDS
printf 'protocol=https\nhost=control\nusername=u\npassword=p\n\n' | git credential approve
echo "KEPT: $(cat ~/.git-credentials | tr '\n' ' ')"; echo "FOUND: $(doas grep -rlFf $S/token /home /tmp /var /etc 2>/dev/null | tr '\n' ' ')" """)
    check("Done-check: after the yes git push over HTTPS gets its token from the vault", re.search(r"^PANE: ENDS 0", out, re.M) and pushed() == field(head, "HEAD"), out)
    check("the server had the user and the token of the entry, each time", set(Git.logins) == {("someone", True)}, str(Git.logins))
    check("git's own `store`, configured next to the vault, works and has got nothing of it; the token is in no file", field(out, "KEPT") == "https://u:p@control " and field(out, "FOUND") == "", out)


def wifi_save(m):
    """Three networks, the first two with a passphrase: written by NetworkManager itself, by way of a change."""
    out = m.run(r"""
D=/etc/NetworkManager/system-connections; U=11111111-1111-4111-8111-11111111111
new() { doas tee "$D/$1" >/dev/null; doas chmod 600 "$D/$1"; doas nmcli connection load "$D/$1"; }
r() { head -c 12 /dev/urandom | base64 | tr '/+' 'xy'; }
(umask 077; r > $S/w1; printf '%s\\ ;#%s\n' "$(r)" "$(r)" > $S/w2; cat $S/w1 > $S/find)
{ printf '[connection]\nid=home\nuuid=%s1\ntype=wifi\n[wifi]\nssid=Home Net\n[wifi-security]\nkey-mgmt=wpa-psk\npsk=' $U; cat $S/w1; } | new home.nmconnection
{ printf '[connection]\nid=odd\nuuid=%s2\ntype=wifi\n[wifi]\nssid=99;97;102;195;168;47;59;92;\nhidden=true\n[wifi-security]\nkey-mgmt=sae\npsk=\\s' $U; sed 's/\\/\\\\/' $S/w2; } | new odd.nmconnection
printf '[connection]\nid=work\nuuid=%s3\ntype=wifi\n[wifi]\nssid=Work\n[wifi-security]\nkey-mgmt=wpa-eap\n[802-1x]\neap=peap;\nidentity=x\nphase2-auth=mschapv2\n' $U | new work.nmconnection
for n in 1 2 3; do doas nmcli connection modify uuid $U$n connection.autoconnect-priority 1 || echo "NOT-MODIFIED $n"; done
for n in 1 2; do echo "SUM $n: $(sum "$(net $U$n 802-11-wireless-security.psk)")"; done; echo "IS: $(sum " $(cat $S/w2)")"
doas sh -c 'while [ -e /dev/shm/find ]; do cat /proc/[0-9]*/cmdline /proc/[0-9]*/environ 2>/dev/null | tr "\0" "\n" | grep -cFf /dev/shm/find; done >/dev/shm/seen 2>/dev/null </dev/null &'
log() { git -C ~/.passage/store log --format=%h | wc -l; }
rang vault list | grep wifi/; n=$(log); rang vault wifi-save 'Home Net' 2>&1 | sed 's/^/ONE: /'; rang vault wifi-save > /tmp/all 2>&1; echo "ALL: $? $(($(log) - n))"; sed 's/^/SAID: /' /tmp/all
rang vault wifi-save --replace 'Home Net' 2>&1 | sed 's/^/AGAIN: /'
echo "ACTIVE: $(doas cat /sys/class/tty/tty0/active)"; rang vault list | sed 's/^/LIST: /'
doas grep vault-wifi-save /var/log/priv.log | head -n 1 | sed 's/^/LOG: /'
git init -q --bare -b main ~/remote; git -C ~/.passage/store remote add origin ~/remote; rang vault sync; tar -cf /mnt/stick/remote.tar -C ~/remote .; echo "TAR: $?"
mv $S/find $S/look; sleep 2; echo "WATCHED: $(wc -l < $S/seen) $(sort -u $S/seen | tr '\n' ' ')"; doas umount /mnt/stick
""", 240)
    sums = [field(out, "SUM 1"), field(out, "SUM 2")]
    check("NetworkManager has the networks, and one passphrase starts with a blank", "NOT-MODIFIED" not in out and sums[1] and sums[1] == field(out, "IS"), out)
    check("Done-check: rang vault wifi-save keeps one network, or all, each as an entry and a commit, and asks nothing", field(out, "ONE") == "wifi/Home Net is kept" and field(out, "ALL") == "1 2" and field(out, "ACTIVE") == "tty1"
          and len(re.findall(r"^LIST: wifi/", out, re.M)) == 2 and "LIST: wifi/Home Net" in out, out)
    check("an entry that is there stays, and it says so", re.search(r'^SAID: .*wifi/Home Net.* is there already and stays as it is', out, re.M) and "AGAIN: " in out and "git has the old one" in field(out, "AGAIN"), out)
    check("the network with a login of its own is named and not kept", re.search(r"^SAID: .*Work is not kept: it has a login of its own", out, re.M), out)
    check("the log of the broker has it, with the entries", '"entries":["wifi/' in (field(out, "LOG") or ""), out)
    seen = (field(out, "WATCHED") or "0").split()
    check("no passphrase was on an argv or in an environment", int(seen[0]) > 5 and seen[1:] == ["0"] and field(out, "TAR") == "0", out)
    return sums


def wifi_load(m, passphrase, sums):
    m.run('doas mkdir -p /mnt/stick; doas mount -o "uid=$(id -u)" /dev/vdb /mnt/stick; ask import import /mnt/stick/copy')
    m.question("the other machine: rang vault import asks", "vault-import")
    m.yes()
    m.type_back(passphrase)
    out = m.run(r"""answer import; mkdir -p ~/remote ~/.passage; tar -xf /mnt/stick/remote.tar -C ~/remote; git clone -q -b main ~/remote ~/.passage/store
echo "BEFORE: $(doas nmcli -g TYPE connection show | grep -c wireless)"; ask no wifi-load""")
    check("it has the key and the vault, and knows no network", m.rc("import", out) == "0" and field(out, "BEFORE") == "0", out)
    text = m.question("Done-check: rang vault wifi-load asks", "vault-wifi-load")
    print("\n".join("  | " + line for line in re.sub(r"(words of this machine: ).*", r"\1<the three words>", text).rstrip().split("\n")))
    check("the question names each network, that it is new, and that the machine connects by itself", re.search(r"Newhere,andTHISMACHINECONNECTSTOITBYITSELFfromnowon:.*HomeNet", flat(text)) and flat(text).count("caf") >= 2, text)
    m.type("d")
    out = m.run('answer no; echo "AFTER: $(doas nmcli -g TYPE connection show | grep -c wireless)"')
    check("denied, there is none", m.rc("no", out) == "3" and field(out, "AFTER") == "0", out)
    m.rested()
    m.run("ask load wifi-load")
    m.question("asked again", "vault-wifi-load")
    m.yes()
    out = m.run(r"""answer load; sed 's/^/SAYS: /' $S/load.out
for u in $(doas nmcli -t -f UUID,TYPE connection show | sed -n 's/:.*wireless$//p'); do echo "NET: $(sum "$(net $u 802-11-wireless-security.psk)") $(net $u 802-11-wireless-security.key-mgmt) $(net $u 802-11-wireless.hidden) $(net $u 802-11-wireless.ssid)"; done
doas sh -c 'stat -c "MODE: %a %U" /etc/NetworkManager/system-connections/*' | sort -u
u=$(doas nmcli -t -f UUID,NAME connection show | sed -n 's/:Home Net$//p'); echo "HOME: $u"; doas nmcli connection modify uuid "$u" connection.autoconnect no wifi-sec.psk somethingelse; echo "CHANGED: $?"
ask one wifi-load 'Home Net'""")
    nets = dict((ssid, rest) for rest, ssid in re.findall(r"^NET: (\S+ \S+ \S+) (.*)$", out, re.M))
    check("Done-check: NetworkManager on the other disk has the networks, each with its passphrase", m.rc("load", out) == "0" and nets == {"Home Net": f"{sums[0]} wpa-psk no", "caf\u00e8/;\\": f"{sums[1]} sae yes"}, out)
    check("the files are root's alone", re.findall(r"^MODE: (.*)$", out, re.M) == ["600 root"], out)
    uuid = field(out, "HOME")
    text = m.question("a network that is there, with another passphrase", "vault-wifi-load")
    check("the question says that the passphrase there is replaced, and that it connects only when told", re.search(r"WHICHISREPLACEDandnotkept;themachineconnectsonlywhentold:.HomeNet", flat(text)), text)
    m.yes()
    out = m.run(f"""answer one; echo "NOW: $(sum "$(net {uuid} 802-11-wireless-security.psk)") $(net {uuid} connection.autoconnect) $(doas nmcli -g TYPE connection show | grep -c wireless)"
doas nmcli connection modify uuid {uuid} wifi-sec.psk somethingelse; f=$(doas nmcli -e no -t -f UUID,FILENAME connection show | sed -n 's/^{uuid}://p')
doas sed -i 's/^method=auto$/method=manual/' "$f"; echo "MANUAL: $(doas grep -c '^method=manual$' "$f")"; echo "FILE: $(doas cat "$f" | sha256sum | cut -d' ' -f1)"
ask refused wifi-load 'Home Net'""")
    check("the passphrase is that of the vault again, in the same profile, which connects only when told still", m.rc("one", out) == "0" and field(out, "NOW") == f"{sums[0]} no 2", out)
    # Now its file has addresses to be set by hand, and none is there: NetworkManager takes no such file.
    file = field(out, "FILE")
    m.question("a network whose file NetworkManager does not take", "vault-wifi-load")
    m.yes()
    after = m.run(f"""answer refused; f=$(doas nmcli -e no -t -f UUID,FILENAME connection show | sed -n 's/^{uuid}://p'); echo "FILE: $(doas cat "$f" | sha256sum | cut -d' ' -f1)"
echo "HAS: $(net {uuid} 802-11-wireless-security.psk)"; echo "HIDDEN: $(doas ls -A /etc/NetworkManager/system-connections | grep -c '^[.]')" """)
    check("a file that NetworkManager does not take is as it was before, with the passphrase that was there, and it says so",
          int(field(out, "MANUAL") or "0") > 0 and m.rc("refused", after) == "1" and "has not taken" in after and field(after, "FILE") == file and field(after, "HAS") == "somethingelse" and field(after, "HIDDEN") == "0", out + after)


def on(q, disk, name, does):
    m = Machine(q, disk)
    try:
        if m.start(name) and m.login():
            done = does(m)
            m.vm.send("rang power off\n")
            m.ends(f"{name} is turned off", "guest-shutdown")
            return done
    finally:
        m.vm.close()
    return None


def main(q, image):
    certificate = server()

    def first(m):
        passphrase = init(m)
        git(m, certificate)
        return passphrase, wifi_save(m)
    got = on(q, image, "the first machine", first)
    if got:
        on(q, TWO, "the second machine", lambda m: wifi_load(m, *got))
    print("vault-use.py: the end", flush=True)
    return 1 if power.fails or not got else 0
