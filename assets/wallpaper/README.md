# Fin wallpaper family

Original vector artwork for the D08.10 desktop, inspired by the rays of a
fighting fish's fin. The artwork contains no wordmark, text, third-party
graphics or fonts. Its quiet central field is intentionally clear for the
launcher; the curves carry no information. High contrast has fewer
curves, a solid accent and no translucent strokes or gradient.

The three SVG masters are resolution-independent. The checked-in 2560×1440
PNG exports are ready for a compositor that reads PNG, and have a combined
budget of 1 MiB. The desktop image has them in `/usr/share/<product id>/wallpaper/`;
the file `rang theme` writes for sway names the one of the active theme, in
fill mode, so that no picture is stretched.

Regenerate the SVG masters with Python 3 (standard library only):

    python3 assets/wallpaper/generate.py

To regenerate the PNGs as well, use Inkscape 1.4:

    python3 assets/wallpaper/generate.py --rasterize

Run the host-side asset check from the repository root:

    python3 test/wallpaper.py

The initial colours are the D08.10 tokens and the high-contrast palette
from the T08.6 work. The test checks the canonical palette once it exists
in the tree. The generator is an authoring tool, not a dependency of the
installed operating system.
