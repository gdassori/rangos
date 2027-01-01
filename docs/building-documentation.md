# Building this documentation

The source of this book lives in `docs/`, alongside the source code. The book
configuration is `book.toml` at the repository root. The table of contents is
`docs/SUMMARY.md`; add a chapter there when you add a public documentation page. The book includes
top-level user guides, policies and maintainer runbooks. Raw man-page sources
under `docs/man/`, example agent definitions under `docs/agents/`, transcripts,
and plain-text keyboard reference files are repository resources, not standalone
book chapters.

## Build locally

Install mdBook 0.4.52. If you have Rust and Cargo installed:

```sh
cargo install mdbook --version 0.4.52 --locked
mdbook --version
mdbook build
```

Run the build from the repository root. The generated website is in
`out/book/`, which is not committed. To preview while editing:

```sh
mdbook serve
```

Open the local address printed by mdBook. The documentation build does not
need Docker, a bootable image, or hardware virtualization.

## Read the Docs

The repository-root `.readthedocs.yaml` uses the same pinned mdBook release.
It builds the book into the HTML output directory provided by Read the Docs.

When reviewing an update, check that the hosted build refers to the commit
being reviewed. Open the home page and at least one nested chapter and check
the table of contents, chapter navigation, and links. Do not report a hosted
build as successful until the service reports success.

## Writing and review

- Write in English; keep commands, paths and flags exact.
- Describe shipped behavior separately from plans. Test commands against the
  corresponding implementation and link to supporting test evidence in the
  pull request.
- Prefer relative links to other book chapters. Keep shared information in
  one chapter and link to it rather than duplicating it.
- Include warnings before destructive steps, including installation.
- Never put secrets, private machine details, or personal information in
  examples, screenshots or logs.
- Build the book and check changed chapters before requesting review.

## Screenshot provenance

Use screenshots from a known test run, not a reconstructed UI. The images
in `assets/screenshots/` are byte-for-byte PNG copies from the `report`
artifact (ID `18105851235`) of [VM run 52422695881](https://github.com/gdassori/rangos/actions/runs/52422695881),
which passed on the main branch at commit `468bb527d80a9d9bc787a324ab856d4dff846465`.
The report is subject to CI artifact retention; the committed images and
[capture manifest](assets/screenshots/provenance.json) retain their provenance.

The two launcher images were taken with `grim` by the desktop launcher test.
The three view images were captured by the graphical smoke test; its red
title bar is a test fixture, not a new desktop feature. The captures show a
development VM, not a released system. Each figure has a textual explanation
so the guide remains usable without images.

For updates, select screenshots from a successful run, inspect the full
image for personal data and secrets, preserve its aspect ratio and record
the commit, run, artifact path and SHA-256. Do not use a fabricated screen
to illustrate a functionality claim.

Documentation changes follow the repository's task and pull-request workflow.
Track the work and its verification in the shared project, and request an
independent review before merging.
