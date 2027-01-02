# 7. Views

Not re-designed for rulings 1.24-1.29 (no worker owned this file in that pass); mechanically updated
2026-12-24 during consolidation to drop its `/data` assumption (D07.8: there is no separate `/data`
partition on the installed system, X21.2). Everything else in this file is unexamined by the re-design.

## Scope
Everything around the views language except the language itself (done: `plan/views-spec.md`,
crate `views/`): the shared runtime, the TUI and Wayland renderers, the F6 fix, the CLI
catalogue, the agent skill, launcher and evolution, storage, security, sharing. Left to
others: the commands DSL (5), the approval broker (6), the session and the launcher
surface in sway/tmux (8), `/data` layout (4), signing (9), the installer (11, which uses views).
The binaries are `vw` and `vw-gui` (X1; closes F7: `view` collides with vim's `/usr/bin/view`).

## Binding inputs
- D7: "CLIs are the only source of truth ... a UI is a view: no logic, no own state";
  "Two renderers, one language"; Rust, one crate, static musl; ratatui for the TUI, egui for Wayland.
- Ruling 2026-12-22 1.13: "procedi con questo progetto" [go ahead with this project].
- views-spec: no shell, one argv element per word, `confirm`, closed vocabulary, `vw check`.
- Questionnaire: "sway + foot + grim" (graphics), "User + ask for root" (agent power).
- Diary F6 (leading-dash values), F7 (binary name).

## Evidence base (measured 2026-12-24)
- Spike 3 (see log): `vw check` over the 5 shipped examples exit 0; `rm {t.a}` and
  `rm -- {t.a}` produce the same single warning ("looks destructive"): the checker today has
  no notion of `--` or of leading dashes (F6 reproduced).
- Wi-Fi view 63 tokens vs 451 for HTML+JS (D7, task 8.1).

## Decisions

### D07.1 Crate layout: one runtime, thin renderers
- Decision. Workspace `views/`: `view-core` (parser, checker, placeholder expansion, **runtime**),
  `vw` (CLI, TUI renderer, depends on ratatui + crossterm), `vw-gui` (egui renderer, built only
  for `desktop`). The runtime owns: source scheduling, process execution, output
  sanitising, argv expansion with the F6 rule, confirm policy, privilege routing, usage log.
  Renderers only draw a `Model` and send `Event`s. Subcommands:
  `vw check`, `run <file|name>`, `preview <file>` (one pass of every source, rendered as
  text, no actions: used by the agent skill and CI), `save`, `list`, `history`, `revert`,
  `archive`, `restore`, `install`, `catalog ...`.
- Why. Security-relevant code (F6, sanitising, privilege routing) exists once; both renderers
  inherit it. Rejected: a runtime per renderer (drift between two copies of the safety rules).

### D07.2 TUI renderer (ratatui)
- **Layout model.** Widgets stack vertically in file order inside a scroll region; no manual
  coordinates. Consecutive `button`s share one row. `table`/`list`/`log`/`chart` are flexible:
  each is as high as what it holds; when that is more than the screen has they share the
  remaining height equally, and what one does not need is the others' (minimum 3 rows, or fewer
  if it holds fewer). `text`, `field`, `toggle`, `slider`
  take 1 row. `form` draws its fields as a block. The title is on top (view title, time since last
  refresh of the focused widget), the last action's result and the key hints below the view.
  Below 40x10 the view shows "terminal too small" and keeps running.
- **Look (F98, 2026-12-26).** The launcher's (D08.10); the styles, the frame and the marks are in
  `tui-kit` (`look.rs`), once for both programs.
  - One thin frame around the view, closed under its last row; a line of the frame, with the
    label and what is in it (`services 32 rows`), over each flexible widget. Below 60x16 there is
    no frame and every cell is the view's; the headings stay.
  - What has the keyboard: `█` in the accent in front of it, its heading or label in bold, the
    selected row or the button reversed. A table without the keyboard keeps `>` and bold on the
    row an action would take. A button is `[ Stop ]`. The confirmation, the help and the output
    are the only frames with the accent; they open under the view where there is room, so that the
    row an action is about stays in sight, else over its middle.
  - A cell that is one word naming a state (`started`, `[ started ]`, `crashed`, `offline`: the
    list is in `look.rs`) is that word without brackets. What is as it should be is quiet: a small
    green `·`, or muted text for what does not run. What needs a look is not: a full `█`, yellow
    (`starting`) or red with the word in bold (`crashed`). The colour is on the mark, never on the
    word, which is readable on any palette. The value an action gets is the cell as it came.
  - A chart whose source has no timer, with one value, is a bar on a scale from 0 to 100 for `%`, to the next 1, 2 or 5 times a
    power of ten for the rest (at least to 1 without a unit). With a timer, or from two values on, it is a line over
    the whole width, 7 rows high (the first value alone is a point at its right end). Its scale is from the least to the greatest value, both written at
    its left, but never less than a tenth of the greatest: 2 % is a fifth of the height, a value
    that does not change is a line in the middle (0 is at the bottom of 0 to 1). Without a unit it
    is never less than 1 wide either, and does not go past 0: a load of 0.01 or 0.02 is a line at
    the bottom of 0 to 1, which says "idle" at a glance; an axis from 0.0095 to 0.0105 would say
    that something moves.
  - Numbers of a chart have at most four digits. The unit is the end of the label (`"Load (%)"`,
    `"Memory available, kB"`; the language has nothing for it): bytes are told in KiB,
    MiB, GiB, a number without a unit gets `k`, `M`, `G`. What is not 0 never reads as 0, and the
    ends of an axis that differ never read the same: a small number gets the digits that takes
    (`0.001`, `0.0095 %`, below 0.0001 `1e-5`), or its own multiple of the unit (`100 B`). `--once`
    prints what came.
  - Glyphs: ASCII and the ten measured by T08.12. `NO_COLOR` (not empty): no colour, the same marks.
