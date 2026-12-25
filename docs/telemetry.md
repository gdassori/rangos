# Telemetry

What Rang OS may report to the project about a running system once its user has said yes:
which fields, which never, how the choice is made and taken back, where a report goes and how
long it is kept. This is the policy decided in `plan/design/01-product.md` (D01.9), under the
first principle of the design (D01.3): nothing leaves the machine unless the user opts in.

Status: nothing described on this page exists yet, and nothing is collected or sent today.
No build of Rang OS contains a telemetry client, `rang` has no `telemetry` command, and there
is no first-run screen, no schema file and no backend to receive a report. The page states what
the code has to do when it is written: the schema and the client by task T09.10, the first-run
screen by T11.9, the backend by T11.10 (`plan/tasks.md`). Every sentence below in the present
tense is that decision, not something a build does.

## In short

- **Off by default.** Telemetry is off until the user turns it on. The default answer of the
  first-run screen is "No".
- **Two independent switches**, `crash` and `usage`. There is no third, `hardware`, switch.
- **Enumerable.** A report carries only the fields listed here, which one schema file fixes.
- **Inspectable.** `rang telemetry show` prints the next report before it is sent.

## The schema file

`telemetry/schema.json`, in this repository, is the contract: the list of every field a report
may carry. The client refuses to send a field that is not in it, and the backend rejects a
field it does not know.

The file does not exist yet. T09.10 writes it; the security area of the design owns it
(`plan/design/09-security.md`, D09.12). Until then the lists on this page are what the schema
has to implement. `test/telemetry-doc.sh` fails if the file appears while this page still says
that it does not exist.

## What is collected

Four classes of fields, under the names D01.9 gives them, and nothing else. "None given" in
the last column means that the design gives no value and no format for the field: the schema
will.

### Always with any switch

Part of every report, whichever switch is on.

| Field | What it holds | Example |
|---|---|---|
| schema version | the version of the schema the report follows | none given |
| Rang OS version | the version of the release that runs | `0.1.0` (the form is in [versions.md](versions.md)) |
| channel | the release channel of that release | `stable`, `beta` |
| variant | the variant of the image | `core-vm`, `core-hw`, `desktop` |
| install id | a random value, replaced by a new one every 30 days | none given |
| week number | the week of the report | none given |

### `crash`

Sent when the `crash` switch is on, after something crashed.

| Field | What it holds | Example |
|---|---|---|
| crash kind | what crashed | kernel panic, init failure, service crash |
| service name | the service that crashed | none given |
| exit code | the exit status it ended with | none given |
| sanitized backtrace | the call stack of the crash, for the project's own Rust binaries only, with no path outside `/usr` | none given |

### `usage`

Sent when the `usage` switch is on. Counters only: how many times something happened, never
what it was done to.

| Field | What it holds | Example |
|---|---|---|
| boots | how many times the system booted | none given |
| update outcomes | how many updates ended in each outcome | none given |
| rebuilds | how many rebuilds | none given |
| `add`/`try` counts | how many times `add` and `try` ran, not what they installed | none given |
| views opened | how many views were opened | none given |
| views generated | how many views were generated | none given |
| agent provider kind | which kind of agent provider is in use, as a counter per kind | `claude`, `local`, `other` |
| boot-time bucket | the boot time, as a range | none given: the ranges are not decided |
| RAM bucket | the amount of memory, as a range | none given here; see machine class |

### Machine class (optional with `usage`)

Coarse buckets that describe the kind of machine, never a model string. They travel only
together with `usage`, and only if the user also agrees to them: never alone, never with
`crash` alone. This is the only way anything about the hardware is ever part of telemetry.

| Field | What it holds | Example |
|---|---|---|
| CPU vendor + family | the maker and the family of the processor | none given |
| RAM bucket | the amount of memory, as a range | 4, 8, 16 or 32+ GiB (D09.12) |
| GPU vendor | the maker of the graphics processor | none given |
| firmware vendor class | the class of the firmware's vendor | none given |
| Secure Boot on/off | whether Secure Boot is on | on, off |

Two limits, both decided:

- machine class is **not collected at all during the `beta` soak** (D01.8): the schema refuses
  these fields while the channel is `beta` (D09.12);
- on `stable`, a published aggregate shows a machine-class cohort only once it has at least 20
  installs. Smaller cohorts are folded into "other".

