# /etc/profile.d/keyboard.sh (the build puts it there, the installer copies it): the keyboard
# layout of this system for the desktop (F95). sway takes it from these two variables where
# its configuration names no other; the setting itself is the file in /etc/keymap.
if [ -z "${XKB_DEFAULT_LAYOUT:-}" ]; then
	for keyboard_map in /etc/keymap/*.bmap.gz; do
		if [ -f "$keyboard_map" ]; then
			eval "$(/usr/libexec/os/keyboard env)"
			export XKB_DEFAULT_LAYOUT XKB_DEFAULT_VARIANT
		fi
		break
	done
	unset keyboard_map
fi
