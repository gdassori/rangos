#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Checks that every local link and image in the generated gh-pages site resolves.

Usage: check.py <site_root>

Scans every *.html file under <site_root> for href="..." and src="..." attributes, skips
external (http(s)://, mailto:) and anchor-only (#...) references, resolves the rest
relative to the HTML file's own directory, and fails if the target is missing.
"""
import glob
import os
import re
import sys

ATTR_RE = re.compile(r'(?:href|src)="([^"]+)"')


def main():
    if len(sys.argv) != 2:
        print(f"usage: {sys.argv[0]} <site_root>", file=sys.stderr)
        return 2
    site_root = sys.argv[1]
    html_files = sorted(glob.glob(os.path.join(site_root, "**", "*.html"), recursive=True))
    if not html_files:
        print(f"check: no *.html files found under {site_root}", file=sys.stderr)
        return 1

    missing = []
    checked = 0
    for page in html_files:
        with open(page, encoding="utf-8") as f:
            content = f.read()
        page_dir = os.path.dirname(page)
        for target in ATTR_RE.findall(content):
            if not target or target.startswith(("http://", "https://", "mailto:", "#")):
                continue
            target_path = target.split("#", 1)[0]
            if not target_path:
                continue
            resolved = os.path.normpath(os.path.join(page_dir, target_path))
            checked += 1
            if not os.path.isfile(resolved):
                missing.append(f"{page}: {target} -> {resolved}")

    if missing:
        print(f"check: {len(missing)} broken local link(s)/image(s):", file=sys.stderr)
        for m in missing:
            print(f"  {m}", file=sys.stderr)
        return 1

    print(f"check: ok, {checked} local link(s)/image(s) across {len(html_files)} page(s)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