- **Focus and keys.** Tab / Shift-Tab and `Ctrl-n`/`Ctrl-p` cycle focusable widgets
  (table, list, field, toggle, slider, button, log). In a table/list: Up/Down or `j`/`k`, PgUp/PgDn,
  `g`/`G`, `/` filters rows (substring, esc clears). Enter activates a button or submits a form;
  Space flips a toggle; Left/Right (or `h`/`l`) moves a slider by 1, with Shift by 10.
  Global: `r` refresh now, `?` help overlay, `q` or Esc (outside a text field) quit,
  `Ctrl-c` quit anywhere. Mouse (click, wheel) works when the terminal reports it; never required.
  A form field receives text; `Ctrl-u` clears it. No key opens a shell.
- **Refresh and streaming.** Each source is a worker thread (std threads, mpsc channel to the UI;
  no async runtime in the binary). It runs the argv, captures stdout (cap 1 MiB, stderr first 4 KiB),
  waits at most `min(max(every, 2s), 30s)` (a source without `every` runs once at start),
  applies the stages, and posts the rows. Overlap is skipped: a slow source delays its next
  tick, never doubles. While a refresh is running the widget keeps its old rows and its selection
  is kept by row key (first column value), not index; of several rows with that key it stays on the
  one that has most in common with the row it was on. A failed refresh keeps the old rows,
  dims them, and shows `stale (exit 3, 12s ago)` in the widget header. `log` streams
  line-by-line into a 2000-line ring buffer, follows the tail until the user scrolls up, and the
  process is killed (SIGTERM, then SIGKILL after 2 s) when the view exits. `chart` keeps the
  last 60 values. Timers stop while the process is suspended (SIGTSTP); focus loss inside tmux is not detected (kept simple).
- **Actions.** Pressing Enter on a button builds argv through the runtime (D07.3). The action
  runs in a worker thread with a 60 s default timeout (an action may not set its own; `log`-like
  long actions belong in a `log` widget). Its result is shown in the status bar for 10 s:
  `ok`, `exit N`, `killed by SIGn`, `not found`, `timeout`, `not run: <reason>`. Pressing `o` on
  the status bar opens the captured output (stdout+stderr, 64 KiB cap) in an overlay.
  After success every source of the view refreshes once.
- **Confirm.** A `confirm` action opens a modal that prints the exact expanded argv, each element
  quoted for display (`'x; touch /tmp/pwn'` is visibly one argument), default focus on "No".
  `y` runs, `n`/Esc cancels. Imported views (D07.11) get confirm on every action.
- **Errors.** Parse or check errors at launch print the `vw check` lines and exit 1 without
  opening the TUI. A runtime problem never closes the view: it appears in the widget header
  (source) or the status bar (action). Panics restore the terminal first (panic hook).
- **Output sanitising.** Everything that comes from a command is untrusted. Before drawing,
  control characters (C0 except `\t` and `\n`, C1, ESC sequences, bidi overrides U+202A-202E,
  U+2066-2069) are replaced by `^X` or the replacement glyph, so a Wi-Fi SSID cannot move the
  cursor or change the title. Tabs expand to 4 spaces. Invalid UTF-8 is decoded lossily.
- **Exit codes of `vw run`.** 0 normal quit; 1 the file failed `check` (errors printed);
  2 bad usage or file not found; 3 terminal error (not a TTY, no terminfo); 4 view
  archived or unknown name; 130 interrupted by `Ctrl-c`. Action exit codes are shown, never
  returned: the view is not a script. `vw run --once <file>` (no TTY) prints the snapshot and
  exits 0, or 5 if any source failed: used by tests.
- **Testing.** ratatui's `TestBackend` for unit tests (buffer assertions); a tmux
  `send-keys` + `capture-pane` end-to-end in the VM (D10.1).
- Rejected: Python/Textual (+40 MB); curses via a C library (unsafe, harder to test);
  async runtime (binary size for no gain); free positioning (agents get layouts wrong).

### D07.3 The F6 fix: leading-dash values
Views 1.1 (X9, approved): `{x!}`, the `root` modifier, the `#! vw 1` header and `vw run --until`. The checker change and the F6 renderer rule go into T07.2.
Problem: a substituted value that begins with `-` can be read as an option by the target
(`rm {file}` with `-rf`). Today nothing detects it (spike 3).
- **Runtime rule (renderer, the real defence).** After expansion, for every argv element whose
  *first* template part is a placeholder (word `{x}`, `{x}.txt`, `{x.f}`), if the result starts with `-`
  the action is **not run**: status `not run: value of {x.f} starts with '-'`. Elements with a
  literal prefix (`--name={x}`, `/dev/{x}`, `-o{x}`) are not affected: their first byte is ours.
  Exemptions by construction: a `slider` (numbers; negative allowed) and a `toggle` (`on|off`)
  value. The empty string passes (it is not an option). The element `--` before a placeholder does
  not exempt it: the runtime cannot know that the target honours `--`.
