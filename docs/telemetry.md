# Telemetry

What Rang OS may report to the project about a running system once its user has said yes:
which fields, which never, how the choice is made and taken back, where a report goes and how
long it is kept. This is the policy decided in `plan/design/01-product.md` (D01.9), under the
first principle of the design (D01.3): nothing leaves the machine unless the user opts in.

Status: `telemetry/schema.json` and the opt-in client exist as a small separate Rust binary,
`rang-telemetry` (D09.12), with a pinned endpoint; `rang telemetry on`, `off`, `status`,
`show` and `forget` delegate to it, and the installed system carries both programs under
`/usr/bin`. They are enforced by `test/telemetry-doc.sh` and `cli/tests/telemetry.rs`
(run by `test/telemetry.sh`). Telemetry is off by default, and with the pinned default endpoint
(`https://telemetry.invalid/v1`, a reserved non-routing address) no report can leave a machine
until a real backend is configured (T11.10). The first-run screen (T11.9) and the backend
(T11.10) are still out of scope; the reports described below are the contract the client
implements today.

## In short

- **Off by default.** Telemetry is off until the user turns it on. The default answer of the
  first-run screen is "No".
- **Two independent switches**, `crash` and `usage`. There is no third, `hardware`, switch.
- **Enumerable.** A report carries only the fields listed here, which one schema file fixes.
- **Inspectable.** `rang telemetry show` prints the next report before it is sent.

## The schema file

`telemetry/schema.json`, in this repository, is the contract: the list of every field a report
may carry, with its type, format and class. The client checks the whole report against it
before printing or sending, including nested objects: an unknown field causes the report to be
dropped with nothing sent, and the backend rejects a field it does not know. The security area
of the design owns the file (`plan/design/09-security.md`, D09.12); the field list follows
D01.9. `test/telemetry-doc.sh` fails if the file disappears while this page still describes it.

## What is collected

Four classes of fields, under the names D01.9 gives them, and nothing else. Every key below is
the exact snake_case key of `telemetry/schema.json`.

### Always with any switch

Part of every report, whichever switch is on.

| Field | Schema key | What it holds | Type and format | Example |
|---|---|---|---|---|
| schema version | `schema_version` | the version of the schema the report follows | integer, `1` | `1` |
| Rang OS version | `os_version` | `VERSION_ID` of `/etc/os-release` | string, `X.Y.Z` or `X.Y.0-beta.N` | `0.1.0` (the form is in [versions.md](versions.md)) |
| channel | `channel` | `CHANNEL` of `/etc/os-release` | string, `stable` or `beta` | `stable`, `beta` |
| variant | `variant` | `VARIANT_ID` of `/etc/os-release` | string, `core-vm`, `core-hw` or `desktop` | `core-vm`, `core-hw`, `desktop` |
| install id | `install_id` | a random 128-bit value from `/dev/urandom`, rotated every 30 days, never derived from hardware | string, 32 lowercase hex characters | `0123456789abcdef0123456789abcdef` |
| week number | `week` | the ISO 8601 week of the report in UTC | string, `YYYY-Www` | `2026-W01` |

### `crash`

Sent when the `crash` switch is on, after something crashed (on the next boot).

| Field | Schema key | What it holds | Type and format | Example |
|---|---|---|---|---|
| crash kind | `crash_kind` | what crashed | string, `kernel_panic`, `init_failure` or `service_crash` | `service_crash` |
| service name | `service_name` | the service that crashed, a bare token with no path | string, `^[a-z][a-z0-9_-]{0,31}$` | `os-netstate` |
| exit code | `exit_code` | the exit status it ended with, `-1` when none was recorded | integer, `-1` to `255` | `1` |
| sanitized backtrace | `sanitized_backtrace` | the call stack of the project's own Rust binaries, function names only: no arguments, paths outside `/usr` or memory | array of at most 16 strings, `^[A-Za-z_][A-Za-z0-9_:]{0,63}$` | `["os::boot::start"]` |

### `usage`

