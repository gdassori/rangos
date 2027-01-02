#!/usr/bin/env python3
"""Check the D08.10 wallpaper assets without third-party Python packages.

The generator (assets/wallpaper/generator, Rust) has its own unit tests and compares the
checked-in files with what it writes: ./build.sh wallpaper, called here. WALLPAPER_CHECK=<a
built generator> runs that program's --check instead, where there is no container.
"""

import configparser
import importlib.util
import os
import pathlib
import subprocess
import sys
import xml.etree.ElementTree as ET

ROOT = pathlib.Path(__file__).resolve().parents[1]
ASSETS = ROOT / "assets" / "wallpaper"
NS = {"svg": "http://www.w3.org/2000/svg"}
THEMES = ("os-dark", "os-light", "high-contrast")
DISCS = 14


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
    tool = os.environ.get("WALLPAPER_CHECK")
    command = [tool, "--check", str(ROOT)] if tool else [str(ROOT / "build.sh"), "wallpaper"]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    require(done.returncode == 0, "the generator's tests or its --check failed:\n" + done.stdout[-3000:])
    print("ok   - the generator's own tests pass and every file is what it writes" if not tool
          else "ok   - every file is what the generator writes")
    png = load("check_png", ROOT / "test" / "check-png.py")
    canonical = ROOT / "cli" / "data" / "theme.palette"
    palette = configparser.ConfigParser(interpolation=None)
    palette.read(canonical, encoding="utf-8")
    total = 0

    for theme in THEMES:
        bg, accent, ink = (palette[theme][key] for key in ("background", "accent", "foreground"))

        svg = ASSETS / f"{theme}.svg"
        root = ET.parse(svg).getroot()
        require(root.attrib.get("viewBox") == "0 0 2560 1440", f"{theme}: viewBox")
        require(root.find("svg:rect", NS).attrib.get("fill") == bg, f"{theme}: background")
        circles = root.findall("svg:circle", NS)
        discs = [c for c in circles if float(c.attrib["r"]) >= 50]
        require(len(discs) == DISCS, f"{theme}: {len(discs)} discs, not {DISCS}")
        eggs = [c for c in circles if c.attrib.get("fill") == accent]
        require(len(eggs) == 6, f"{theme}: {len(eggs)} eggs in the accent, not 6")
        require(not root.findall(".//svg:stop", NS) and not root.findall(".//*[@opacity]"),
                f"{theme}: a gradient or a translucent shape")
        if theme == "high-contrast":
            colors = {e.attrib[k] for e in root.iter() for k in ("fill", "stroke") if e.attrib.get(k, "none") != "none"}
            require(colors == {bg, accent, ink}, f"{theme}: colours other than the three tokens: {sorted(colors)}")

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
            require(pixels[start:start + len(row)] == row, f"{theme}: a shape crosses the central safe area")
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