- **Opt-in.** A placeholder written `{x!}` / `{x.f!}` (a "raw" placeholder) skips the runtime rule.
  The checker accepts it only when the argv contains a literal `--` word before it; otherwise
  error. This makes the safe pattern `cmd -- {x!}` explicit and greppable. The syntax is a
  grammar change (views 1.1): `!` before `}`; old files remain valid (the `!` form did not exist).
- **Checker rule (lint, before runtime).** For each action or source argv, for each word that
  starts with a placeholder and is not a raw placeholder: warning
  `F6: {x.f} may start with '-' and be read as an option; the renderer will refuse such
  values; use a literal prefix (--name={x.f}) or '-- {x.f!}'`. No warning for slider/toggle ids.
  A destructive command (the existing list) with a non-raw leading placeholder is an **error**,
  not a warning: it must be `rm -- {f!}` or `rm {f}` with a literal prefix such as `rm /data/x/{f}`.
- **Also rejected at runtime** (all placeholders): values containing NUL (cannot be an argv
  element). Newlines are allowed (they are data), but displayed escaped in the confirm modal.
- Values from a `form` field are user-typed and go through the same rule: typing `-v` into a
  field used as `{name}` first-word is refused with a clear message.
- Tests (T07.2): table-driven unit tests in `view-core` for each cell of
  {literal prefix, leading placeholder, raw placeholder, slider, toggle, empty, NUL, newline}
  x {value `-rf`, `--`, `-`, `a b`, `x; touch /tmp/pwn`}; the injection test of 8.1 stays.
- Rejected: auto-inserting `--` (many commands do not take it, or take it with another
  meaning, `sh -c`, `nmcli`); stripping the dash (changes the data silently); escaping with
  `./` (only valid for paths).

### D07.4 Wayland renderer (egui)
Built by T07.7 (`views/vw-gui`), after a spike whose numbers are below.
- **Decision.** `vw-gui <file|name>` draws the same files from the same `Model` in one top-level window,
  sway app_id `PRODUCT_ID.view.<name>` so that a rule of sway can float or tile it. egui measures and
  shapes the text and makes the triangles; **our own code puts them on pixels in memory (`wl_shm`)**
  and speaks to the compositor (`wayland-client`, the Rust one). No GL, no `eframe`, no winit, no
  library of the system: the binary is as static as `vw`, needs no package that `desktop` does not
  have (the DejaVu fonts, read at the start), and is the same on a machine without a graphics card.
- **What was compared** (the same Alpine as the image; a table; the desktop image in QEMU without a
  GPU, 1280x800, emulated and so several times slower than a machine; targets: 15 MB, 80 MB):

  | | Binary | Crates | RSS (its own part) | Start to window | Packages beyond the image |
  |---|---|---|---|---|---|
  | `eframe` + glow (GL, llvmpipe) | 4 345 560 B, dynamic | 126 | 119 MiB (39) | 2.2 s | `wayland-libs-egl` |
  | `eframe` + wgpu (Vulkan, lavapipe) | 7 432 992 B, dynamic | 153 | 145 MiB (49) | 3.2 s | the same, `vulkan-loader`, `mesa-vulkan-swrast` (13 MiB) |
  | **`vw-gui`: egui, our pixels, `wl_shm`** | **4 179 208 B, static** | **85** | **11.5 MiB (3.8)** | **0.42 s** | **none** |
  | for scale: `vw` in foot | 1 057 352 B, static | 69 | 13.8 MiB (4.1), foot alone | 0.78 s | none |

  (The last of three starts, 2026-12-28. The same four in a container on the machine itself, not
  emulated: 214, 348, 41-55 and 48-81 ms.)

  The memory of the GL and Vulkan paths is the software driver that a machine without a GPU loads; the
  target is missed with it by any window that asks for GL. A machine with a GPU was not measured.
  Not tried: `softbuffer` under winit (it keeps winit, and egui's part that draws would still have to
  be written: the one there is, `egui_software_backend`, stops at an older egui).
- **What is whose.** The model has every key, click, prompt and process, as for the terminal
  (D07.1); no widget of egui is used, so that none can hold a text or press a button by a rule of its
  own. The renderer gives it keys, and clicks on what its last picture had. What both renderers tell
  the same way (the keys, the shares of the height, the numbers of a chart, the words of a state,
  finding and checking a file) is in `view-core` (`ui.rs`, `open.rs`).
- **Tiles and their look** (T08.24, ruling 1.51; where they stand: D07.12). Rounded bodies, radius 24 (28 for a
  question), edge 1.5, with 8 of what is behind the window between them: the window has no ground of its own. A tile
  has its title and the age of its data, then rows of 28 as pills, numbers to the right, a click selects; log:
  monospaced lines that follow the end; chart: a line over time with its surface, or a bar for one value where the
  source has no timer; toggle, slider and field: drawn as such, moved with the keys (a toggle by a click too);
  buttons as pills in the tile they belong to. The keys that do something now, the title of the view and the result
  of the last action are in one pill at the foot of the window. A state has a coloured mark (a ring for what is
  off), never coloured text. On a selected row all text is `foreground`. `image` shows its path, as `vw` does: no
  decoder of pictures reads what a command names. No `egui_plot` or `egui_extras`.
