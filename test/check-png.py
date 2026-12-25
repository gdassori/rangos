#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""T10.13: checks a grim screenshot PNG without PIL (zlib + struct only) - decodes IHDR +
IDAT, verifies the exact width/height, and counts distinct colours in a stride-sampled
subset of pixels, so an all-one-colour (blank) capture fails even though the file itself
decodes fine.
Usage: check-png.py <file.png> <expected_w> <expected_h> [min_colors]
Only 8-bit RGB/RGBA PNGs are supported (what grim produces); anything else is a FAIL.
"""
import struct
import sys
import zlib


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def read_png(path):
    with open(path, "rb") as f:
        data = f.read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG (bad signature)")
    pos = 8
    idat = b""
    width = height = bitdepth = colortype = None
    while pos < len(data):
        length, = struct.unpack(">I", data[pos:pos + 4])
        ctype = data[pos + 4:pos + 8]
        cdata = data[pos + 8:pos + 8 + length]
        if ctype == b"IHDR":
            width, height, bitdepth, colortype = struct.unpack(">IIBB", cdata[:10])
        elif ctype == b"IDAT":
            idat += cdata
        elif ctype == b"IEND":
            break
        pos += 8 + length + 4
    if width is None:
        raise ValueError("no IHDR chunk")
    if bitdepth != 8 or colortype not in (2, 6):
        raise ValueError(f"unsupported PNG (bitdepth={bitdepth}, colortype={colortype}); "
                          "expected 8-bit RGB/RGBA (grim's own output)")
    bpp = 3 if colortype == 2 else 4
    raw = zlib.decompress(idat)
    stride = width * bpp
    out = bytearray(height * stride)
    pos = 0
    prev = bytearray(stride)
    for y in range(height):
        ftype = raw[pos]
        pos += 1
        line = bytearray(raw[pos:pos + stride])
        pos += stride
        for x in range(stride):
            a = line[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if ftype == 0:
                pass
            elif ftype == 1:
                line[x] = (line[x] + a) & 0xFF
            elif ftype == 2:
                line[x] = (line[x] + b) & 0xFF
            elif ftype == 3:
                line[x] = (line[x] + (a + b) // 2) & 0xFF
            elif ftype == 4:
                line[x] = (line[x] + paeth(a, b, c)) & 0xFF
            else:
                raise ValueError(f"unknown PNG filter type {ftype} on row {y}")
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return width, height, bpp, bytes(out)


def main():
    if len(sys.argv) < 4:
        print("usage: check-png.py <file.png> <expected_w> <expected_h> [min_colors]",
              file=sys.stderr)
        return 2
    path, ew, eh = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    min_colors = int(sys.argv[4]) if len(sys.argv) > 4 else 2
    try:
        w, h, bpp, pixels = read_png(path)
    except Exception as e:
        print(f"FAIL: {path}: cannot decode: {e}", file=sys.stderr)
        return 1
    if (w, h) != (ew, eh):
        print(f"FAIL: {path}: {w}x{h}, expected {ew}x{eh}", file=sys.stderr)
        return 1
    npixels = w * h
    step = max(1, npixels // 20000)  # sample at most ~20000 pixels, no need to walk all of them
    colors = set()
    for i in range(0, npixels, step):
        off = i * bpp
        colors.add(pixels[off:off + 3])  # ignore alpha for the "is it blank" check
        if len(colors) >= min_colors:
            break
    if len(colors) < min_colors:
        print(f"FAIL: {path}: only {len(colors)} distinct colour(s) sampled, looks blank",
              file=sys.stderr)
        return 1
    print(f"OK: {path}: {w}x{h}, >= {len(colors)} distinct colours sampled")
    return 0


sys.exit(main())
