//! Shared help and manual text for the separate `rang-telemetry` binary and the `rang` dispatcher.
//! Kept text-only so the common library never links the telemetry client implementation.

#[allow(dead_code)] // used by the separate rang-telemetry binary
pub const HELP: &str = "\
usage: rang telemetry <on|off|status|show|forget> [flags]

on [--crash] [--usage] [--machine-class]   turn on switches (default: crash and usage)
off [--crash] [--usage] [--machine-class]  turn off switches (default: all)
status [--cohorts file]                    print off/on and switches, or aggregate cohort rows
show [--send] [--payload file]             print the next report, or validate a prepared one
forget                                     ask the endpoint to delete this install id, rotate it

Environment for tests: RANG_TELEMETRY_ROOT, RANG_TELEMETRY_ENDPOINT,
RANG_TELEMETRY_OS_RELEASE, RANG_TELEMETRY_NOW (unix seconds).
";

/// The TELEMETRY section of rang(1), appended by `man_page` (kept in sync with docs/man/rang.1).
pub const MAN: &str = "\
.SH TELEMETRY
Opt\\-in crash and usage reports, with two independent switches: \\fBcrash\\fR and \\fBusage\\fR.
There is no \\fBhardware\\fR switch. Telemetry is off until enabled, and \\fBrang telemetry status\\fR
prints \\fBoff\\fR while it is off. The one allowlist of fields is \\fItelemetry/schema.json\\fR
(D01.9, D09.12, X12): before anything is printed or sent the client checks the whole report
against it; a field outside it, at any depth, causes the report to be dropped with nothing sent.
Reports are at most 8192 bytes. On the \\fBbeta\\fR channel the schema forbids machine\\-class
fields in every payload; a cohort row below 20 installs is folded into \\fBother\\fR rather than
shown as its own row (R09.8). The client is the small separate \\fBrang\\-telemetry\\fR binary
(D09.12); \\fBrang telemetry\\fR delegates to it, and the installed system carries both
programs under \\fI/usr/bin\\fR.
.PP
All five verbs accept \\-\\-json: \\fBstatus\\fR prints an object with \\fBoff\\fR (true when off),
the switches, channel and endpoint; \\fBshow\\fR prints the report JSON (or \\fB{\"off\":true}\\fR
when off); \\fBon\\fR, \\fBoff\\fR and \\fBforget\\fR print \\fB{\"ok\":true}\\fR;
\\fBstatus \\-\\-cohorts \\-\\-json\\fR prints an object with \\fBrows\\fR.
.TP
.B rang telemetry on
[\\-\\-crash] [\\-\\-usage] [\\-\\-machine\\-class]. With no flags, turns on both \\fBcrash\\fR and
\\fBusage\\fR. With flags, turns on only the named switches. \\fB\\-\\-machine\\-class\\fR is an
optional addition to \\fBusage\\fR: it requires usage to be on (either already on or with
\\fB\\-\\-usage\\fR in the same command), and it is refused on \\fBbeta\\fR. Machine\\-class fields are coarse buckets only
(CPU vendor and family, RAM bucket, GPU vendor, firmware vendor class, Secure Boot on/off);
no model string, serial or hardware id. Switching on creates a random 128\\-bit install id if
there is none, and rotates it if it is older than 30 days. The same rotation runs on the
ordinary report path, so a preview and the bytes sent always use one persisted current id.
.TP
.B rang telemetry off
[\\-\\-crash] [\\-\\-usage] [\\-\\-machine\\-class]. With no flags, turns off every switch and stops
all sending; with flags, turns off only those switches. Turning off leaves a prepared report
unsent and keeps the recorded install id so a later \\fBforget\\fR can ask for deletion of the
id that was actually used.
.TP
.B rang telemetry status
Prints \\fBoff\\fR when both switches are off; otherwise prints \\fBon\\fR with the state of each
switch, the channel and the endpoint. With \\fB\\-\\-cohorts \\fIfile\\fR it reads a simulated
cohort reply (JSON: schema_version, channel, week, rows of cohort and installs), refuses a
reply with an unknown field, folds every row below the schema's floor of 20 installs into
\\fBother\\fR, and prints one \\fIcohort installs\\fR line per row, with \\fBother\\fR last.
.TP
.B rang telemetry show
[\\-\\-send] [\\-\\-payload \\fIfile\\fR]. Prints the next report before it is sent: the exact bytes
that \\fB\\-\\-send\\fR would post, as compact one\\-line JSON ending in a newline. When telemetry
is off it prints \\fBoff\\fR and sends nothing. With \\fB\\-\\-payload \\fIfile\\fR it validates that
prepared report against the schema instead of building one, prints those exact bytes if they
are allowed, and exits 1 with a line on stderr saying it was dropped otherwise; with
\\fB\\-\\-send\\fR a dropped payload results in zero packets. The preview is printed and flushed
before anything is sent; if the send fails, the preview has still been shown, nothing is
logged, and the exit status is nonzero. If the preview itself cannot be written or flushed,
nothing is sent or logged and the exit status is nonzero. \\fB\\-\\-send\\fR posts those exact bytes to
\\fI<endpoint>/report\\fR (HTTP only to a loopback host:port for tests, refused for any other
HTTP address; HTTPS keeps the full \\fIhttps://\\fR URL with TLS verification on and redirects
disabled, using curl with \\fB\\-\\-proto =https \\-\\-max\\-redirs 0\\fR, else wget with
\\fB\\-\\-max\\-redirect=0\\fR) and appends them to the local log under
\\fI/data/logs/telemetry/sent.jsonl\\fR (or \\fI<RANG_TELEMETRY_ROOT>/logs/sent.jsonl\\fR).
.TP
.B rang telemetry forget
Uses the last recorded install id (even after \\fBoff\\fR), sends a delete request for that id
to \\fI<endpoint>/forget\\fR, then rotates the id and tries to remove pending local crash,
counter and machine\\-class files. Missing files count as clean; a real removal error (not
\\fBNotFound\\fR) is reported as incomplete local cleanup with the paths that could not be
removed, and the exit status is nonzero even if the remote delete succeeded. Rotation and
state write happen regardless; the local reset is never claimed to be complete when a removal
failed. \\fB\\-\\-json\\fR prints \\fB{\"ok\":true}\\fR only when everything succeeded,
\\fB{\"ok\":false,\"partial\":true}\\fR when only local cleanup failed, and \\fB{\"ok\":false}\\fR
when the remote delete failed too. With no recorded install id there is nothing to delete and
no request is sent.
.PP
The pinned default endpoint is \\fIhttps://telemetry.invalid/v1\\fR (a reserved non\\-routing
address: the backend is task T11.10 and its address is not decided yet).
\\fBRANG_TELEMETRY_ENDPOINT\\fR overrides it; \\fBRANG_TELEMETRY_ROOT\\fR,
\\fBRANG_TELEMETRY_OS_RELEASE\\fR and \\fBRANG_TELEMETRY_NOW\\fR override the state root,
the os\\-release file and the clock for tests. Absence of /data is handled: state and logs
are only written when a verb needs them, and an unwritable root is reported as an error.
";