- **Where the keyboard is** is never told by colour alone: the tile has a ring of 3 in the accent, its dot is full
  instead of an open circle and its title is bold; the selected row has a full dot too. A window without the keyboard
  has none of these.
- **Nothing moves by itself under the pointer.** No height follows the number of rows: a tile has the room that the
  window and its kind give it, whether it has its rows yet or not. A tile without any row gives its room away until
  it has some; what data alone would move waits while the pointer or a key is in use (D07.12). A timer-based chart
  draws its first value as a point at the right edge; one without a timer may use a compact bar for one value.
- **Colours** are those of `rang theme --json` when the view opens (D08.10), the scale is the
  output's, fractions of one included.
- **Confirmation.** The argv is the text `vw` shows (`runtime::display`, then `sanitize`), in a
  monospaced field, broken at any character; Yes counts once all of it has been on the screen, "No" has
  the keyboard. The box is 560 wide at most, the tiles behind it are dimmed and
  what is around them is not. A click on Yes or No is the key `y` or `n` for the model, and is none in the first
  half second, so that the second click of a double one answers nothing. A key that is held down
  presses and answers nothing. Below 250x240 points it says "window too small" and nothing runs.
- **On screen or resting.** The model moves on with the pictures the compositor takes. A window that
  is not shown (another workspace) gets no request for the next one, and its sources rest.
- **Opening one.** Enter on a view in the launcher starts `vw-gui <name>` where there is a graphical
  session and the program is installed, and `vw run <name>` in foot, as before, where not (D08.10).
  A `vw-gui` that cannot show its first picture (no font, a compositor without what it needs, a file
  that fails the check) and was not started in a terminal, becomes `foot` with `vw run` of the same
  view, which shows the view or says why not.
- **Only in `desktop`.** The other variants neither build nor fetch it; the installer copies it from a
  medium that has it. A desktop installed from another medium opens views in foot.
- `test/vw-gui.sh` shows the views of the image (D07.10). Its pictures: `plan/notes/vw-gui-*.png`.
- Rejected: webview/browser (token cost, weight, D7); GTK/Qt (heavy); Slint (extra DSL);
  libxkbcommon for the keymap (a C library to link; `kbvm` reads the same keymaps).

