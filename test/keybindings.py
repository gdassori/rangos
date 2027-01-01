#!/usr/bin/env python3
"""Check the keyboard bindings in the shipped sway configuration (D08.9).

The check covers the vendor file, not subscriptions to the running compositor or
personal includes. A new binding syntax must be supported here before it is shipped.
"""
import re
import shlex
import sys
import unittest
from pathlib import Path


ALIASES = {"super": "mod4", "mod": "mod4", "ctrl": "control", "alt": "mod1"}
FLAGS = {"--locked", "--inhibited", "--no-repeat", "--no-warn", "--release"}


def bindings(config):
    variables = {}
    seen = {}
    mode = "default"
    named = False
    for number, line in enumerate(config.splitlines(), 1):
        line = line.strip()
        if line.startswith("#: "):
            named = True
        if not line or line.startswith("#"):
            continue
        parts = line.split(None, 1)
        command = parts[0]
        rest = parts[1] if len(parts) == 2 else ""
        if command not in {"set", "mode", "bindsym", "bindcode", "bindswitch", "bindgesture", "}"}:
            continue
        if command == "}":
            mode = "default"
            continue
        words = shlex.split(rest)
        if command == "set":
            if len(words) >= 2 and words[0].startswith("$"):
                variables[words[0]] = words[1]
            continue
        if command == "mode":
            if words and words[-1] == "{":
                if mode != "default" or len(words) != 2:
                    raise ValueError(f"line {number}: unsupported mode declaration")
                mode = words[0]
            continue
        if command != "bindsym":
            raise ValueError(f"line {number}: unsupported {command}; extend the key check")
        while words and words[0].startswith("--"):
            flag = words.pop(0)
            if flag not in FLAGS:
                raise ValueError(f"line {number}: unsupported binding flag {flag}")
        if len(words) < 2 or not named:
            raise ValueError(f"line {number}: missing binding key, command, or action label")
        key = words[0]
        # Expand variables in the key, not the action. Refuse an unknown variable.
        def expand(match):
            if match[0] not in variables:
                raise ValueError(f"line {number}: unknown binding variable {match[0]}")
            return variables[match[0]]
        key = re.sub(r"\$[\w-]+", expand, key)
        components = key.casefold().split("+")
        if not all(components):
            raise ValueError(f"line {number}: malformed key {key}")
        modifiers = tuple(sorted(ALIASES.get(x, x) for x in components[:-1]))
        if len(set(modifiers)) != len(modifiers):
            raise ValueError(f"line {number}: repeated modifier in {key}")
        if {"mod4", "control", "mod1"}.issubset(modifiers):
            raise ValueError(f"line {number}: reserved Mod+Ctrl+Alt chord")
        identity = (mode, modifiers, components[-1])
        if identity in seen:
            raise ValueError(f"line {number}: duplicate key {key} in {mode} (first line {seen[identity]})")
        seen[identity] = number
    if mode != "default":
        raise ValueError("unclosed binding mode")
    if not seen:
        raise ValueError("no keyboard bindings found")
    return seen


class Fixtures(unittest.TestCase):
    def setUp(self):
        self.base = "set $mod Mod4\n#: Focus\nbindsym $mod+Shift+h focus left\n"

    def test_exact_duplicate(self):
        with self.assertRaisesRegex(ValueError, "duplicate key"):
            bindings(self.base + "bindsym $mod+Shift+h focus right\n")

    def test_order_alias_and_flag(self):
        with self.assertRaisesRegex(ValueError, "duplicate key"):
            bindings(self.base + "bindsym\t--locked Shift+Super+H focus right\n")

    def test_mode_is_a_separate_scope(self):
        self.assertEqual(len(bindings(self.base + 'mode "resize" {\n bindsym $mod+Shift+h resize shrink width\n}\n')), 2)

    def test_duplicate_in_mode(self):
        with self.assertRaisesRegex(ValueError, "duplicate key"):
            bindings(self.base + "mode resize {\n bindsym h resize shrink width\n bindsym h resize grow width\n}\n")

    def test_unsupported_binding(self):
        with self.assertRaisesRegex(ValueError, "unsupported bindcode"):
            bindings(self.base + "bindcode 50 focus right\n")

    def test_reserved_chord(self):
        with self.assertRaisesRegex(ValueError, "reserved"):
            bindings(self.base + "bindsym $mod+Control+Alt+x nop\n")

    def test_empty_config(self):
        with self.assertRaisesRegex(ValueError, "no keyboard bindings"):
            bindings("# nothing\n")


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--self-test":
        unittest.main(argv=[sys.argv[0]])
        return 0
    if len(sys.argv) != 2:
        print("usage: keybindings.py <sway-config> | --self-test", file=sys.stderr)
        return 2
    try:
        table = bindings(Path(sys.argv[1]).read_text())
    except (OSError, ValueError) as error:
        print(f"FAIL - {error}", file=sys.stderr)
        return 1
    print(f"ok   - {len(table)} keyboard bindings, no duplicate chord within a mode")
    return 0


if __name__ == "__main__":
    sys.exit(main())
