#!/usr/bin/env python3
"""Regression tests for the documentation link checker."""

import importlib.util
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check-book.py"
SPEC = importlib.util.spec_from_file_location("check_book", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
MODULE = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = MODULE
SPEC.loader.exec_module(MODULE)


class CheckBookTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name) / "book"
        self.root.mkdir()

    def write(self, path: str, content: str = "") -> None:
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(content, encoding="utf-8")

    def test_valid_local_and_external_links(self) -> None:
        self.write("index.html", '<a href="chapter/index.html#details">Open</a>'
                   '<a href="https://example.com/other">External</a>'
                   '<img src="images/file%20name.svg">')
        self.write("chapter/index.html", '<h2 id="details">Details</h2>'
                   '<a href="../index.html">Home</a><a href="#details">Return</a>')
        self.write("images/file name.svg")
        self.assertEqual(MODULE.check_book(self.root), [])

    def test_missing_file_and_fragment(self) -> None:
        self.write("index.html", '<a href="missing.html">Missing</a>'
                   '<a href="#missing">Missing anchor</a>')
        messages = MODULE.check_book(self.root)
        self.assertEqual(len(messages), 2)
        self.assertIn("missing local target", messages[0])
        self.assertIn("missing HTML anchor", messages[1])

    def test_root_relative_and_escaping_links(self) -> None:
        self.write("index.html", '<a href="/index.html">Absolute</a>'
                   '<a href="../outside.html">Escape</a>')
        messages = MODULE.check_book(self.root)
        self.assertEqual(len(messages), 2)
        self.assertIn("non-portable root-relative", messages[0])
        self.assertIn("link leaves the book", messages[1])

    def test_required_index(self) -> None:
        self.write("chapter.html", "<p>Not a book</p>")
        self.assertIn("missing index.html", MODULE.check_book(self.root)[0])

    def test_named_anchor_and_text_fragment(self) -> None:
        self.write("index.html", '<a name="legacy"></a>'
                   '<a href="#legacy">Old heading</a>'
                   '<a href="#:~:text=phrase">Text fragment</a>')
        self.assertEqual(MODULE.check_book(self.root), [])


    def test_generated_404_base_is_not_a_link(self) -> None:
        self.write("index.html", '<a href="404.html">Fallback</a>')
        self.write("404.html", '<base href="/"><a href="index.html">Home</a>')
        self.assertEqual(MODULE.check_book(self.root), [])
        self.write("404.html", '<base href="/"><a href="/bad">Invalid</a>')
        self.assertIn("non-portable root-relative", MODULE.check_book(self.root)[0])

    def test_source_chapters_must_be_in_summary(self) -> None:
        self.write("SUMMARY.md", '# Summary\n- [Intro](index.md)\n- [Nested](folder/chapter.md)')
        self.write("index.md", "# Intro")
        self.write("folder/chapter.md", "# Chapter")
        self.assertEqual(MODULE.check_sources(self.root), [])
        self.write("unlisted.md", "# Unlisted")
        self.assertEqual(MODULE.check_sources(self.root),
                         ["unlisted.md: Markdown chapter missing from SUMMARY.md"])
        self.write("SUMMARY.md", '- [Intro](index.md)\n- [Missing](missing.md)')
        errors = MODULE.check_sources(self.root)
        self.assertIn("SUMMARY.md: missing or nonlocal chapter: missing.md", errors)
        self.assertIn("folder/chapter.md: Markdown chapter missing from SUMMARY.md", errors)


    def test_commented_chapter_does_not_count_as_navigation(self) -> None:
        self.write("index.md", "# Intro")
        self.write("hidden.md", "# Hidden chapter")
        for comment in (
            "<!-- - [Hidden](hidden.md) -->",
            "<!--\n- [Hidden](hidden.md)\n-->",
        ):
            with self.subTest(comment=comment):
                self.write("SUMMARY.md", "# Summary\n- [Intro](index.md)\n" + comment)
                self.assertEqual(MODULE.check_sources(self.root),
                                 ["hidden.md: Markdown chapter missing from SUMMARY.md"])

    def test_comments_do_not_interrupt_real_navigation(self) -> None:
        self.write("index.md", "# Intro")
        self.write("chapter.md", "# Chapter")
        self.write("SUMMARY.md", "# Summary\n- [Intro](index.md)\n"
                   "<!-- [Future](not-yet-written.md)\n"
                   "- [Another future chapter](later.md) -->\n"
                   "- [Chapter](chapter.md)\n")
        self.assertEqual(MODULE.check_sources(self.root), [])


if __name__ == "__main__":
    unittest.main()