Sent when the `usage` switch is on. Counters only: how many times something happened, never
what it was done to. Counter values are integers from `0` to `100000`; every sub-object closes
its keys (an extra key is dropped).

| Field | Schema key | What it holds | Type and format | Example |
|---|---|---|---|---|
| boots | `boots` | how many times the system booted | counter | `7` |
| update outcomes | `update_outcomes` | how many updates ended in each outcome | object with exactly `ok`, `failed`, `skipped` counters | `{"ok":1,"failed":0,"skipped":0}` |
| rebuilds | `rebuilds` | how many rebuilds | counter | `0` |
| `add`/`try` counts | `add_try_counts` | how many times `add` and `try` ran, not what they installed | object with exactly `add`, `try` counters | `{"add":2,"try":1}` |
| views opened | `views_opened` | how many views were opened | counter | `3` |
| views generated | `views_generated` | how many views were generated | counter | `1` |
| agent provider kind | `agent_provider_kind` | which kind of agent provider is in use, as a counter per kind | object with exactly `claude`, `local`, `other` counters | `{"claude":4,"local":0,"other":0}` |
| boot-time bucket | `boot_time_bucket` | the boot time, as a range | string, `lt_10s`, `10_20s`, `20_40s`, `40_60s`, `60_120s` or `gt_120s` | `10_20s` |
| RAM bucket | `ram_bucket` | the amount of memory, as a range; listed in D01.9 under both `usage` and machine class, so the schema puts it in machine class to be settled once | string, `4`, `8`, `16` or `32+` GiB; sent only with machine class, never on `beta` | `16` |

### Machine class (optional with `usage`)

Coarse buckets that describe the kind of machine, never a model string. They travel only
together with `usage`, and only if the user also agrees to them: never alone, never with
`crash` alone. This is the only way anything about the hardware is ever part of telemetry.
The client reads these bucket values from a local `machine-class.json` under its state root;
they are never inferred from an install id or any hardware serial.

| Field | Schema key | What it holds | Type and format | Example |
|---|---|---|---|---|
| CPU vendor + family | `cpu_vendor_family` | the maker and the family of the processor | string, `intel_core`, `intel_xeon`, `intel_other`, `amd_ryzen`, `amd_epyc`, `amd_other`, `arm_generic` or `other` | `amd_ryzen` |
| RAM bucket | `ram_bucket` | the amount of memory, as a range | string, `4`, `8`, `16` or `32+` GiB (D09.12) | `16` |
| GPU vendor | `gpu_vendor` | the maker of the graphics processor | string, `intel`, `amd`, `nvidia`, `other` or `none` | `amd` |
| firmware vendor class | `firmware_vendor_class` | the class of the firmware's vendor | string, `coreboot`, `ami`, `insyde`, `other` or `unknown` | `ami` |
| Secure Boot on/off | `secure_boot` | whether Secure Boot is on | string, `on` or `off` | `on` |

Two limits, both decided:

- machine class is **not collected at all during the `beta` soak** (D01.8): `channel_constraints`
  in the schema refuses these fields while the channel is `beta`, and the client drops any
  payload carrying them (D09.12);
- on `stable`, a published aggregate shows a machine-class cohort only once it has at least 20
  installs. Smaller cohorts are folded into `"other"`. `cohort_floor` in the schema fixes the
  floor, and the client applies it to a cohort reply shown with
  `rang telemetry status --cohorts` (a row below the floor is never shown as its own row).

Agreement to machine class is a separate flag: `rang telemetry on --usage --machine-class`.
`--machine-class` requires `usage` to be on (either already on or with `--usage` in the same
command), and is a usage error on `beta`.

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
- Later, with `rang telemetry on`: no flags turns on both `crash` and `usage`; `--crash` and
  `--usage` turn on only the named switches; `--machine-class` adds the machine-class buckets,
  requires `usage` to be on (either already on or with `--usage` in the same command), and is
  refused on `beta`.
- There is no nag and no second question, with one exception: when a release adds new fields
  the question is asked once more, and the new fields stay off until the user agrees to them.

## Seeing what would be sent

