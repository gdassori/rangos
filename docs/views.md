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

It has the keys and the questions of `vw run`, and takes the mouse as well:
a click selects a row or presses a button, the wheel moves through a table or
a log. A desktop that was installed from a medium without `vw-gui` shows
views in a terminal window.

Inside a view, Tab moves focus, Up and Down move through table rows, and
`/` filters a table. Press `?` for the current key help, or Ctrl+C to
leave the view.

<figure class="rang-shot">
  <a href="assets/screenshots/views-services.png" aria-label="Open full-size services view screenshot">
    <img src="assets/screenshots/views-services.png" alt="OpenRC services table with started and stopped states, devfs selected, and Start, Stop and Restart controls" width="1280" height="720" loading="lazy">
  </a>
  <figcaption>The tested services example shows a selected row, state data and the available actions. The red title bar belongs to the graphical test harness.</figcaption>
</figure>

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

<figure class="rang-shot">
  <a href="assets/screenshots/views-processes.png" aria-label="Open full-size processes view screenshot">
    <img src="assets/screenshots/views-processes.png" alt="A terminal view combining kernel and load text, a memory chart and selectable process rows" width="1280" height="720" loading="lazy">
  </a>
  <figcaption>The smoke-test process view combines text, a chart, a table and actions. All displayed values are from the test VM.</figcaption>
</figure>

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

<figure class="rang-shot">
  <a href="assets/screenshots/views-confirm.png" aria-label="Open full-size confirmation screenshot">
    <img src="assets/screenshots/views-confirm.png" alt="Disk view confirmation shows the exact proposed unmount command, with No selected" width="1280" height="720" loading="lazy">
  </a>
  <figcaption>A privileged action pauses at the view's confirmation dialog, with No in focus. The test leaves the prompt unanswered; no unmount is performed. This is not the separate broker approval.</figcaption>
</figure>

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

The repository includes working examples in `views/examples/`. Its showcase
test captures several real terminal renders using `test/fixtures/showcase/`
and checks that the captures contain actual expected data.

The development specification and parser live in the repository. Some
historical examples use older grammar; use the checker and the current
source code instead of assuming that every version of a specification is
the behavior of the installed binary.
