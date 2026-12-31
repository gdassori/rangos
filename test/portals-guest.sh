#!/bin/sh
# T08.4, D08.6: the guest half of the portals and boxed-apps test. test/portals.py boots
# the desktop image (with its GPU) and sends this script to the root shell on the serial
# line; the script only runs the session and the probes, emitting PORTALS|key=value lines.
# Every assertion is made by the Rust checker test/portals-check.rs, which test/portals.sh
# runs over the transcript (the same split as T04.14's test/rescue.sh).
#
# @USER@ and @ID@ are replaced by test/portals.py from recipe.conf.
set -u
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
USER_NAME=@USER@
PRODUCT=@ID@
LOG=/home/$USER_NAME/.local/state/$PRODUCT/sway.log

say() { printf 'PORTALS|%s=%s\n' "$1" "$2"; }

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

frontend_pids() {
	for p in $(pgrep -f '^/usr/libexec/xdg-desktop-portal$'); do
		[ "$(readlink /proc/$p/exe 2>/dev/null)" = /usr/libexec/xdg-desktop-portal ] || continue
		case "$(cat /proc/$p/comm 2>/dev/null)" in xdg-desktop-por*) echo "$p" ;; esac
	done
}

cast_call() {
	in_session <<'EOS'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
busctl --user get-property org.freedesktop.portal.Desktop /org/freedesktop/portal/desktop org.freedesktop.portal.ScreenCast AvailableCursorModes 2>&1
echo "CALLRC=$?"
EOS
}

rc_of() { printf '%s\n' "$1" | sed -n 's/^CALLRC=//p' | tail -n 1; }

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

# --- static configuration inside the image (Done-check) ---
conf=$(cat "/usr/share/$PRODUCT/xdg/xdg-desktop-portal/portals.conf" 2>/dev/null)
if printf '%s\n' "$conf" | grep -qx 'org.freedesktop.impl.portal.ScreenCast=wlr'; then say conf_screencast yes; else say conf_screencast no; fi
if printf '%s\n' "$conf" | grep -qx 'org.freedesktop.impl.portal.Screenshot=wlr'; then say conf_screenshot yes; else say conf_screenshot no; fi

# --- PipeWire and pipewire-pulse in the session ---
out=$(in_session <<'EOS'
pw-cli ls Node
EOS
)
if printf '%s\n' "$out" | grep -q 'PipeWire:Interface:Node'; then say pw_nodes yes; else say pw_nodes no; fi
if printf '%s\n' "$out" | grep -q 'Dummy-Driver'; then say pw_driver yes; else say pw_driver no; fi
out=$(in_session <<'EOS'
test -S $XDG_RUNTIME_DIR/pulse/native && echo THERE
EOS
)
if [ "$(printf '%s' "$out" | tr -d '[:space:]')" = THERE ]; then say pulse_socket yes; else say pulse_socket no; fi

# --- the frontend's interfaces: ScreenCast registered, Screenshot absent without Access ---
out=$(in_session <<'EOS'
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
gdbus introspect --session --dest org.freedesktop.portal.Desktop --object-path /org/freedesktop/portal/desktop 2>&1 | grep -E '^  interface org.freedesktop.portal.(ScreenCast|Screenshot)'
EOS
)
if printf '%s\n' "$out" | grep -q 'org.freedesktop.portal.ScreenCast'; then say frontend_screencast yes; else say frontend_screencast no; fi
if printf '%s\n' "$out" | grep -q 'org.freedesktop.portal.Screenshot'; then say frontend_screenshot present; else say frontend_screenshot absent; fi

# --- Done-check: the ScreenCast portal answers through the wlroots backend (properties) ---
out=$(cast_call)
say cast_rc "$(rc_of "$out")"

# --- the portal frontend has the product's configuration directory first ---
out=$(in_session <<'EOS'
cats=$(pgrep -f '^/usr/libexec/xdg-desktop-portal$' 2>/dev/null)
for p in $cats; do
  [ "$(readlink /proc/$p/exe 2>/dev/null)" = /usr/libexec/xdg-desktop-portal ] || continue
  case "$(cat /proc/$p/comm 2>/dev/null)" in xdg-desktop-por*) echo "$p" ;; esac
