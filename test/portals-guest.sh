#!/bin/sh
# T08.4, D08.6: the guest half of the portals and boxed-apps test. test/portals.py boots
# the desktop image (with its GPU) and sends this script to the root shell on the serial
# line; the script only runs the session and the probes and emits raw observations as
# PORTALS|<key>=<value> lines. Every predicate is evaluated by the Rust checker
# test/portals-check.rs, which test/portals.sh runs over the transcript (the same split as
# T04.14's test/rescue.sh). The guest keeps only command invocation, polling and transport.
#
# @USER@ and @ID@ are replaced by test/portals.py from recipe.conf.
set -u
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
USER_NAME=@USER@
PRODUCT=@ID@
LOG=/home/$USER_NAME/.local/state/$PRODUCT/sway.log

say() { printf 'PORTALS|%s=%s\n' "$1" "$2"; }
emit() {
	prefix=$1
	while IFS= read -r line; do
		printf 'PORTALS|%s=%s\n' "$prefix" "$line"
	done
}
emit_file() {
	prefix=$1
	file=$2
	[ -f "$file" ] || return 0
	while IFS= read -r line; do
		printf 'PORTALS|%s=%s\n' "$prefix" "$line"
	done < "$file"
}

in_session() {
	body=$(cat)
	{
		echo 'export HOME=/home/@USER@ XDG_RUNTIME_DIR=/run/user/$(id -u) XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland'
		echo 'sockets() { export SWAYSOCK=$(ls -t $XDG_RUNTIME_DIR/sway-ipc.*.sock 2>/dev/null | head -n 1) WAYLAND_DISPLAY=$(cd $XDG_RUNTIME_DIR 2>/dev/null && ls wayland-? 2>/dev/null); }'
		echo 'sockets'
		echo 'cd'
		printf '%s\n' "$body"
	} > /tmp/in-session
	su @USER@ -s /bin/sh -c 'sh /tmp/in-session' 2>&1
}

cast_call() {
	in_session <<'EOS'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast AvailableCursorModes 2>&1
echo "CALLRC=$?"
EOS
}

# --- boot the desktop: greetd starts the session as the account (as in test/desktop.py) ---
install -d -o "$USER_NAME" -g "$USER_NAME" -m 700 "/home/$USER_NAME"
cat > /tmp/greetd.toml <<TOML
[terminal]
vt = 7
[default_session]
command = "/bin/cat"
user = "greetd"
[initial_session]
command = "/usr/libexec/os/session-sway"
user = "$USER_NAME"
TOML
rm -f /run/greetd.run
greetd --config /tmp/greetd.toml > /tmp/greetd.log 2>&1 &
logged=no
i=0
while [ "$i" -lt 60 ]; do
	out=$(in_session <<'EOS'
swaymsg -t get_version >/dev/null 2>&1 && echo ok
EOS
)
	case "$out" in *ok*) logged=yes; break ;; esac
	i=$((i + 1))
	sleep 1
done
say login "$logged"
if [ "$logged" != yes ]; then
	say end no
	say why "$(cat /tmp/greetd.log 2>/dev/null | tr '\n' ' ')"
	exit 0
fi

# --- static configuration inside the image (raw lines, evaluated by the checker) ---
emit_file portals_conf "/usr/share/$PRODUCT/xdg/xdg-desktop-portal/portals.conf"

# --- PipeWire and pipewire-pulse in the session ---
out=$(in_session <<'EOS'
pw-cli ls Node
EOS
)
printf '%s\n' "$out" | emit pw_out
out=$(in_session <<'EOS'
test -S $XDG_RUNTIME_DIR/pulse/native
echo "PULSE_RC=$?"
EOS
)
printf '%s\n' "$out" | emit pulse_line

# --- the frontend's interfaces: raw introspection lines ---
out=$(in_session <<'EOS'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
gdbus introspect --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop 2>&1
EOS
)
printf '%s\n' "$out" | emit iface_out

# --- Done-check: the ScreenCast portal answers through the wlroots backend (properties) ---
out=$(cast_call)
printf '%s\n' "$out" | emit cast_line

# --- the portal frontend environment: the Rust collector reads environ on stdin ---
# The helper is a small static Rust binary on a read-only FAT drive attached to this VM
# (test/portals.py); it reads NUL-delimited records directly and emits only XDG_CONFIG_DIRS.
# No other environment record reaches stdout, stdout logs or process arguments.
mkdir -p /mnt/portals-helper
helper=/mnt/portals-helper/os-env-collector
mounted=no
for dev in /dev/vda1 /dev/vdb1 /dev/vdc1 /dev/vda /dev/vdb /dev/vdc; do
	[ -b "$dev" ] || continue
	if mount -t vfat -o ro,umask=022 "$dev" /mnt/portals-helper 2>/dev/null; then
		if [ -f "$helper" ]; then mounted=yes; break; fi
		umount /mnt/portals-helper 2>/dev/null
	fi
