#!/usr/bin/env python3
"""Check local links and anchors in a rendered mdBook directory."""

import argparse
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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="rendered HTML book")
    args = parser.parse_args()
    errors = check_book(args.directory)
    if errors:
        print("\n".join(errors))
        return 1
    print(f"OK: local links and anchors in {args.directory}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