done | while read -r p; do tr '\0' '\n' < /proc/$p/environ; done | grep -E '^XDG_CONFIG_DIRS=' | head -n 1
EOS
)
say frontend_config_dirs "$(printf '%s\n' "$out" | head -n 1)"

# --- negative control: without the wlr backend registration the read finds no backend ---
mv /usr/share/xdg-desktop-portal/portals/wlr.portal /tmp/wlr.portal.held
pkill -f xdg-desktop-portal 2>/dev/null
sleep 1
out=$(cast_call)
say cast_no_backend_rc "$(rc_of "$out")"
mv /tmp/wlr.portal.held /usr/share/xdg-desktop-portal/portals/wlr.portal
pkill -f xdg-desktop-portal 2>/dev/null
sleep 1
out=$(cast_call)
say cast_restored_rc "$(rc_of "$out")"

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
xdg-mime default chromium.desktop x-scheme-handler/http x-scheme-handler/https; xdg-open https://portal.example.test/; echo OPENED=$?
EOS
)
say xdg_open_rc "$(printf '%s\n' "$out" | sed -n 's/^OPENED=//p' | tail -n 1)"
i=0
seen=no
while [ "$i" -lt 15 ]; do
	grep -q 'https://portal.example.test/' /tmp/chromium.opened 2>/dev/null && { seen=yes; break; }
	i=$((i + 1))
	sleep 1
done
say chromium_seen "$seen"
say chromium_opened "$(cat /tmp/chromium.opened 2>/dev/null | tail -n 1)"

# --- ScreenCast.CreateSession: request initiation and unchanged frontend PID ---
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
say create_rc "$(printf '%s\n' "$out" | sed -n 's/^CREATERC=//p' | tail -n 1)"
if printf '%s\n' "$out" | grep -q '/org/freedesktop/portal/desktop/request/'; then say create_request yes; else say create_request no; fi
say pre_frontend "$(printf '%s\n' "$out" | sed -n 's/^PRE_FRONTEND=//p' | head -n 1)"
say post_frontend "$(printf '%s\n' "$out" | sed -n 's/^POST_FRONTEND=//p' | head -n 1)"
preline=$(printf '%s\n' "$out" | grep '^PRE_EXE=' | head -n 1)
postline=$(printf '%s\n' "$out" | grep '^POST_EXE=' | head -n 1)
say pre_exe "$(printf '%s' "${preline#PRE_EXE=}" | cut -d' ' -f1)"
say pre_comm "$(printf '%s' "${preline#*PRE_COMM=}")"
say post_exe "$(printf '%s' "${postline#POST_EXE=}" | cut -d' ' -f1)"
say post_comm "$(printf '%s' "${postline#*POST_COMM=}")"

# --- the logout ends PipeWire, WirePlumber and pipewire-pulse with the session ---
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
	if any_audio; then
		echo TIMEOUT
		pgrep -l -x pipewire
		pgrep -l -x wireplumber
		pgrep -l -x pipewire-pulse
	else
		echo LOOKED
	fi
}
gone=$(wait_audio 20)
say logout_status "$(printf '%s\n' "$gone" | head -n 1)"
say logout_survivors "$(printf '%s\n' "$gone" | tail -n +2 | tr '\n' ';')"

# --- safe fixture: a surviving pipewire-pulse must be reported as TIMEOUT, not LOOKED ---
cp /bin/udevadm /tmp/pipewire-pulse
/tmp/pipewire-pulse monitor --kernel </dev/null >/dev/null 2>&1 &
echo $! > /tmp/pipewire-pulse.pid
sleep 1
fixture=$(wait_audio 2)
say fixture_status "$(printf '%s\n' "$fixture" | head -n 1)"
say fixture_survivors "$(printf '%s\n' "$fixture" | tail -n +2 | tr '\n' ';')"
kill "$(cat /tmp/pipewire-pulse.pid 2>/dev/null)" 2>/dev/null
pkill -x pipewire-pulse 2>/dev/null
rm -f /tmp/pipewire-pulse /tmp/pipewire-pulse.pid
say end yes