done
say helper_mounted "$mounted"
if [ "$mounted" = yes ]; then
	out=$(for p in $(pgrep -f '^/usr/libexec/xdg-desktop-portal$' 2>/dev/null); do "$helper" < "/proc/$p/environ" 2>/dev/null; done)
	printf '%s\n' "$out" | emit frontend_config_dirs
fi

# --- negative control: without the wlr backend registration the read finds no backend ---
mv /usr/share/xdg-desktop-portal/portals/wlr.portal /tmp/wlr.portal.held
pkill -f xdg-desktop-portal 2>/dev/null
sleep 1
out=$(cast_call)
printf '%s\n' "$out" | emit cast_no_backend_line
mv /tmp/wlr.portal.held /usr/share/xdg-desktop-portal/portals/wlr.portal
pkill -f xdg-desktop-portal 2>/dev/null
sleep 1
out=$(cast_call)
printf '%s\n' "$out" | emit cast_restored_line

# --- Done-check: a link opens with the Chromium stand-in handler ---
cat > /usr/local/bin/chromium <<'EOS'
#!/bin/sh
echo "$@" >> /tmp/chromium.opened
EOS
chmod 755 /usr/local/bin/chromium
mkdir -p /usr/local/share/applications
cat > /usr/local/share/applications/chromium.desktop <<'EOD'
[Desktop Entry]
Type=Application
Name=Chromium
Exec=/usr/local/bin/chromium %u
MimeType=x-scheme-handler/http;x-scheme-handler/https;
EOD
rm -f /tmp/chromium.opened
out=$(in_session <<'EOS'
xdg-mime default chromium.desktop x-scheme-handler/http x-scheme-handler/https
xdg-open https://portal.example.test/
echo "OPENED=$?"
EOS
)
printf '%s\n' "$out" | emit xdg_open_line
i=0
while [ "$i" -lt 15 ]; do
	[ -s /tmp/chromium.opened ] && break
	i=$((i + 1))
	sleep 1
done
say chromium_poll_done yes
emit_file chromium_opened /tmp/chromium.opened

# --- ScreenCast.CreateSession: raw output (request path, rc and frontend identity) ---
out=$(in_session <<'EOS'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
frontend_pids() {
  for p in $(pgrep -f '^/usr/libexec/xdg-desktop-portal$'); do
    [ "$(readlink /proc/$p/exe 2>/dev/null)" = /usr/libexec/xdg-desktop-portal ] || continue
    case "$(cat /proc/$p/comm 2>/dev/null)" in xdg-desktop-por*) echo "$p" ;; esac
  done
}
PRE=$(frontend_pids)
echo "PRE_FRONTEND=$PRE"
[ -n "$PRE" ] && echo "PRE_EXE=$(readlink /proc/$PRE/exe) PRE_COMM=$(cat /proc/$PRE/comm)" 2>/dev/null
gdbus call --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop --method org.freedesktop.portal.ScreenCast.CreateSession "{'handle_token': <'t084'>, 'session_handle_token': <'s084'>}" 2>&1
echo "CREATERC=$?"
i=0; until [ "$(frontend_pids)" = "$PRE" ]; do i=$((i + 1)); [ $i -lt 5 ] || break; sleep 1; done
POST=$(frontend_pids)
echo "POST_FRONTEND=$POST"
[ -n "$POST" ] && echo "POST_EXE=$(readlink /proc/$POST/exe) POST_COMM=$(cat /proc/$POST/comm)" 2>/dev/null
EOS
)
printf '%s\n' "$out" | emit create_out

# --- the logout: poll up to 20 s, then emit the raw surviving daemon lines ---
in_session <<'EOS'
swaymsg exit
EOS
any_audio() { pgrep -x pipewire >/dev/null || pgrep -x wireplumber >/dev/null || pgrep -x pipewire-pulse >/dev/null; }
wait_audio() {
	_n=$1 _i=0
	while any_audio; do
		_i=$((_i + 1))
		[ "$_i" -lt "$_n" ] || break
		sleep 1
	done
	pgrep -l -x pipewire
	pgrep -l -x wireplumber
	pgrep -l -x pipewire-pulse
	true
}
wait_audio 20 > /tmp/audio.after
say logout_wait_done yes
emit_file logout_survivor /tmp/audio.after

# --- safe fixture: a surviving pipewire-pulse must appear in the raw survivors ---
cp /bin/udevadm /tmp/pipewire-pulse
/tmp/pipewire-pulse monitor --kernel </dev/null >/dev/null 2>&1 &
echo $! > /tmp/pipewire-pulse.pid
sleep 1
wait_audio 2 > /tmp/audio.fixture
say fixture_wait_done yes
emit_file fixture_survivor /tmp/audio.fixture
kill "$(cat /tmp/pipewire-pulse.pid 2>/dev/null)" 2>/dev/null
pkill -x pipewire-pulse 2>/dev/null
rm -f /tmp/pipewire-pulse /tmp/pipewire-pulse.pid
say end yes