How the user agrees to machine class separately from `usage` is not decided yet.

## What is never collected

By neither switch, in no field:

- commands and their arguments;
- file names and paths;
- agent prompts and answers;
- URLs;
- network names;
- IP addresses: the backend drops the source address of a report and does not log it;
- MAC addresses;
- serial numbers;
- user names;
- package names outside the project's own recipe;
- DMI model and vendor strings, and any other hardware identifier precise enough to single out
  a machine.

Anyone who wants to share the actual model and vendor strings of a machine does it with
`rang hw report`: a one-shot command that the user runs, and whose output the user reviews
before sending it. That report is never telemetry and the two switches do not gate it. The
command is task T03.8 and is not written either: today `rang hw` only says so.

This page is about what the OS reports to the project. What an agent sends to its provider
when the user works with it is a different thing, under different rules
(`plan/design/06-agent.md`, D06.9), and neither switch here changes it.

## Turning it on

- At first run, a short screen shows the list of fields and a preview of a real report. The
  default key is "No" (the screen is D11.3 in `plan/design/11-distribution.md`, task T11.9).
- Later, with `rang telemetry on`.
- There is no nag and no second question, with one exception: when a release adds new fields
  the question is asked once more, and the new fields stay off until the user agrees to them.

The design names five commands, `rang telemetry on`, `off`, `status`, `show` and `forget`,
and gives none of them arguments. How each of the two switches is chosen on the command line is
not decided yet.

## Seeing what would be sent

`rang telemetry show` prints the next report. `rang telemetry status` says whether telemetry
is on: it prints `off` while it is off (the check of T11.9).

## Turning it off, and deleting what was sent

- `rang telemetry off` turns it off: from then on nothing is sent.
- `rang telemetry forget` sends a request to delete what the backend holds for the install id
  of this system, and replaces the id with a new one.

Not decided yet: what `off` does with a report that was prepared and not yet sent; whether
`forget` reaches reports sent under an earlier install id (the id changes every 30 days);
whether a deletion changes the aggregates already computed; how soon the backend acts on a
request.

## Where a report goes, and how long it is kept

- A report is sent over HTTPS and is at most 8 KB: `usage` weekly, `crash` at the next boot.
- It goes to the project's telemetry backend (D11.9 in `plan/design/11-distribution.md`, task
  T11.10). The backend is not written, and D11.9 puts it after the 1.0 release, in the backlog
  of 1.1. Its address is not decided yet.
- The backend rejects a field that is not in the schema, drops the source IP address and does
  not log it.
- Raw events, `crash` and `usage` alike, are kept for 90 days. After that only aggregates
  remain: counts per version, variant and week. D01.9 sets no end for the aggregates.

Who operates the backend and how to reach them belongs to the privacy notice that D11.9 asks
for before the first public release. It is not written.

## Not decided yet

Gathered from the sections above:

- the names, types and formats of the fields, and the ranges of the buckets: the schema, T09.10;
- how the `crash` and `usage` switches are chosen on the command line, and how machine class is
  agreed to;
- what `off` does with a report not yet sent;
- how far a `forget` request reaches, and how soon it is carried out;
- the address of the backend, its operator, and the privacy notice: D11.9, T11.10;
- how long the aggregates are kept.

## Where the rest of the design says something else

This page follows D01.9. Other parts of the plan differ from it in the points below, and none
is resolved here. The plan's own note on the matter (C10 in `plan/design/00-conflicts.md`) has
the one schema, T09.10, reconcile what telemetry contains: this page is to be revised when the
schema is written.

- Machine class: D09.12 also lists a "boot loader entry type". D01.9 does not.
- `crash`: D09.12 describes its content differently. For a kernel crash, a hash of the
  signature and the module names; for a program, the binary name, package version, build id,
  signal and a stack of function names.
- Retention: D11.9 keeps crash reports for 180 days. D01.9 says 90 days for crash and usage
  alike.
- The agent: D06.9 says that the OS adds no telemetry about the agent. D01.9 has the
  `usage` counter "agent provider kind".
- A second question: D09.12 says there is none. D01.9 has the one exception above.
- D10.7 (`plan/design/10-quality.md`) still speaks of a separate `hardware` class of telemetry.
  D01.9 says that there is none.
- D01.9 itself lists the RAM bucket twice, under `usage` and under machine class, and does not
  say whether the `usage` one is sent on `beta`, where machine class is not collected.
