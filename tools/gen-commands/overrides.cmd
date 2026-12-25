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
