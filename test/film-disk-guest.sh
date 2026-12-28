# Not run by itself: the part of the DESKTOP=1 test disk (test/mkinstalled.sh) that the film
# of a run needs (F80, test/film_record.py). Runs in the live guest that has just installed
# the disk, with its root at /mnt, as root; film_views (the directory of the user's views, below
# /mnt) is set.
#
# The desktop is the one of an installation (T08.22): its session, keys, colours and launcher
# are not touched. What this writes is on this disk only, and the page of a run says so:
#   - the browser is not in the image yet (D02.5): the test installs it, and tells it to ask
#     nothing at its first start;
#   - two views in the directory of the user's views, copied there by test/mkinstalled.sh:
#     the system ships none yet.
mkdir -p "$film_views" /mnt/etc/chromium
# No first-run page and no question about the default browser.
echo 'CHROMIUM_FLAGS="$CHROMIUM_FLAGS --ozone-platform=wayland --no-first-run --no-default-browser-check"' \
	> /mnt/etc/chromium/film.conf

cat > /mnt/usr/local/bin/film-start.sh <<'FILMSTART'
#!/bin/sh
# Test disk only: run by /etc/local.d/report.start in the boot that is filmed (os.film=1 on
# the kernel command line). Prints nothing on the screen. The login waits for it, as for
# every service (F97), so the desktop finds the keyboard and the mouse when it starts.
exec >/dev/null 2>&1
udevadm settle --timeout=10
FILMSTART
chmod +x /mnt/usr/local/bin/film-start.sh
