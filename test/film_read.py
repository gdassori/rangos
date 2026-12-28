"""Reads the text on a picture of the screen (F80): what the film of a run shows is judged by
what stands on it, not by what a script believes it did. Used by test/film_record.py, which
waits for a text before it types the next key, and by test/ci-film.py, which looks for the
same texts in the finished film; test/film-test.py checks both. Pure python3 stdlib.

A picture is (width, height, pixels), three bytes per pixel. The text the film shows is
drawn in cells of one size: the kernel's console, and a terminal window with a font of fixed
width. Each cell is compared with the glyphs of test/fixtures/film/glyphs.txt: the colour of
more than half of it is the ground, or else the median of its pixels, a pixel nearer to the
colour farthest from it than to the ground is part of the letter, and the glyph with the
fewest pixels that differ is the character. A cell that is like none of them reads as
UNKNOWN. The lines of a box are like `-` and `|`.

The median, and not the commonest colour, because of the encoder (F102): in a frame of the film
a ground of a strong colour is dozens of colours, a few pixels each (the lime of tmux's status
line), and one of the letter may be the commonest. The cell was then read inside out. No
letter covers half of its cell, so the median is a colour of the ground.
"""
import os

GLYPHS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures", "film", "glyphs.txt")
UNKNOWN = "\ufffd"
# The cell of each font of the file: width, height.
CELLS = {"console": (8, 16), "terminal": (10, 19), "launcher": (10, 27)}
# The most pixels in which a cell may differ from its glyph: an eighth of the cell. The
# nearest two glyphs of a font are 1 apart (I and l on the console), so a letter may be read
# as its twin; the texts the film looks for are told apart by whole words.
NEAR = {font: w * h // 8 for font, (w, h) in CELLS.items()}
# A ground and a letter are at least this far apart (sum of the three channels). In a frame of
# the film the encoder leaves traces of the letters next to a plain cell: more is asked there.
# The texts the film looks for are some 400 apart from their ground.
CONTRAST, FILM_CONTRAST = 90, 180


def load_glyphs(path=GLYPHS):
    """{font: [(bits, character)]}; the bold letters are read as the plain ones."""
    fonts = {font: [] for font in CELLS}
    with open(path, encoding="utf-8") as f:
        for line in f:
            if line.startswith("#") or not line.strip():
                continue
            font, code, bits = line.split()
            fonts[font.partition("-")[0]].append((int(bits, 16), chr(int(code, 16))))
    return fonts


class Reader:
    def __init__(self, contrast=CONTRAST):
        self.contrast = contrast
        self.fonts = load_glyphs()
        self.known = {}  # a cell read once is not compared again

    def _cell(self, font, cell):
        got = self.known.get((font, cell))
        if got is not None:
            return got
        pixels = [cell[i : i + 3] for i in range(0, len(cell), 3)]
        counts = {}
        for p in pixels:
            counts[p] = counts.get(p, 0) + 1
        ground = max(counts, key=counts.get)
        if counts[ground] * 2 <= len(pixels):
            ground = bytes(sorted(cell[i::3])[len(pixels) // 2] for i in range(3))
        apart = {p: abs(p[0] - ground[0]) + abs(p[1] - ground[1]) + abs(p[2] - ground[2]) for p in counts}
        most = max(apart.values())
        char = " "
        if most >= self.contrast:
            bits = 0
            for p in pixels:
                bits = bits << 1 | (apart[p] * 2 > most)
            best, char = min(((bits ^ glyph).bit_count(), c) for glyph, c in self.fonts[font])
            if best > NEAR[font]:
                char = UNKNOWN
        if len(self.known) > 200000:
            self.known.clear()
        self.known[(font, cell)] = char
        return char

    def lines(self, picture, font="console", area=None):
        """The rows of text of a picture, blanks at their ends taken off. area: (x, y,
        width, height) of the text in the picture, all of it without one."""
        width, height, pixels = picture
        x0, y0, w, h = area or (0, 0, width, height)
        cw, ch = CELLS[font]
        columns, rows = min(w, width - x0) // cw, min(h, height - y0) // ch
        out = []
        for row in range(rows):
            strips = []
            for y in range(y0 + row * ch, y0 + (row + 1) * ch):
                start = (y * width + x0) * 3
                strips.append(pixels[start : start + columns * cw * 3])
            if all(s == s[:3] * (columns * cw) for s in strips) and len({s[:3] for s in strips}) == 1:
                out.append("")  # one colour: most rows of most pictures
                continue
            out.append("".join(
                self._cell(font, b"".join(s[c * cw * 3 : (c + 1) * cw * 3] for s in strips)) for c in range(columns)
            ).rstrip())
        return out


def last_line(lines):
    """The last row that has something on it."""
    return next((line for line in reversed(lines) if line.strip()), "")


def holds_secret(text, secrets, run=8):
    """Whether any `run` characters in a row of one of the secrets are in the text."""
    text = "".join(text.split())
    return any(s[i : i + run] in text for s in secrets if s for i in range(max(1, len(s) - run + 1)))


def parse_ppm(data):
    """The picture in a binary PPM file (P6, 8 bits), as QEMU's screendump writes it."""
    fields, pos = [], 0
    while len(fields) < 4:
        end = pos
        while end < len(data) and data[end : end + 1] not in (b" ", b"\n", b"\t", b"\r"):
            end += 1
        if end >= len(data):
            raise ValueError("the PPM header is cut short")
        fields.append(data[pos:end])
        pos = end + 1
    width, height = int(fields[1]), int(fields[2])
    pixels = data[pos:]
    if fields[0] != b"P6" or fields[3] != b"255" or len(pixels) != width * height * 3:
        raise ValueError("not a whole PPM picture of 8 bits")
    return width, height, pixels
