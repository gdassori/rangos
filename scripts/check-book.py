#!/usr/bin/env python3
"""Check local links and anchors in a rendered mdBook directory."""

import argparse
import re
from dataclasses import dataclass, field
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import unquote, urlsplit


@dataclass
class Page(HTMLParser):
    anchors: set[str] = field(default_factory=set)
    references: list[tuple[int, str]] = field(default_factory=list)

    def __post_init__(self) -> None:
        super().__init__(convert_charrefs=True)

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        # mdBook generates <base href="/"> in 404.html. It is not a
        # chapter link or a static asset and must not be checked as one.
        if tag == "base":
            return
        values = dict(attrs)
        for name in ("id", "name") if tag == "a" else ("id",):
            if value := values.get(name):
                self.anchors.add(value)
        for name in ("href", "src", "poster"):
            if value := values.get(name):
                self.references.append((self.getpos()[0], value))


def check_book(directory: Path) -> list[str]:
    root = directory.resolve()
    if not (root / "index.html").is_file():
        return [f"{root}: missing index.html"]

    pages: dict[Path, Page] = {}
    errors: list[str] = []
    for path in sorted(root.rglob("*.html")):
        if not path.resolve().is_relative_to(root):
            errors.append(f"{path.relative_to(root)}: HTML file is outside the book")
            continue
        try:
            page = Page()
            page.feed(path.read_text(encoding="utf-8"))
            page.close()
            pages[path.resolve()] = page
        except (OSError, UnicodeError) as exc:
            errors.append(f"{path.relative_to(root)}: cannot read HTML: {exc}")

    for path, page in pages.items():
        label = path.relative_to(root)
        for line, reference in page.references:
            try:
                parsed = urlsplit(reference)
            except ValueError:
                errors.append(f"{label}:{line}: invalid URL: {reference}")
                continue
            # External links and inline data are outside the local build check.
            if parsed.scheme or parsed.netloc:
                continue
            if parsed.path.startswith("/"):
                errors.append(f"{label}:{line}: non-portable root-relative URL: {reference}")
                continue
            target = (path.parent / unquote(parsed.path)).resolve() if parsed.path else path
            if not target.is_relative_to(root):
                errors.append(f"{label}:{line}: link leaves the book: {reference}")
                continue
            if target.is_dir():
                target = target / "index.html"
            if not target.is_file():
                errors.append(f"{label}:{line}: missing local target: {reference}")
                continue
            fragment = unquote(parsed.fragment)
            # Non-HTML fragments (for example, an SVG or PDF target) have their own rules.
            # Browser text fragments do not identify elements.
            if fragment and target in pages and not fragment.startswith(":~:text="):
                if fragment not in pages[target].anchors:
                    errors.append(f"{label}:{line}: missing HTML anchor: {reference}")

    return errors



# Explicit Markdown sources that are not public chapters. SUMMARY.md is
# mdBook navigation, not a rendered chapter. Keep any future exception here.
NON_CHAPTERS = {"SUMMARY.md"}


def check_sources(directory: Path) -> list[str]:
    """Require every Markdown chapter to be present in mdBook navigation."""
    root = directory.resolve()
    try:
        summary = (root / "SUMMARY.md").read_text(encoding="utf-8")
    except (OSError, UnicodeError) as exc:
        return [f"cannot read SUMMARY.md: {exc}"]
    errors = []
    chapters = set()
    # Commented-out links do not participate in mdBook navigation. Keep a
    # separator so text on either side cannot form a new chapter link.
    summary = re.sub(r"<!--.*?(?:-->|$)", "\n", summary, flags=re.DOTALL)
    # SUMMARY uses mdBook's Markdown list/link syntax. Ignore external links.
    for reference in re.findall(r"\]\(([^)]+)\)", summary):
        try:
            url = urlsplit(reference.strip().removeprefix("<").removesuffix(">"))
        except ValueError:
            errors.append(f"SUMMARY.md: invalid chapter URL: {reference}")
            continue
        if url.scheme or url.netloc or not url.path:
            continue
        target = (root / unquote(url.path)).resolve()
        if not target.is_relative_to(root) or not target.is_file():
            errors.append(f"SUMMARY.md: missing or nonlocal chapter: {reference}")
            continue
        if target.suffix == ".md":
            chapters.add(target.relative_to(root).as_posix())
    for source in sorted(root.rglob("*.md")):
        name = source.relative_to(root).as_posix()
        if name not in NON_CHAPTERS and name not in chapters:
            errors.append(f"{name}: Markdown chapter missing from SUMMARY.md")
    return errors

def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="rendered HTML book")
    parser.add_argument("--sources", type=Path, help="check Markdown chapter coverage in this source directory")
    args = parser.parse_args()
    errors = check_book(args.directory)
    if args.sources is not None:
        errors.extend(check_sources(args.sources))
    if errors:
        print("\n".join(errors))
        return 1
    print(f"OK: local links and anchors in {args.directory}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