`rang telemetry show` prints and flushes the next report as one canonical JSON line before it is
sent: the exact bytes that `--send` would post. The install id is rotated when it is older than
30 days on this ordinary report path too, and the rotated id is persisted before the preview is
built, so preview and send use the same current id. With `--send`, those same bytes are posted
to `<endpoint>/report` and appended to the local log; if the send fails, the preview has already
been shown, nothing is logged, and the exit status is nonzero. If the preview itself cannot be
written or flushed, nothing is sent or logged and the exit status is nonzero. `show --payload file` validates a
prepared report against the schema instead of building one and drops it with nothing sent when a
field is outside the schema or forbidden on the channel. `rang telemetry status` says whether
telemetry is on: it prints `off` while it is off (the check of T11.9), and with
`--cohorts file` it refuses a reply with an unknown field and prints the cohort rows after
folding rows below 20 into `"other"` (the floor applies uniformly to every row).

## Turning it off, and deleting what was sent

- `rang telemetry off` turns it off: from then on nothing is sent. With `--crash`, `--usage`
  or `--machine-class` it turns off only the named switch. A report prepared but not yet sent
  is left unsent, and the recorded install id is kept so a later `forget` still asks for
  deletion of the id that was actually used.
- `rang telemetry forget` uses that last recorded install id (even after `off`) to send a
  delete request to `<endpoint>/forget` before any rotation, then always rotates the id and
  tries to remove local pending crash, counter and machine-class files. A missing file counts
  as clean; a real removal error is reported as incomplete local cleanup with the paths that
  could not be removed, and the exit status is nonzero even if the remote delete succeeded.
  Rotation and state write happen regardless; local data is never claimed to be cleared when
  a removal failed. `--json` prints `{"ok":true}` only when everything succeeded,
  `{"ok":false,"partial":true}` when only local cleanup failed, and `{"ok":false}` when the
  remote delete failed too. When no install id was ever recorded there is nothing to delete
  and no request is sent.

Not decided yet: how far a `forget` request reaches (the id changes every 30 days); whether a
deletion changes the aggregates already computed; how soon the backend acts on a request.

## Where a report goes, and how long it is kept

- A report is sent over HTTPS and is at most 8 KB: `usage` weekly, `crash` at the next boot.
  The HTTPS POST keeps the full `https://` URL, TLS verification stays on and redirects are
  disabled (curl with `--proto =https --max-redirs 0`, else wget with `--max-redirect=0`); no
  scheme downgrade is allowed. Plain HTTP is allowed only to a loopback host:port for tests;
  a non-loopback `http://` endpoint is refused before any connection, helper call or log
  write. Scheduling of those periodic sends by a service is still part of the first-run/backend
  work; `show --send` is the explicit send of the client.
- It goes to the project's telemetry backend (D11.9 in `plan/design/11-distribution.md`, task
  T11.10). The backend is not written, and D11.9 puts it after the 1.0 release, in the backlog
  of 1.1. Its address is not decided yet: the small separate `rang-telemetry` binary pins
  `https://telemetry.invalid/v1` (RFC 2606 reserved, non-routing) until a real address is
  chosen, and accepts
  `RANG_TELEMETRY_ENDPOINT` for tests and configuration.
- The backend rejects a field that is not in the schema, drops the source IP address and does
  not log it.
- Raw events, `crash` and `usage` alike, are kept for 90 days. After that only aggregates
  remain: counts per version, variant and week. D01.9 sets no end for the aggregates.
- The client keeps a local log of sent reports in `/data/logs/telemetry/sent.jsonl`, or under
  `<RANG_TELEMETRY_ROOT>/logs/` when that root is overridden for tests. Absence of `/data` is
  handled: state is only written when a verb needs it.

Who operates the backend and how to reach them belongs to the privacy notice that D11.9 asks
for before the first public release. It is not written.

## The off guarantee in the Done-check

`cli/tests/telemetry.rs` has `off_session_zero_sends_capture`, the environment-gated test for
the Done-check line "with telemetry off a network capture of a 10-minute session shows zero
packets to the endpoint". It runs an isolated session (`status`, `show`, `off` and an explicit
`show --send`, which must be refused with `telemetry is off: nothing sent`) against a loopback
endpoint listener that counts accepted connections and bytes.

