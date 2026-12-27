#!/usr/bin/env python3
"""Validate the single source of colour against D08.7 and D08.10."""
import argparse
import configparser
import re
from pathlib import Path

THEMES = ("os-dark", "os-light", "high-contrast")
TOKENS = {
    "background", "foreground", "accent", "warning", "error", "success", "card",
    "selected", "hairline", "box_line", "muted", "fin_middle", "fin_end",
}
# On the selected row every text role uses foreground. The fin has no text.
TEXT_PAIRS = [
    (fg, bg) for fg in ("foreground", "muted", "accent", "warning", "error", "success")
    for bg in ("background", "card")
] + [("foreground", "selected")]
BOUNDARY_PAIRS = [("box_line", "background")]


def luminance(colour):
    rgb = [int(colour[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    linear = [v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
              for v in rgb]
    return sum(c * w for c, w in zip(linear, (0.2126, 0.7152, 0.0722)))


def contrast(one, two):
    low, high = sorted((luminance(one), luminance(two)))
    return (high + 0.05) / (low + 0.05)


def read_palette(path):
    palette = configparser.ConfigParser(interpolation=None, strict=True)
    with path.open(encoding="ascii") as file:
        palette.read_file(file)
    if palette.defaults() or set(palette.sections()) != set(THEMES):
        raise ValueError("expected exactly " + ", ".join(THEMES))
    for theme in THEMES:
        if set(palette[theme]) != TOKENS:
            raise ValueError(f"{theme}: missing or unknown token")
        for name, value in palette[theme].items():
            if not re.fullmatch(r"#[0-9a-fA-F]{6}", value):
                raise ValueError(f"{theme}/{name}: expected six-digit sRGB")
    return palette


def check(path):
    try:
        palette = read_palette(path)
    except (OSError, ValueError, configparser.Error) as exc:
        print(f"FAIL - palette: {exc}")
        return 2
    failed = False
    for theme in THEMES:
        for pairs, minimum in ((TEXT_PAIRS, 7.0), (BOUNDARY_PAIRS, 3.0)):
            for fg, bg in pairs:
                ratio = contrast(palette[theme][fg], palette[theme][bg])
                passed = ratio >= minimum
                failed |= not passed
                print(f"{'ok  ' if passed else 'FAIL'} - {theme} {fg}/{bg}: "
                      f"{ratio:.2f}:1 (minimum {minimum:g}:1)")
    return int(failed)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("palette", nargs="?", type=Path,
                        default=Path(__file__).resolve().parents[1] / "cli/data/theme.palette")
    raise SystemExit(check(parser.parse_args().palette))
