# The wallpapers: the nest of the release

Every release line has a nest of its own, built by the animal of its codename. Betta, the
first line, is the fighting fish: it builds a raft of bubbles at the surface of the water
and keeps its eggs under it.

The picture is that raft, as calm as it can be: fourteen flat discs that touch, grown from the
upper left corner, in three tones from blue to violet; one thin line of light on the larger
discs; one small group of six eggs in the pocket under the raft; two bubbles on their way up.
The rest is the ground colour. The central 1280x720 of the 2560x1440 picture, and the place of
the launcher and of the status line, are empty, so that no text ever sits on a shape. The
artwork is original; it contains no wordmark, text, third-party graphics or fonts, and it
carries no information.

There is one picture for each theme: `os-dark`, `os-light` and `high-contrast`. Every colour
is computed from `cli/data/theme.palette`: the ground is `background`, the discs are `accent`,
`fin_middle` and their middle, mixed into the ground, the eggs are `accent`. There is no
gradient and nothing is translucent. High contrast has outlines in `foreground` on the ground
and the eggs in `accent`, nothing mixed.

The SVG masters are resolution-independent. The checked-in 2560x1440 PNG exports are opaque
8-bit RGB, ready for a compositor that reads PNG, and have a combined budget of 1 MiB. The
desktop image has them in `/usr/share/<product id>/wallpaper/`; the file `rang theme` writes
for sway names the one of the active theme, in fill mode, so that no picture is stretched.

The documentation has the same raft in small at its head: `docs/assets/raft-dark.svg` and
`raft-light.svg`, on the ground of the card they lie on, written and checked by the same
generator (SVG only).

## The generator

`generator/` is a small Rust program without dependencies. It reads the palette, lays the raft
out from the seed of the release (`betta-1.0-clean`), and writes the SVG and the PNG itself:
it needs no browser and no other drawing program. The same source and palette give the same
bytes on every machine; another seed gives another nest. It is an authoring tool, not a part
of the installed operating system.

After a change of the palette or of the generator, write the files anew, from the
repository root:

    cargo run --release --locked --manifest-path assets/wallpaper/generator/Cargo.toml

Run its unit tests and compare the checked-in files with what it writes (`--check`), in the
build container:

    ./build.sh wallpaper

The host-side check of the assets calls that, and looks at the files itself (size, opacity,
the empty centre, the total of 1 MiB):

    python3 test/wallpaper.py