### D07.5 CLI catalogue format
- Purpose. Let the agent (or local model) find the right command and its machine-readable
  mode in a few tokens. Stored on `~/.local/share/PRODUCT_ID/views/catalog/` (user and learned) with a read-only seed in
  `/usr/share/PRODUCT_ID/catalog/` (built from the same tldr descriptions as D8's commands), which the installer
  copies to the disk with the times of `ao`, `rang` and `vw` kept: no package owns these, and the seed knows them by their file (F148). Lookup
  is local text search, no model.
- Format `*.cat`, same lexer as views, one entry per command, 2-8 lines (target average <= 80
  tokens, measured in T07.4):
  ```
  ip        "show and change interfaces, addresses, routes"  v6.12
    json    -j                      # machine output flag
    sub     link addr route neigh   # main subcommands
    try     ip -br addr             # a safe sample call
  nmcli     "NetworkManager client"  root=no
    tsv     -t -f <fields>
    sub     dev wifi con radio
    destructive  radio con delete
  ```
  Fields: first line `name "summary" [vVER] [root=yes|no]`; optional indented lines
  `json|tsv|lines <flag>`, `sub <words>`, `try <argv>`, `destructive <words>`, `see <name>`.
  Summary <= 12 words. A header comment `#! catalog 1`.
- Generation (`vw catalog build`): for each executable on PATH owned by an apk package or
  our overlay: summary from the tldr/commands seed, else the package description from the
  apk db, else the first line of `--help`; machine flags and subcommands from `--help` output
  scanning for `--json`, `-j`, `--output`, `-o`, `-t`, `--terse`, `--parseable`, `-0`; `--help` is run only for
  apk-owned binaries, in a sandbox (no network, new user namespace, read-only FS, 2 s timeout,
  stdout capped 64 KiB), never without `--help`. Incremental: an entry stores the binary's
  mtime+size hash; unchanged entries are skipped.
- Query. `vw catalog find <words...>` returns <= 5 entries (ranking: exact name > summary
  words > subcommand words); `vw catalog show <cmd>`. The skill (D07.6) calls only `find`.
- Coverage target 90% of PATH commands (task 8.3); entries for `ip`, `nmcli`, `lsblk`,
  `rc-service`, `apk` hand-reviewed (they are what the shipped views use).
- Rejected: indexing man pages whole (tokens); embedding vectors (a model per lookup,
  weight); JSON (tokens).

### D07.6 Agent skill flow
The skill is a text file in the OS agent context (area 6 provides the mechanism and where
skills live; this file defines the content). Steps, each cheap and deterministic where possible:
1. **Intake.** The user asks for a UI or a repeated chore ("show me disk usage and let me
   free space"). The skill first runs `vw list --match <words>`: if a saved or shipped view
   matches, it offers it and stops.
2. **Find commands.** `vw catalog find` with 2-4 keywords from the request (<= 5 entries, ~400 tokens).
3. **Generate.** Prompt = grammar card (339 tokens) + the matched catalogue entries + the
   2 nearest shipped examples. The agent writes one `.view` file to `~/.local/share/PRODUCT_ID/views/.scratch/<slug>.view`.
4. **Check.** `vw check` returns only the lines with errors; up to 3 repair rounds, each sending
   only those lines and the line numbers. A fourth failure: tell the user, show the last error.
5. **Preview.** `vw preview <file>` runs each source once (no actions) and prints the snapshot;
   a source that exits non-zero or yields zero rows is reported to the agent for one repair round.
6. **Show.** `vw run <file>` in a tmux window (or `vw-gui` in a desktop session). The user tries it.
7. **Save.** On "keep it": `vw save <name>` (validates, moves to `~/.local/share/PRODUCT_ID/views/<name>.view`,
   commits). On no answer within the session the scratch file stays 30 days and is then deleted.
8. **Asked twice -> offer to save.** The skill appends one line per generation to
   `~/.local/share/PRODUCT_ID/views/.requests.tsv`: time, the *signature* (sorted set of source command names, e.g.
   `df|lsblk`) and the scratch slug. When a new generation has a signature already present
   (an equal set, or Jaccard >= 0.67) within 30 days and the earlier one was not saved, the skill
   says once: "You asked for something like this on <date>: save it as <suggested name>?"
   and reuses the earlier file as the starting point. A declined offer is remembered for that
   signature (no nagging). The signature test is a script, so the local model needs no judgement.
- Edits to an existing view are 2-3 line diffs applied by `vw edit <name>` from a unified diff
  on stdin; the result is checked before it is written; a failed check changes nothing.
- Works with the local model: steps 2, 4, 5, 7, 8 are mechanical; only step 3 needs a model
  (task 8.4 measures that the local model passes `check` on the shipped prompts).
- Output budget (estimate; T07.5 measures): a typical view is 5-12 lines, 60-200 output tokens.

### D07.7 Launcher and evolution
- Updated by ruling 1.36 (2026-12-25, 08 D08.10): the launcher is no longer a view or a fuzzy menu over
  `vw list --ranked`; it is area 8's own component, which links `view-core`, lists the views of D07.8 as one
  of its sources and ranks them with the formula below next to programs and installable commands. The data,
  ranking, archive and promotion rules of this decision are unchanged; `vw list --ranked` stays for scripts.
- Data. `~/.local/share/PRODUCT_ID/views/.usage.tsv` (append-only, local, never sent by telemetry beyond counters
  in D01.9): `timestamp<TAB>name<TAB>event` with `event` in `open|action|save`. Not committed
  (`.gitignore`).
- Ranking. `score = sum over events of w(event) * 0.5^(age_days/10)`, `w(open)=1, w(action)=2,
  w(save)=3`; pinned views first, then by score, ties by recent open then name. `vw list --ranked`
  prints name, title, score; area 8's launcher (fuzzy menu in tmux or sway) calls it and
  binds the first 9 to number keys. Shipped and user views appear together, tagged.
- Archive. A view not opened for 30 days that is not pinned and not shipped is moved by
  `vw archive --auto` (run weekly by a cron job, `crond` of area 3) to `~/.local/share/PRODUCT_ID/views/archive/`
  with a git commit; the launcher shows one line "3 archived (vw restore)". Nothing is deleted.
  Shipped views are never archived. Threshold configurable in `~/.local/share/PRODUCT_ID/views/config`.
- Promotion. A view opened >= 5 times in 14 days that has no pin gets a launcher pin
  suggestion once.
- Growth stays readable: files are small, named after their title, with the title as the
  first statement; `vw list` prints one line per view.

### D07.8 Storage and versioning on /data

**Superseded by ruling 1.24 (re-design 2026-12-24, mechanical fix): there is no separate `/data` partition on
the installed system any more (X21.2); the whole root, including the user's home, is the one LUKS2+ext4
partition.** Every path below that read `/data/...` moves under the user's home, the same mapping 03/05/06
already use for their own `/data/*` paths:
```
/usr/share/PRODUCT_ID/views/                  shipped views (read-only, in the image)
~/.local/share/PRODUCT_ID/views/               git repository (area 4 places it, on the encrypted root)
  <name>.view                                  user views; same name overrides a shipped view
  archive/<name>.view
  config                                       key=value (archive days, pins)
  .scratch/  .requests.tsv  .usage.tsv          untracked
```
- Format version: first lines may be `#! vw 1` (a comment for the lexer, read by tooling);
  `check` refuses a major newer than the binary and warns on none. Absent means 1. Views 1.1
  adds `{x!}` (D07.3); an old binary reading it reports a normal error. Shipped views declare
  the version they need.
- Each save, edit, archive, restore is one commit (`view: add disk`, `view: edit disk`);
  author is the OS user, no personal data added. `vw history <name>` (git log), `vw revert <name> [rev]`.
- The whole root (so the user's home with it) is LUKS2 (area 4, D04.12), so views and usage logs are
  encrypted at rest the same as before; only the path changed, not the guarantee. Names `[a-z0-9-]+`, checked.
- Rejected: a database (not readable, not diffable); one file for all usage and views.

### D07.9 Security
- Actions run as the **user**. `sudo` or `doas` as the first word of a command, by name or by path, is an
  error of `vw check`, in a source as well: neither has a terminal to ask on there, and where a rule of doas
  lets it through without a password, a timer would run as root. It is a hint for who writes the view, no
  barrier: `env doas` passes, and runs into the same doas as any program of the user.
- **The modifier `root`** (views 1.1; last on the line, `confirm` implied). The view asks, with the argv, and
  after its yes does not run it: it hands it to the approval broker (D06.8, `view-core/src/broker.rs`). As
  built (T07.9; it wins over the sketch of D06.8 and the one that stood here):
  - It becomes the verb `exec`, always, with the argv the runtime rule made (D07.3), word for word: no shell, a
    value of a row is one argument, one that could be an option is refused before anybody is asked. It is never
    turned into another verb (`rc-service x start` into `service start x`): what the view shows is what is
    asked and what is run. The broker puts the whole path of the program in the place of its name, looked up
    where root's programs are and not in the `PATH` of the user, and refuses one that others can change.
  - The question shows the real argv and, from the kernel, `/usr/bin/vw` as who asks. That it comes from a view
    is the reason of the request, `view sha256=<hash> <file>`, under "It says, and nobody has checked it": any
    program of the user can send the same words, and the daemon opens no file of the user to look. The hash
    is of the bytes `vw` read, not of what the file is later. It is in the log with the argv, so that a request
    can be matched with a version of the view afterwards; it is no reason for a yes. The title and the
    labels, which are what a bad view would say, are not in the question.
  - No rule comes with it: the shipped policy asks for everything. An "always" the person gives is the
    broker's, for that exact argv, whoever asks for it; the view still asks first.
  - What the view shows: the broker's own line while it waits (`waiting for the person at the machine: the
    question is on console 12`), then `running as root`, then the exit status of the program. What was not run
    is `not run:` and the reason in words: `denied`, `no answer in 120 s`, `refused: ...`, `no broker`. The
    client status 3 stands for all of these and can be the program's as well; so the daemon says when the
    program starts (one more kind of message, `RUNS`), and nothing is guessed from a number.
  - `not run` stands only for what is certain: nobody was there to ask, the view refused it itself, the request
    did not reach the broker whole (it runs none that is cut), or the broker's own refusal came to its end. The
    broker starts the program and then says so; when it goes away after it had the request and before that,
    the view shows `not known whether it ran: look before you do it again`, and when it goes away later `the broker
    went away, the command may still run`. `rang priv` makes the same difference. The broker says nothing more
    to a client that missed a word of it.
  - The view waits without a limit of its own. The broker ends a question after its time; once it runs, the
    broker carries it to its end whatever becomes of the view, and a "timeout" here would be false. To leave the
    view takes an open question away.
  - An imported view (D07.11) gets nothing as root: refused before the question.
- No shell anywhere: the runtime uses `execvp`; `sh -c` stays a warning in `check`; the shipped
  views and gallery policy forbid it (CI lint, D07.10).
- Environment of children: cleaned (`PATH`, `HOME`, `LANG`, `TERM` only, plus the tty-less
  `NO_COLOR=1`); working directory the user's home.
  Resource limits: 1 MiB stdout, timeouts of D07.2, no stdin (`/dev/null`).
- Sanitising of output (D07.2) and the F6 rule (D07.3) are in `view-core`, shared.
- Sources run unattended on a timer. A hostile view could poll a command forever, so: minimum
  `every 1s`, at most 8 sources per view refresh concurrently, a view that is not on the
  screen (desktop) pauses. (Not one without the keyboard: beside another window it is there to be read.)
- A view that was not authored on this machine is **untrusted** (D07.11).
- Threat covered: injection through data (SSID, file names, process names); terminal escape
  injection; leading-dash option injection; a malicious shared view. Not covered: a malicious
  *command* the user chooses to bind to a button (the view shows the argv; responsibility stays
  with the reader).

### D07.10 Shipped views and the CI policy lint
- Shipped with the image: `wifi`, `disk`, `processes`, `services`, `syslog` (existing), plus
  `net` (links, routes, addresses: `ip -j`), `updates` (channel, pending; no slots, ruling 1.24), `telemetry`,
  `power` (battery), `audio` and `bluetooth` (desktop). The installer views live in the installer
  package (D11.1), not in the launcher.
- **The first five (F65, F162)** are `views/examples`, copied to `/usr/share/PRODUCT_ID/views` of every
  image and by the installer. Each has to have its data for the account without root, on a live medium
  and on an installed system; what needs root goes to the broker (`root`, D07.9). For that:
  - `processes` has no column for the use of the processor: the `ps` of busybox has none, and the one
    of a full `ps` is the mean since the process began, not what it uses now. It has the memory (`rss`),
    and `ps -e`, without which a full `ps` lists one terminal only.
  - `syslog` reads `/var/log/messages` (installed) or, where there is no such file, the log in memory
    (`logread`, live media). This choice needs the one `sh -c` of the five; nothing is put into it, and
    the lint below has to let such a fixed line pass.
  - `wifi` says whether there is a card, and names `nmtui` for a network that is new: a passphrase on
    the command line of `nmcli` can be read by every program. Names come unescaped (`-e no`). Where
    there is no `nmcli` (the live medium `core-vm`) the view says that the command is not found.
  - A signal to a process of somebody else is refused by the system, and the view shows that.
- `vw lint --policy` (CI and gallery): fails on `sh|bash -c`, `curl|wget` in actions, any literal
  `sudo|doas`, a source with `every` < 2s, a file over 80
  lines, a missing `#! vw` for views using 1.1 syntax.

### D07.11 Sharing (optional, v1.0 minimal)
- A **gallery** is a public git repository in the project's GitHub org (`views-gallery`): plain
  `.view` files, a `README` row per view, PR review, CI runs `vw check` + `vw lint --policy`.
- `vw install <gallery-name | https URL | file>` fetches the file, prints it in full (it is
  short), runs `check`, and asks. The file is stored with a provenance header
  `#! from <url> sha256=<hex>`. A view with a `from` header is **untrusted**: every action is
  forced to `confirm`, `root` actions are refused unless the user removes the header after
  reading (`vw trust <name>`).
- **Signatures: not required in v1.0.** A view is data, shown before use, not code that
  runs unseen; the user reads every action in the confirm modal. Gallery integrity relies on
  git history and GitHub account security; releases of the gallery pack are signed with the
  project key from area 9 as a `verified` set (estimate: v1.1).
- Not in v1.0: ratings, auto-update of installed views, a web UI beyond the GitHub README.
- Rejected: an app store (principle 2); auto-running views from URLs; unreviewed pushes.

### D07.12 Live views: tiles that find their places (ruling 1.56, T07.10)
- **Tiles.** In `vw-gui` a view is a set of tiles: a table, list, log or chart is one, lines that stand together are
  one, and buttons belong to the tile before them. The file says nothing about places (D07.2: free
  positioning stays rejected); `view-core` works them out, once for every renderer, from the size of the window and
  the kinds of the widgets: as many columns as have room, three at most, in file order from top to
  bottom and then to the next column, the columns as equal in height as that order allows. A narrow window has the one
  column of D07.4.
- **When they move.** The window gets another size; the file changes; a person enlarges the tile with the keyboard (`z`)
  or puts it back; a source begins or stops having rows. Rows that only change in number move no tile. While the
  pointer or a key is in use, what data alone would move waits. While a question is open everything stands still.
- **How they move.** From where they are to where they belong, all at once, without a jump when the next change comes
  before the end. First what left the view fades, then the others go, each a little after the one before it,
  then what is new appears. The numbers are in `plan/notes/vw-motion.md`, the drawing that moves in
  `vw-motion.html` next to it; all are multiples of `motion_ms` of `rang theme --json`: with motion off a tile is at its place at once. A button that has not arrived
  cannot be pressed.
- **Live file.** An open view looks at its file four times a second. A new text that passes `check` takes the place of
  the old one; what is the same widget keeps its rows, selection, filter, scroll and values. One that does
  not pass changes nothing, and the line at the bottom says why. While a question is open, an action runs, something is typed or a
  key or click was less than a second ago, it waits.
- **A new command needs a yes.** Opening a view is the consent to what its file says. A program that may write the file
  but not run commands (an agent in its sandbox) would otherwise run them through an open view. So a text whose
  commands are not all in the one that was accepted, sources and actions, with their `confirm` and `root`, is shown
  as a question that lists the new ones; until the yes the old view stays. Yes counts when all of them have been on the screen, and no key counts in the
  first second: the question comes by itself. What a button or a field of a form is called belongs to the
  command: a known `rm` under a new label is asked about. Changes of order, title, and the labels of what only shows need none. After a no the same commands are not asked about again until the view is
  opened anew, and an imported view (D07.11) stays one while it is open.
- **As built in `vw-gui`** (T07.10 (c), `views/vw-gui/src/place.rs` and `draw.rs`). A column is at least 316 wide, and
  there are fewer columns until each has a tile that fills it (a table, a list, a log): no column ends in a hole, so
  `processes` has two in 1280 and one in 600. The heights in a column go by weight, a table or log 3, a list or chart
  2. A tile that is enlarged with `z` lies over the others until it is back; Esc puts it back too. A frame of a re-tile takes
  1.5 ms in the middle and 9 at most for 1280x800 in software, measured by a test that allows 16.
  Different from the drawing: one pill at the foot for the keys in place of a bar in every tile; a chart stays a
  line.
- **Inside a tile, as built** (`views/vw-gui/src/lively.rs`). A row is known by its first cell. One that comes is uncovered, one that
  goes is covered, one that overtakes others goes over them, and the others make room; the lines of a log and the
  values of a chart move on. A sign at the right end of a row says for two seconds what happened to it: `+` came, `▲` `▼`
  changed place, `●` another value; with motion off as well. Of one kind there are signs on a third of the rows at most:
  where everything changes, as in a list of processes, they say nothing. Scrolling, filtering and the rows of another command
  move nothing. A row with a word for what failed has a ring, and the head of the tile counts them (`1 crashed`).
- **What waits** (`Model::held`, `Model::stands`). New rows wait while the pointer is at the rows or a key was just used
  there, and the head says how many times some came (`2 changes waiting`). A pointer that has not moved for five seconds is not in
  use: a view that is only looked at stays alive. What the person asked for (`r`, an action) and the rows of another
  command do not wait. While a question is open nothing at all is taken from the sources. In a terminal nothing waits: nothing moves there.
  Different from the drawing: the signs are at the right, because at the left is the dot of the selected row; the five seconds.
- Rejected: places or sizes in the file (agents get them wrong, and they fit one window only); the
  compositor moving real windows (sway has no motion, and a view is one window); inotify (one more way to fail for a
  file that is looked at four times a second).

## Interfaces
- Area 5: the catalogue seeds from the commands DSL descriptions (D8); `command-not-found` may
  offer a view; `vw` and catalogue builder are packaged by area 5 as part of core.
- Area 6: skill placement and context loading; the approval broker call for `root` actions
  (D07.9); the agent decides nothing about checks, they are mechanical.
- Area 8: the launcher UI (calls `vw list --ranked`), sway rules for `app_id`, grim in tests.
- Area 9: signing of the gallery pack; threat-model entries for D07.9.
- Area 4: `~/.local/share/PRODUCT_ID/views` placement and git ownership.
- Area 10: `TestBackend` tests, tmux e2e, fuzzing (D10.5), `vw lint` in CI.
- Area 11: installer built from views (D11.1); `vw` must run in the live image.
- Area 1: telemetry counters (views opened/generated).

## Risks
- R07.1 CLOSED by T07.7: egui is drawn in software, without GL (D07.4). What is left: we own 200 lines that fill triangles and 450 that speak Wayland; an egui release can change what they are given.
- R07.2 The F6 rule refuses legitimate values (a file named `-x`). Likelihood low, impact low. Mitigation: raw placeholder with `--`.
- R07.3 The grammar grows (1.1: `!`, `root`) and the agent prompt grows past 339 tokens. Likelihood medium, impact low. Mitigation: measure in T07.5; budget 400 tokens.
- R07.4 `--help` scanning of the catalogue is wrong for many tools. Likelihood high, impact low. Mitigation: it is a hint; hand-reviewed core entries; failures only cost a repair round.
- R07.5 Output sanitising hides legitimate Unicode. Likelihood low, impact low. Mitigation: only controls and bidi overrides are replaced.
- R07.6 A shared view social-engineers a confirm. Likelihood medium, impact medium. Mitigation: the modal prints the argv; untrusted forces confirm; lint in the gallery.

## Open questions
- Q07.1 Decided 2026-12-24 (ruling 1.23): ship the TUI inside foot for v1.0.
- Q07.2 CLOSED by X1: the binaries are `vw` and `vw-gui`.
- Q07.3 Decided 2026-12-24 (ruling 1.23): no signatures required.

## Tasks
- T07.1 Split the crate into `view-core` / `vw` and rename the binary. Depends: none (name decided, X1). Done-check: `./build.sh views` exit 0, `cargo test` all pass, `out/bin/vw check views/examples/*.view` exit 0, `git grep -n 'bin/view'` empty in build.sh and tests. Out of scope: renderers. Note: `build.sh views` failed here on a stale Alpine image (rust `librustc_driver` symbol errors) and passed after `apk upgrade`; fix by adding `apk upgrade` or a pinned toolchain (spike 3).
- T07.2 F6 fix in `view-core` (runtime rule, `{x!}`, checker rule, `--` interplay). Depends: T07.1. Done-check: the table-driven test of D07.3 passes; `vw check` on `rm {t.a}` exits 1 with an `F6` message; on `rm -- {t.a!}` exits 0; the 8.1 injection test still passes. Out of scope: TUI.
- T07.3 TUI renderer `vw run` (D07.2) incl. sanitising and exit codes. Depends: T07.2, T08.8. Done-check: `TestBackend` tests pass; in the VM `tmux send-keys` drives Tab/Enter/y and `capture-pane` shows the refreshed table and the exact argv in the modal; `printf '\033]0;x\007'` in a source does not change the title; `vw run broken.view; echo $?` prints 1; `vw run --until <path> file` exits 0 when the path appears (X9). Out of scope: Wayland.
- T07.4 Catalogue builder and `find` (D07.5). Depends: T04.10, T05.5. Done-check: >= 90% of PATH commands have an entry; mean entry <= 80 tokens (tiktoken cl100k, script included); second build skips unchanged entries (time < 20% of first); `vw catalog find wifi list` returns `nmcli` in the top 3.
- T07.5 Agent skill (D07.6) and `vw preview`, `vw save`, `vw edit`. Depends: T07.3, T07.4, T06.1. Done-check: `claude -p "make me a view for disk usage"` yields a file that passes `check`, `preview` exits 0 with rows; grammar card with 1.1 additions measured <= 400 tokens; the same prompt with the local model passes `check` in >= 4 of 5 runs.
- T07.6 Launcher data, ranking, archive (D07.7, D07.8). Depends: T07.5. Done-check: with a scripted usage log over 14 simulated days `vw list --ranked` order equals the scores; a view unused for 31 simulated days is in `archive/` with a commit; `vw restore` brings it back.
- T07.7 Wayland renderer spike then build (D07.4). Depends: T07.3, area 8 graphics image. Done-check: hello window of egui built in Alpine runs under sway in QEMU; size and RSS recorded here; then the 5 shipped views render and `grim` screenshots are committed. Out of scope: GPU performance.
- T07.8 Gallery repo, `vw install`, provenance and untrusted mode (D07.11), `vw lint --policy`. Depends: T07.2. Done-check: installing a gallery view stores `#! from`; its actions all prompt; `vw lint --policy` fails on a sample with `sh -c`.
- T07.9 `root` modifier and broker client (D07.9). Depends: T06.2 (broker), T07.2. Done-check: a `root` action reaches the broker with the argv and a view hash; without the broker it prints `not run: no broker`; `sudo` as a literal first word is a check error.
- T07.10 Live views: tiles that find their places, with motion, and a live file (D07.12). Depends: T07.7; the drawing after or with T08.24. Done-check and steps: in `plan/tasks.md`. Out of scope: places in the file; motion in the terminal.