In CI (`RANG_TELEMETRY_PCAP` unset, 2-second default window) it is an
**accepted-connection and byte counter check, not a packet capture**: sudo/tcpdump are not
required, and it reports zero accepted connections and zero bytes, never "captured packets".

With `RANG_TELEMETRY_PCAP=1` it additionally runs a real packet capture on `lo` via
`sudo -n tcpdump -i lo -n -U -w <pcap> 'host 127.0.0.1 and port <port>'`, stopped with SIGINT
and counted with `sudo -n tcpdump -nn -r <pcap>`. A positive control on a separate port first
proves the capture pipeline sees packets (otherwise the test fails); the endpoint filter must
then yield zero captured packets. The tcpdump/sudo child is owned by a scope guard that
attempts termination and reaping with bounded waits covering both the signal helper and the
child (SIGINT first, SIGKILL fallback, including on early failures); a stalled helper is
signalled at its own deadline and the kill/reap outcome is qualified in diagnostics rather
than assumed, with degraded or failed cleanup reported loudly. The child's exit status and
the pcap header/read integrity are checked before a zero count is accepted.

The 10-minute run was executed on 2026-12-30 with:

```
cd cli && CARGO_TARGET_DIR=/tmp/cli-target-t0910 PRODUCT_ID=rangos \
  RANG_TELEMETRY_CAPTURE_SECS=600 RANG_TELEMETRY_PCAP=1 \
  cargo test --release --test telemetry off_session_zero_sends_capture \
  -- --nocapture --exact --test-threads=1
```

Result verbatim:

```
ok   - real tcpdump pcap off capture over 600.4s (597 command rounds; command [sudo -n tcpdump -i lo -n -U -w /tmp/rang-t0910-capture-719776/endpoint.pcap 'host 127.0.0.1 and port 21163']; positive control 130 packets on port 27843; endpoint filter [host 127.0.0.1 and port 21163]): 0 captured packets, 0 accepted connections, 0 bytes; show --send refused
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 5 filtered out; finished in 602.96s
```

The same Rust integration test also has `installed_static_binaries_delegate`, gated on
`RANG_TELEMETRY_INSTALLED_DIR`: when the static binaries built by `build.sh` are present in
`out/bin` (as in CI), it checks that installed `rang telemetry` delegates byte for byte to
its sibling `rang-telemetry` and fails clearly when that sibling is missing; otherwise it
reports the check as skipped. Local evidence on 2026-12-30 with
`RANG_TELEMETRY_INSTALLED_DIR=/tmp/rang-telemetry-installed` (static-pie `rang` 3048448 B,
`rang-telemetry` 1348768 B, built with `RUSTFLAGS="-C target-feature=+crt-static"`): 4 `ok`
checks passed in 0.02s, and the env-unset run reported the honest skip.

## Not decided yet

Gathered from the sections above:

- the address of the backend, its operator, and the privacy notice: D11.9, T11.10;
- scheduling of weekly usage and next-boot crash sending by a system service: T11.9/T11.10;
- which component supplies the coarse local `machine-class.json` buckets at first run: T11.9;
- how far a `forget` request reaches, and how soon it is carried out;
- how long the aggregates are kept.

## Where the rest of the design says something else

This page and `telemetry/schema.json` follow D01.9 as the one statement of what telemetry
contains. Other parts of the plan differ from it in the points below, and none is resolved
here. The plan's own note on the matter (C10 in `plan/design/00-conflicts.md`) has the one
schema, T09.10, reconcile what telemetry contains: this page is to be revised when the schema
is written.

- Machine class: D09.12 also lists a "boot loader entry type". D01.9 does not, so it is not in
  the schema.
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
- D01.9 itself lists the RAM bucket twice, under `usage` and under machine class; the schema
  places `ram_bucket` once, in machine class, so it is absent on `beta` like the other
  machine-class fields.
