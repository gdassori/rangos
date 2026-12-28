#!/usr/bin/env python3
"""Check the D08.10 wallpaper assets without third-party Python packages."""

import configparser
import importlib.util
import pathlib
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[1]
ASSETS = ROOT / "assets" / "wallpaper"
NS = {"svg": "http://www.w3.org/2000/svg"}


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, file)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def check():
    sys.dont_write_bytecode = True
    art = load("wallpaper_generator", ASSETS / "generate.py")
    png = load("check_png", ROOT / "test" / "check-png.py")
    canonical = ROOT / "cli" / "data" / "theme.palette"
    palette = configparser.ConfigParser(interpolation=None)
    if canonical.exists():
        palette.read(canonical, encoding="utf-8")
    total = 0

    require(set(art.THEMES) == {"os-dark", "os-light", "high-contrast"}, "theme set")
    for theme, colors in art.THEMES.items():
        bg, accent, middle, end = colors
        if canonical.exists():
            expected = tuple(palette[theme][key] for key in ("background", "accent", "fin_middle", "fin_end"))
            require(colors == expected, f"{theme}: differs from the canonical palette")

        svg = ASSETS / f"{theme}.svg"
        require(svg.read_text(encoding="utf-8") == art.artwork(theme), f"{theme}: stale SVG")
        root = ET.parse(svg).getroot()
        require(root.attrib.get("viewBox") == "0 0 2560 1440", f"{theme}: viewBox")
        require(root.find("svg:rect", NS).attrib.get("fill") == bg, f"{theme}: background")
        paths = root.findall(".//svg:path", NS)
        require(len(paths) >= 3, f"{theme}: missing curves")
        stops = root.findall(".//svg:stop", NS)
        group = root.find("svg:g", NS)
        if theme == "high-contrast":
            require(not stops and group.attrib.get("stroke") == accent, f"{theme}: gradient or wrong accent")
            require(all(p.attrib.get("opacity") == "1" for p in paths), f"{theme}: translucent curves")
        else:
            require([s.attrib.get("stop-color") for s in stops] == [accent, middle, end],
                    f"{theme}: incorrect fin palette")

        raster = ASSETS / f"{theme}.png"
        total += raster.stat().st_size
        w, h, stride, pixels = png.read_png(raster)
        require((w, h) == (2560, 1440), f"{theme}: incorrect PNG dimensions")
        color = bytes.fromhex(bg.lstrip("#"))
        if stride == 4:
            color += b"\xff"
            require(pixels[3::4] == b"\xff" * (w * h), f"{theme}: transparent pixels")
        row = color * 1280
        # The central 1280×720 area must be entirely clear, not just a
        # single sampled pixel. It covers the launcher at 1x and 1.5x.
        for y in range(360, 1080):
            start = (y * w + 640) * stride
            require(pixels[start:start + len(row)] == row, f"{theme}: curve crosses the central safe area")
        require(any(pixels[i:i + stride] != color for i in range(0, len(pixels), 97 * stride)),
                f"{theme}: blank raster")
        print(f"ok   - {theme}: source, palette, 2560x1440 opaque PNG, centre clear, {raster.stat().st_size} bytes")
    require(total <= 1024 * 1024, f"wallpaper family exceeds 1 MiB: {total}")
    print(f"PASS: wallpaper family ({total} bytes)")


if __name__ == "__main__":
    try:
        check()
    except (OSError, ValueError, KeyError) as error:
        sys.exit(f"FAIL: {error}")
