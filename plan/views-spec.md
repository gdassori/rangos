# Views: language spec (v0)

A view is a text file that binds command output to widgets and widgets to commands.
No logic, no state of its own, no shell. Parser and checker: `views/` (`view check`).
Files end in `.view`. UTF-8, one statement per line.

## Grammar card (goes into the agent prompt)

```
view "Title"                        # first statement, once
<kind> [id] ["label"] [<- SOURCE] [-> ACTION] [every Ns|Nm] [confirm] [root]
kinds: text table list form field button toggle slider chart log image
SOURCE = cmd args... [| stage]...   stages: lines | json | sep C|ws | cols a,b | skip N
ACTION = cmd args...                {id.field} {id} = one argv element each
table/list id <- SOURCE        select a row; {id.col} = its field ({id} on list = col 1)
form id -> ACTION              followed by: field id ["label"]; {fieldid} = typed value
button "label" -> ACTION       toggle id <- STATE -> ACTION   ({id} = on|off)
slider id min max [<- SOURCE] -> ACTION   ({id} = number)
chart id <- SOURCE (1st col, numbers)   log id <- SOURCE (streamed)   image id <- SOURCE (path)
text "str" | text id <- SOURCE
```
Rules: no shell (`;` `&&` `>` `$()` are literal args); `|` is a view stage, not a pipe;
quotes only group (`'..'` literal, `".."` with `\"` `\\`); `{{` `}}` = literal braces;
`#` starts a comment; ids `[a-z][a-z0-9_]*`, unique; `confirm` on destructive actions;
`root` = as root, asked first;
`every`/`confirm`/`root` go last. Without `cols`, rows have one field `line`.

## Lexical rules

- A line is split into words by whitespace. A word is a run of bare characters and quoted
  segments: `'...'` (literal) and `"..."` (only `\"` and `\\` are escapes). Quotes only group;
  nothing else is ever interpreted: no `$VAR`, `~`, globs, `$(...)`, backticks, `;`, `&&`,
  redirections, backslash escapes outside `"..."`.
- A bare `#` at the start of a word begins a comment to end of line (`a#b` is a word).
- Operators are the unquoted words `<-`, `->`, `|` (`'|'` is a plain argument).
- Blank and comment lines are ignored. Indentation is not significant (`field` lines are
  conventionally indented under their `form`).

## Statements

`view "Title"` is mandatory and must be the first statement. Every other line is
`kind head [<- source] [-> action] [modifiers]` in that order; the keyword must be first.
Head = `[id] ["label"]`, plus `min max` (integers, min < max) for `slider`.

| kind | id | label | `<-` | `->` | notes |
|---|---|---|---|---|---|
| text | opt | opt | opt | no | needs a label or a source |
| table, list | req | opt | req | no | selectable rows |
| chart | req | opt | req | no | first column of each row is numeric; a single row per refresh accumulates (last 60) |
| log | req | opt | req | no | stdout streamed line by line |
| image | opt | no | req | no | stdout is an image file path |
| form | req | opt | no | req | fields = following `field` lines; submit runs the action |
| field | req | opt | no | no | only after a `form` (or other `field`) |
| button | opt | req | no | req | |
| toggle | req | opt | req | req | source prints on/off (also 1/0, true/false); action gets `on`/`off` |
| slider | req | opt | opt | req | action gets the number |

Modifiers (last on the line, any order): `every 5s` / `every 2m` (refresh period, only with
a source; without it a source runs once, `log` is streamed), `confirm` (ask before running,
only with an action) and `root` (views 1.1, T07.9: the action is done as root, by the approval broker;
`confirm` is implied). To pass them as plain arguments, quote them: `-> id root` is `id`, as root. Without an
action on the line `root` is a plain argument (`<- ps -u root`).

## Commands: argv without a shell

A command is a list of words = argv. The first word is the program and must be literal
(no placeholder). Words are never re-split, never globbed, never passed to a shell. A view
renderer executes the argv directly (`execvp`).

## Sources and stages

`<- cmd args [| stage]...` runs `cmd` and turns stdout into rows. The `|` here is a **view
stage separator**, not a shell pipe: the stages are executed by the renderer on the captured
output, never by a shell. Stages, in order:

- `lines`: one row per line, single field `line` (default when no stage is given).
- `json`: stdout is a JSON array of objects (or one object); fields are the keys.
- `skip N`: drop the first N rows (e.g. a header).
- `sep C`: split each row on the string `C` (default: tab); `sep ws` splits on runs of
  whitespace. Needs a `cols` stage. A row is split into at most as many fields as there are
  columns, so the last column keeps the rest of the line (spaces and separators included).
- `cols a,b,c`: name the fields (identifiers). Missing fields are empty strings.

If a real shell pipeline is unavoidable, write it explicitly: `sh -c '...'`. `check` warns.

## Placeholders

`{id}` or `{id.field}` inside a word of an action (or source). Resolution:
`{table.f}` / `{list.f}` = field `f` of the selected row (action disabled while nothing is
selected); `{list}` = first field; `{field}` / `{slider}` / `{toggle}` = current value.
Each word expands to **exactly one argv element**: the value is substituted textually inside
the word (`--name={x}` is one element) and the result is never split, quoted, unescaped or
shell-interpreted, so a value `x; touch /tmp/pwn` stays the single element
`x; touch /tmp/pwn`. An empty value yields an empty element. `{{` and `}}` are literal
braces. Only a well-formed `{id}` or `{id.field}` is a placeholder; any other `{` is literal.
The renderer does not insert `--`: a value starting with `-` can be read as an option by the
target program; put `--` in the template when the program supports it.
Labels and titles take no placeholders. A widget cannot reference its own id in its source.

## Errors and warnings (`view check`)

`view check <files...>` prints one line per problem, `file:line:col: error|warning: message`,
nothing else, and exits 1 if any error exists (warnings alone exit 0, 2 on bad usage).
A file with syntax errors is not semantically checked (avoids cascades).

Errors: unterminated quote; missing/duplicate `view` header; unknown keyword; missing or
unexpected id/label/`<-`/`->`; `|` outside a source; unknown stage; `sep` without `cols`;
bad `every` interval; `confirm` without action; `every` without source; command name
containing a placeholder; `sudo` or `doas` as the command (`root` is the way); `field` outside a `form`; duplicate id; unknown id in a
placeholder; `{id.field}` with a field not in `cols` (skipped for `json` without `cols`);
`{id}` on a table; a field on a widget that has none; self reference.

Warnings: destructive command in an action without `confirm` (rm, dd, mkfs*, wipefs, fdisk,
parted, shred, truncate, poweroff, reboot, halt, shutdown, umount, kill*, swapoff,
`nmcli radio ... off`, `rc-service ... stop|restart`, `apk del`, `ip link ... down`); `sh|bash|ash|dash|zsh -c` (and a placeholder inside its script, an
injection risk); unquoted shell syntax words (`;` `&&` `||` `&` `>` `>>` `<` `2>&1`,
`$(`) which are passed literally.

## Out of scope here

Rendering (TUI, Wayland), executing commands, the CLI catalogue.
