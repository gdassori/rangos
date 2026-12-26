# Hand-written entries of the commands database (D05.6). They win over generated lines:
# tools/gen-commands/run.sh drops a generated name that is defined here, and ships this
# file as commands/generated/overrides.cmd. Checked by `vw cmd check`.

# Curated external repositories (trust level T1, D05.7). key= is the sha256 of the
# repository's signing key file (https://packages.microsoft.com/keys/microsoft.asc).
@microsoft deb https://packages.microsoft.com/repos/code stable main key=sha256:2fa9c05d591a1582a9aba276272478c262e95ad00acf60eaee1644d93941e3c6
code deb code @microsoft "VS Code"

# Language toolchains come from mise (D05.4), not from the system packages.
node mise node@lts "JavaScript runtime"
npm mise node@lts "JavaScript package manager, part of node"
npx mise node@lts "Run a command from an npm package, part of node"
# mise itself comes from the same route, not from the package of its name (D05.4): `ao mise`.
mise mise "Install and manage language toolchains: node, python, go and others"

# The same program under another name.
fdfind alias fd
batcat alias bat

# Package manager commands that do not exist here: packages are installed with ao.
apt note "use: ao <package>, or ao --deb <package> for a .deb"
apt-get note "use: ao <package>, or ao --deb <package> for a .deb"
dpkg note "use: ao --deb <file.deb>"
yum note "use: ao <package>"
dnf note "use: ao <package>"
pacman note "use: ao <package>"
docker note "use podman: ao podman"

# The Alpine index offers several packages for these commands, or a different program of
# the same name, and the generator's pick was wrong (seen in the generated diff).
vi alias vim
scp apk openssh-client-common "Secure copy"
errno apk moreutils "Look up errno names and descriptions"
checksec apk checksec-rs "Check security properties of executables"
hello deb hello "Print \"Hello, world!\" or a customizable text"
next note "next is the Next.js command line: npx next"

# Commands of systemd: there is none here, and a box cannot run them either (deb-exclude
# keeps the generator from routing them there). halt, poweroff and reboot need no entry:
# they are in the base system.
systemctl note "no systemd here, services are managed by OpenRC: rc-service <name> start|stop|restart, rc-update add <name>, rc-status"
journalctl note "no systemd here, so no journal: kernel messages with dmesg, logs under /var/log"
shutdown note "use poweroff or reboot"
