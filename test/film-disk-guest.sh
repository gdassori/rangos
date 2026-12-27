# Not run by itself: the part of the DESKTOP=1 test disk (test/mkinstalled.sh) that the film
# of a run needs (F80, test/film_record.py). Runs in the live guest that has just installed
# the disk, with its root at /mnt, as root; film_home (the home of the user, below
# /mnt), film_views (the directory of its views) and DEFAULT_USER are set.
#
# What it writes is what the desktop set of the product will bring one day and does not yet
# (T08.3, the desktop session): it is on this disk only, and the page of a run says so.
#   - keys and colours of sway and foot, from plan/design/08-session-ui.md: the table of
#     D08.9 (only the rows the film uses, and their neighbours), the palette of D08.7 and
#     D08.10, the launcher in a floating terminal as D08.4 has it until it has a window of
#     its own;
#   - the environment sway needs from a login on the console, but for XDG_RUNTIME_DIR, which
#     the login gives (the script `session-sway` will give the rest, D08.3);
#   - two views in the directory of the user's views, copied there by test/mkinstalled.sh:
#     the system ships none yet;
#   - eudev, which tells sway of the keyboard and the mouse (T03.9 brings it with its
#     services). Here film-start.sh starts it, and only in the boot that is filmed: its
#     service files stay off the disk, so the boot of the smoke test is as it was.
# The login is the installer's own (T08.1), and it gives a shell. When it starts the session
# itself, the profile script below goes, and so does the typed `sway` in test/film_record.py
# (login).

# If the mirror cannot give the package, the smoke test runs all the same; there is no film.
timeout 180 apk --root /mnt --keys-dir /etc/apk/keys --no-cache add eudev '!udev-init-scripts-openrc' ||
	echo "mkinstalled: eudev could not be installed: there will be no film of this disk"
# seatd gives the screen and the input devices to the members of its group.
chroot /mnt addgroup "$DEFAULT_USER" seat

mkdir -p "$film_home/.config/sway" "$film_home/.config/foot" "$film_views"
cat > "$film_home/.config/sway/config" <<'FILMSWAY'
# Test disk only (test/film-disk-guest.sh): keys of D08.9, colours of D08.7 and D08.10.
set $mod Mod4
set $terminal foot 2>/dev/null
set $launcher foot --app-id=os.launcher --title=launcher --window-size-chars=80x24 rang launcher 2>/dev/null

output * bg #14161b solid_color
xwayland disable
font pango:DejaVu Sans Mono 11
default_border pixel 2
default_floating_border pixel 2
gaps inner 8
#                       border  back    text    mark    child border
client.focused          #6fb1ff #252a35 #d8dee9 #6fb1ff #6fb1ff
client.focused_inactive #39404e #1b1e25 #a9b4c6 #39404e #39404e
client.unfocused        #39404e #1b1e25 #a9b4c6 #39404e #39404e

# Input defaults of D08.3.
input * {
	repeat_delay 300
	repeat_rate 40
	tap enabled
	natural_scroll enabled
	dwt enabled
}
# A mouse wheel turns the way it always did.
input type:pointer natural_scroll disabled

# The launcher, shown and hidden with its key.
for_window [app_id="os.launcher"] floating enable, move position center
bindsym $mod+d exec swaymsg '[app_id="os.launcher"] kill' >/dev/null 2>&1 || exec $launcher
# The browser: no key of D08.9 opens it, and the launcher does not start graphical programs
# yet (T08.18).
bindsym $mod+i exec chromium >/dev/null 2>&1

bindsym $mod+Return exec $terminal
bindsym $mod+Shift+q kill
bindsym $mod+h focus left
bindsym $mod+j focus down
bindsym $mod+k focus up
bindsym $mod+l focus right
bindsym $mod+Left focus left
bindsym $mod+Down focus down
bindsym $mod+Up focus up
bindsym $mod+Right focus right
bindsym $mod+1 workspace number 1
bindsym $mod+2 workspace number 2
bindsym $mod+3 workspace number 3
bindsym $mod+Shift+1 move container to workspace number 1
bindsym $mod+Shift+2 move container to workspace number 2
bindsym $mod+Shift+3 move container to workspace number 3
bindsym $mod+b splith
bindsym $mod+v splitv
bindsym $mod+w layout tabbed
bindsym $mod+e layout toggle split
bindsym $mod+f fullscreen
bindsym $mod+Shift+space floating toggle
bindsym $mod+Shift+e exec swaynag --edge bottom --font 'DejaVu Sans Mono 12' --background 1b1e25 --text d8dee9 --button-text d8dee9 --button-background 252a35 --border 6fb1ff --border-bottom 6fb1ff -m 'Leave the session?' -Z 'Leave' 'swaymsg exit >/dev/null 2>&1' -s 'Stay'

# D08.3: the session starts with the launcher shown.
exec $launcher
FILMSWAY

cat > "$film_home/.config/foot/foot.ini" <<'FILMFOOT'
# Test disk only (test/film-disk-guest.sh): D08.4 and D08.7.
font=DejaVu Sans Mono:pixelsize=17
pad=10x8
login-shell=yes

[colors-dark]
background=14161b
foreground=d8dee9
regular0=1b1e25
regular1=ff6b6b
regular2=8fd19e
regular3=f2c94c
regular4=6fb1ff
regular5=b3a4ff
regular6=7fd3dc
regular7=d8dee9
bright0=39404e
bright1=ff6b6b
bright2=8fd19e
bright3=f2c94c
bright4=6fb1ff
bright5=f08bd8
bright6=7fd3dc
bright7=ffffff
# Text drawn dim: the muted text of D08.10, 8.6:1 on this ground (foot's own is 5.9:1).
dim7=a9b4c6
FILMFOOT

cat > /mnt/etc/profile.d/film-session.sh <<'FILMPROFILE'
# Test disk only (test/film-disk-guest.sh): what a login on the console needs to start sway.
if [ "$(tty)" = /dev/tty1 ]; then
	export XDG_SESSION_TYPE=wayland XDG_CURRENT_DESKTOP=sway
	export WLR_RENDERER=pixman # no 3D in the virtual machine: drawn in software
fi
FILMPROFILE

# The shell of the login is on the screen before the last services have started, and with the
# console on the screen, which only this boot has (test/qemu.py, screen), what those say would
# be written over its prompt. T02.19 puts the console of an install there and has to settle it.
for s in seatd local; do
	cat >> "/mnt/etc/conf.d/$s" <<'FILMQUIET'

# Test disk only (test/film-disk-guest.sh).
if grep -qw os.film=1 /proc/cmdline; then export EINFO_QUIET=yes; fi
FILMQUIET
done

mkdir -p /mnt/etc/chromium
# No first-run page and no question about the default browser.
echo 'CHROMIUM_FLAGS="$CHROMIUM_FLAGS --ozone-platform=wayland --no-first-run --no-default-browser-check"' \
	> /mnt/etc/chromium/film.conf

cat > /mnt/usr/local/bin/film-start.sh <<'FILMSTART'
#!/bin/sh
# Test disk only: run by /etc/local.d/report.start in the boot that is filmed (os.film=1 on
# the kernel command line). Prints nothing on the screen; /run/film-ready is there when it is
# done, and test/film_record.py starts sway after that.
exec >/dev/null 2>&1
udevd --daemon
udevadm trigger --action=add
udevadm settle --timeout=10
: > /run/film-ready
FILMSTART
chmod +x /mnt/usr/local/bin/film-start.sh
