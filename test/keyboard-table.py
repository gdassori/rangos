"""The table of keyboard layouts against the two packages it names (F95, test/keyboard-table.sh):
keyboard-table.py <layouts> <os-data-init>. Reads the console maps of kbd-bkeymaps as the
kernel does, and asks libxkbcommon for the keys of the xkb layouts, as sway does.
"""
import ctypes
import gzip
import os
import re
import struct
import sys

X = ctypes.CDLL("libxkbcommon.so.0")


class Names(ctypes.Structure):
    _fields_ = [(n, ctypes.c_char_p) for n in ("rules", "model", "layout", "variant", "options")]


P, U = ctypes.c_void_p, ctypes.c_uint32
for name, result, arguments in (
    ("xkb_context_new", P, [ctypes.c_int]),
    ("xkb_context_set_log_level", None, [P, ctypes.c_int]),
    ("xkb_keymap_new_from_names", P, [P, ctypes.POINTER(Names), ctypes.c_int]),
    ("xkb_state_new", P, [P]),
    ("xkb_state_update_key", ctypes.c_int, [P, U, ctypes.c_int]),
    ("xkb_state_key_get_one_sym", U, [P, U]),
    ("xkb_keysym_to_utf32", U, [U]),
    ("xkb_keysym_get_name", ctypes.c_int, [U, ctypes.c_char_p, ctypes.c_size_t]),
):
    getattr(X, name).restype, getattr(X, name).argtypes = result, arguments
CONTEXT = X.xkb_context_new(0)
X.xkb_context_set_log_level(CONTEXT, 10)

# The keys that write, by the kernel's code; xkb counts from 8. The last three are only on
# some keyboards: next to the left shift, next to the right one, and the yen key.
KEYS = [*range(2, 14), *range(16, 28), *range(30, 42), *range(43, 54), 57, 86, 89, 124]
SHIFT, ALTGR = 1, 2  # the bits of a level: plain, shift, AltGr, both
# The kernel's dead keys, in its order, as xkb calls them (ret_diacr of keyboard.c).
DEAD = """grave acute circumflex tilde diaeresis cedilla macron breve abovedot abovering doubleacute caron ogonek
iota voiced_sound semivoiced_sound belowdot hook horn stroke abovecomma abovereversedcomma doublegrave invertedbreve
belowcomma currency greek""".split()
# What a dead key and a space give, on both sides.
WITH_SPACE = {"dead_circumflex": "^", "dead_grave": "`", "dead_tilde": "~"}


def desktop(layout, variant):
    """{(level, key): character, name of a dead key, or ''}, or None: there is none."""
    keymap = X.xkb_keymap_new_from_names(CONTEXT, ctypes.byref(Names(b"evdev", b"pc105", layout.encode(), variant.encode(), b"")), 0)
    if not keymap:
        return None
    got = {}
    for level in range(4):
        state = X.xkb_state_new(keymap)
        for bit, code in ((SHIFT, 42), (ALTGR, 100)):
            if level & bit:
                X.xkb_state_update_key(state, code + 8, 1)
        for key in KEYS:
            sym = X.xkb_state_key_get_one_sym(state, key + 8)
            called = ctypes.create_string_buffer(64)
            X.xkb_keysym_get_name(sym, called, 64)
            code = X.xkb_keysym_to_utf32(sym)
            called = called.value.decode()
            got[level, key] = called if called.startswith("dead_") else chr(code) if code >= 32 and code != 127 else ""
    return got


def console(path):
    """The same of a console map: "bkeymap", 256 flags, and for each flag 128 values."""
    data = gzip.open(path).read()
    if data[:7] != b"bkeymap":
        return None
    tables, at = {}, 263
    for level in range(256):
        if data[7 + level]:
            tables[level] = struct.unpack("<128H", data[at : at + 256])
            at += 256
    got = {}
    for level in range(4):
        for key in KEYS:
            value = tables[level][key] ^ 0xF000 if level in tables else 0xF200
            kind, low = (value >> 8) - 0xF0, value & 0xFF
            if kind < 0:
                got[level, key] = chr(value)  # beyond Latin-1
            elif kind in (0, 11):  # KT_LATIN, KT_LETTER
                got[level, key] = chr(low) if low >= 32 and low != 127 else ""
            elif kind in (4, 13):  # KT_DEAD, KT_DEAD2
                got[level, key] = "dead_" + DEAD[low]
            else:
                got[level, key] = ""
    return got


def main(table, data_init):
    failed = False

    def check(what, wrong):
        nonlocal failed
        failed |= bool(wrong)
        print(f"FAIL - {what}: {wrong}" if wrong else f"ok   - {what}")

    with open(table, encoding="utf-8") as f:
        rows = [line.rstrip("\n").split("\t") for line in f if not line.startswith("#")]
    check("the table has five fields in each line", [r for r in rows if len(r) != 5 or not all(r)])
    names = [r[0] for r in rows]
    check(f"{len(rows)} layouts, each name once and a plain word, us first",
          [n for n in names if names.count(n) > 1 or not re.fullmatch(r"[a-z]+(-[a-z]+)*", n)] or names[0] != "us")
    recovery = re.search(r"^alphabet=(\S+)$", open(data_init, encoding="utf-8").read(), re.M).group(1)

    none, plain, lacking, recover, other, altgr = [], [], [], [], [], []
    for name, cmap, layout, variant, _ in rows:
        path = f"/usr/share/bkeymaps/{cmap.partition('-')[0]}/{cmap}.bmap.gz"
        c = console(path) if os.path.exists(path) else None
        x = desktop(layout, "" if variant == "-" else variant)
        if not c or not x:
            none.append(name + (" on the console" if not c else " in xkb"))
            continue
        same = {q: c[q] for q in x if c[q] == x[q]}
        # The package's maps have an apostrophe where xkb has an acute accent that is not dead.
        plain += [(name, *q, c[q], x[q]) for q in x if q[0] < ALTGR and c[q] != x[q] and (c[q], x[q]) != ("'", "\u00b4")]
        reached = {WITH_SPACE.get(v, v) for v in same.values()}
        lacking += [(name, chr(a)) for a in range(32, 127) if chr(a) not in reached]
        recover += [(name, a) for a in recovery if a not in same.values()]
        easy = {v for (level, _), v in same.items() if level < ALTGR}
        hidden = "".join(a for a in recovery if a not in easy)
        if hidden:
            altgr.append(f"{name} {hidden}")
        dead = [WITH_SPACE[v] for v in WITH_SPACE if WITH_SPACE[v] not in same.values()]
        if dead:
            other.append(f"{name} {''.join(sorted(dead))}")
    check("each names a console map and an xkb layout that exist", none)
    check("the same key, alone and with Shift, gives the same character on the console and in the desktop", plain)
    check("every printable character of ASCII can be typed, with the same keys on both", lacking)
    check(f"every character of a recovery key ({len(recovery)}) too, without a dead key", recover)
    print("info - of them, only with AltGr: " + (", ".join(altgr) or "none"))
    print("info - only with a dead key and then Space: " + ", ".join(other))
    return failed


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
