# Writing views

A view is a small UTF-8 text file, normally ending in `.view`. It describes
a title, widgets, data sources and optional actions. This is an introductory
guide to the terminal renderer and the portion of the grammar exercised by
the examples and tests, rather than a new specification of the language.

A view is not a script with its own application state. Command-line tools
supply the data and perform actions; the renderer makes their output usable
through a terminal interface.

## 1. Write a read-only view

Save the following as `filesystems.view`. It uses the read-only table from
the repository's disk example, omitting its mutating controls.

```text
view "Filesystems"
table fs <- df -P -h | skip 1 | sep ws | cols dev,size,used,free,pct,mnt every 10s
```

The first statement names the view. The next statement runs `df -P -h`,
drops the header row, splits on whitespace, and names the columns.
Each refresh is scheduled every ten seconds. The pipe character joins view
processing stages; it does not create a shell pipeline.

## 2. Check, inspect, and run

Check the file before executing a view:

```sh
vw check filesystems.view
```

The checker reports errors and warnings with their file, line and column.
Errors cause a nonzero exit status; warnings alone need not. Warnings are
still worth reviewing.

Once you trust the file and the commands it names, print a snapshot or open
the interactive renderer:

```sh
vw run --once filesystems.view
vw run filesystems.view
```

The one-shot form **executes** the data-source commands. It is not an
alternative to reviewing an untrusted file.

On the desktop a view can have a window of its own, in the colours of your
theme. Enter on a view in the launcher opens it that way; so does

```sh
vw-gui filesystems.view
```

It has the keys and the questions of `vw run`, and takes the mouse as
well: a click selects a row or presses a button, the wheel moves through
a table or a log. The parts of a view stand as tiles side by side if the
window is wide enough, and find new places when it gets another size.
`z` gives the tile with the keyboard the whole window, `z` or Esc puts
it back. A desktop that was installed from a medium without `vw-gui`
shows views in a terminal window.

When the data changes, rows glide to their new lines, and a sign at the
right end of a row tells for two seconds what happened: `+` it is new,
`▲` or `▼` it went up or down, `●` it has another value. Rows do not
move away under your pointer: new ones wait, the line at the top of the
tile counts them, and they come when the pointer leaves or has rested
for five seconds. `r` shows them at once.

An open view follows its file. Save it with another order, another title
or a widget less, and the window shows that about a second later, with
the rows and the selection you had; the tiles glide to their new places.
`rang ui motion off` turns the gliding off. A command that was not in
the file when you opened it is listed first, and runs only after your
yes. So is a known command behind a button with another name. If the
file has an error, the view stays as it was and the line at the bottom
says why.

A view in `~/.local/share/<product id>/views` has a name, and so have the ones
that come with the system: `vw run disk`, `vw-gui disk`. Yours is opened if
both have the same.

Inside a view, Tab moves focus, Up and Down move through table rows, and
`/` filters a table. Press `?` for the current key help, or Ctrl+C to
leave the view.

## 3. Connect widgets to commands

The repository's package showcase is an example of selecting a row and
asking the native command for more read-only information:

```text
view "Installed packages"
table pkgs "Packages" <- apk list -I | sep ws | cols package,arch,origin,licence every 60s
button "Files" -> apk info -L -- {pkgs.package!}
```

Selecting a package and activating Files asks apk to list that package's
files. This example comes from the tested showcase fixture. The input to
the action is the selected field rather than the display position of a row.
The `!` marks a raw placeholder; the checker requires a literal `--` before
it to end option parsing. Use raw placeholders only with commands that
support that separator, and review the command and its inputs.

### Common elements

| Element | Role |
| --- | --- |
| `view "Title"` | Required first statement |
| `text` | Static label or text from a source |
| `table`, `list` | Selectable data rows |
| `chart`, `log` | Numeric series or streamed text |
| `button` | Explicit action |
| `form`, `field` | Inputs for one submission |
| `toggle`, `slider` | Controls for a supported command |

The checker and version-specific examples are the authority for valid
statements and supported modifiers. Not every widget or planned renderer
feature necessarily works in every build.

### Source stages

| Stage | Behavior |
| --- | --- |
| `lines` | Treat output as lines |
| `json` | Read structured JSON |
| `skip N` | Skip leading rows |
| `sep ws` | Split on whitespace |
| `sep C` | Split on a given delimiter |
| `cols a,b` | Name the output fields |

Prefer a command's structured output when it is available. Use refresh
intervals appropriate to its execution cost rather than polling a slow
command continuously.

## 4. Review commands, arguments and permissions

The language binds commands as argument vectors; normal sources and
actions do not run through an implicit shell. Quote arguments according to
the view grammar, not a shell's grammar. Placeholder expansion, leading
dashes, and argument escaping have safety rules checked by the current
implementation. Follow a verified example such as the read-only package
fixture instead of guessing raw-placeholder behavior.

If a view can change state, require a deliberate action and use
`confirm` on destructive actions. Review the exact command presented in
the confirmation. An action marked `root` requests privileged execution
through the approval broker and implies `confirm`; do not mark actions root
merely to avoid an ordinary permission check. A genuine broker approval
shows the machine's three words on console 12 (Ctrl+Alt+F12); if the words
are missing or wrong, type no password. A confirmation, parser check, or
lack of warnings is not a sandbox and does not make an untrusted command safe.

Do not put secrets in a view. Do not run an imported view until you have
read its sources as well as every action and understood their effects.
Never treat hiding a control or running inside the renderer as a
permission boundary.

## 5. Discover more commands

The CLI catalogue is designed to give a compact, machine-oriented description
of useful commands. An installed system does not have a prebuilt catalogue;
build the user catalogue before querying it. For example, discover a command
for filesystem space and inspect its entry:

```sh
vw catalog build
vw catalog find "filesystem space"
vw catalog show df
```

Use the returned entries with the command's own help. When authoring a view
for a new installed package, verify the exact format of its output before
choosing stages and field names.

## Related repository material

The repository includes working examples in `views/examples/`. They are the
views of the system, in `/usr/share/<product id>/views` there: copy one to
`~/.local/share/<product id>/views` to make it your own. Its showcase
test captures several real terminal renders using `test/fixtures/showcase/`
and checks that the captures contain actual expected data.

The development specification and parser live in the repository. Some
historical examples use older grammar; use the checker and the current
source code instead of assuming that every version of a specification is
the behavior of the installed binary.
