#!/usr/bin/env python3
"""T08.20: the configured launcher policy and the colours the foot skin consumes."""
import configparser
import json
import runpy
import sys
from pathlib import Path


THEMES = ("os-dark", "os-light", "high-contrast")
ROOT = Path(__file__).resolve().parents[1]
CONTRAST = runpy.run_path(str(ROOT / "test/theme-contrast.py"))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def check(log, palette_path, keys_path):
    palette = CONTRAST["read_palette"](palette_path)
    rows = {}
    foot = {theme: [] for theme in THEMES}
    keys = []
    for line in log.splitlines():
        kind, _, value = line.partition(": ")
        if kind in ("DEFAULT", "MOTION", "BAD-ARGS", "BAD-STATE") or kind.startswith(("STATE ", "THEME ")):
            require(kind not in rows, f"duplicate {kind}")
            rows[kind] = json.loads(value)
        elif kind.startswith("FOOT "):
            foot[kind[5:]].append(value)
        elif kind == "KEY":
            keys.append(value)
    require(rows["DEFAULT"]["theme"] == "os-dark" and rows["DEFAULT"]["motion_ms"] == 120,
            "fresh configured defaults")
    require(rows["MOTION"]["motion_ms"] == 0, "motion off is visible in the launcher query")
    require(rows["BAD-ARGS"] == 2 and rows["BAD-STATE"] == 1, "invalid query/state is refused")
    for theme in THEMES:
        state = rows[f"STATE {theme}"]
        require(state == rows[f"THEME {theme}"], f"{theme}: launcher and canonical UI state differ")
        require(state["theme"] == theme and state["motion_ms"] == 0, f"{theme}: policy not persisted")
        high = theme == "high-contrast"
        require(state["gradient"] is (not high) and state["high_contrast"] is high, f"{theme}: gradient policy")
        require(state["palette"] == dict(palette[theme]), f"{theme}: state palette differs from source")
        parser = configparser.ConfigParser(interpolation=None, strict=True)
        parser.read_string("\n".join(foot[theme]))
        colours = parser["colors-dark"]
        rgb = lambda token: palette[theme][token].removeprefix("#")
        for entry, token in (("background", "card"), ("foreground", "foreground"),
                             ("selection-background", "selected"), ("selection-foreground", "foreground"),
                             ("16", "selected"), ("17", "hairline"), ("18", "muted"), ("19", "accent")):
            require(colours[entry] == rgb(token), f"{theme}: foot {entry} must be {token}")
        fin = [colours[str(i)] for i in range(232, 256)]
        require(fin[0] == rgb("accent") and fin[-1] == rgb("fin_end"), f"{theme}: fin endpoints")
        require((len(set(fin)) == 1) if high else (len(set(fin)) > 1), f"{theme}: fin gradient")
        print(f"ok   - {theme}: launcher policy and actual foot palette, including fin")
    require("\n".join(keys) + "\n" == keys_path.read_text(), "desktop launcher key table differs")
    print("ok   - desktop launcher keys match the shipped documentation")
    print("ok   - absent/damaged state and invalid arguments are handled without a silent write")


if __name__ == "__main__":
    try:
        check(Path(sys.argv[1]).read_text(), ROOT / "cli/data/theme.palette", ROOT / "docs/keys-desktop.txt")
    except (OSError, ValueError, KeyError, configparser.Error) as exc:
        print(f"FAIL - launcher look: {exc}", file=sys.stderr)
        raise SystemExit(1)
