#!/usr/bin/env python3
"""Render the original D08.10 fin wallpaper family without runtime dependencies."""

from __future__ import annotations

import argparse
import pathlib
import subprocess

HERE = pathlib.Path(__file__).resolve().parent
WIDTH, HEIGHT = 2560, 1440
# D08.10 values; keep in sync with the canonical T08.6 palette when it lands.
THEMES = {
    "os-dark": ("#14161b", "#6fb1ff", "#b3a4ff", "#f08bd8"),
    "os-light": ("#f6f7f9", "#0b4a94", "#4a35b5", "#8f1f7c"),
    "high-contrast": ("#000000", "#99ccff", "#99ccff", "#99ccff"),
}


def artwork(name: str) -> str:
    """Return a self-contained, resolution-independent vector master."""
    bg, accent, middle, end = THEMES[name]
    solid = name == "high-contrast"
    paint = accent if solid else "url(#fin)"
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}">',
        f'  <title>Fin — {name}</title>',
        '  <desc>A quiet field framed by thin, sweeping fin curves. The central launcher area is clear.</desc>',
    ]
    if not solid:
        lines.extend([
            '  <defs>',
            '    <linearGradient id="fin" gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="2560" y2="1440">',
            f'      <stop offset="0" stop-color="{accent}"/>',
            f'      <stop offset="0.55" stop-color="{middle}"/>',
            f'      <stop offset="1" stop-color="{end}"/>',
            '    </linearGradient>',
            '  </defs>',
        ])
    lines.append(f'  <rect width="{WIDTH}" height="{HEIGHT}" fill="{bg}"/>')
    lines.append(f'  <g fill="none" stroke="{paint}" stroke-linecap="round">')
    # The curves are deliberately confined to the perimeter. Their spacing
    # tightens at the tips, like the rays of an unfurled fin.
    for i in range(0, 12, 3 if solid else 1):
        alpha = 1 if solid else round(0.13 + 0.036 * i, 3)
        width = 3 if solid else (2.3 if i in (0, 11) else 1.5)
        path = (
            f'M {2780 + 5*i} {-180 + 54*i} '
            f'C {2300 + 11*i} {65 + 31*i}, {2445 - 8*i} {440 + 38*i}, '
            f'{2220 + 13*i} {785 + 20*i} '
            f'S {1710 + 32*i} {1300 + 9*i}, {1010 + 69*i} 1510'
        )
        lines.append(f'    <path d="{path}" stroke-width="{width}" opacity="{alpha}"/>')
    for i in range(0, 8, 3 if solid else 1):
        alpha = 1 if solid else round(0.11 + 0.025 * i, 3)
        width = 2 if solid else 1.4
        path = (
            f'M {-120 - 8*i} {130 + 62*i} '
            f'C {290 + 14*i} {205 + 54*i}, {420 + 11*i} {480 + 30*i}, '
            f'{345 + 15*i} {740 + 35*i} '
            f'S {10 + 19*i} {1120 + 30*i}, {185 + 28*i} 1510'
        )
        lines.append(f'    <path d="{path}" stroke-width="{width}" opacity="{alpha}"/>')
    lines.extend(["  </g>", "</svg>"])
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rasterize", action="store_true", help="Export PNGs using Inkscape")
    parser.add_argument("--output", type=pathlib.Path, default=HERE)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    for name in THEMES:
        svg = args.output / f"{name}.svg"
        svg.write_text(artwork(name), encoding="utf-8")
        if args.rasterize:
            subprocess.run(
                ["inkscape", str(svg), "--export-type=png", f"--export-filename={svg.with_suffix('.png')}",
                 f"--export-width={WIDTH}", f"--export-height={HEIGHT}"],
                check=True,
            )


if __name__ == "__main__":
    main()
