//! The opt-in telemetry client (T09.10, D01.9, D09.12, X12).
//!
//! `rang telemetry` is off until the user turns it on; there are two independent switches,
//! `crash` and `usage`, and no `hardware` switch. Every report is checked against
//! `telemetry/schema.json` before it is printed or sent: a field outside the schema (at any
//! depth) is dropped, never sent. On `beta`, machine-class fields are forbidden by the schema
//! itself; on `stable`, a machine-class cohort below the schema's floor is folded into `other`.
//!
//! The install id is 128 random bits from /dev/urandom, rotated every 30 days, never derived
//! from hardware. State lives under `RANG_TELEMETRY_ROOT` (default `/data/telemetry`), sent
//! reports are logged under `RANG_TELEMETRY_ROOT/logs` (default `/data/logs/telemetry`).
//! Every path and the endpoint can be pointed at a test root: no test needs /data or a network.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::json::{self, Value};

/// The one allowlist (X12), embedded at compile time so the client and the reviewed file
/// cannot drift apart.
pub const SCHEMA_TEXT: &str = include_str!("../../telemetry/schema.json");

/// Pin to a reserved, non-routing address (RFC 2606) until the backend address is decided
/// (D11.9, T11.10). No report can leave the machine by accident with this default.
pub const DEFAULT_ENDPOINT: &str = "https://telemetry.invalid/v1";

const ID_ROTATION_SECS: u64 = 30 * 86400;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const IO_TIMEOUT: Duration = Duration::from_secs(3);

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
shown as its own row (R09.8).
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

#[derive(Debug, Clone)]
struct Env {
    root: PathBuf,
    log_dir: PathBuf,
    os_release: PathBuf,
    endpoint: String,
    now: u64,
}

impl Env {
    fn from_env() -> Result<Self, String> {
        let override_root = std::env::var_os("RANG_TELEMETRY_ROOT").map(PathBuf::from);
        let log_dir = match &override_root {
            Some(r) => r.join("logs"),
            None => PathBuf::from("/data/logs/telemetry"),
        };
        let root = override_root.unwrap_or_else(|| PathBuf::from("/data/telemetry"));
        let os_release = std::env::var_os("RANG_TELEMETRY_OS_RELEASE")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/etc/os-release"));
        let endpoint = std::env::var("RANG_TELEMETRY_ENDPOINT").unwrap_or_else(|_| DEFAULT_ENDPOINT.to_string());
        let now = match std::env::var("RANG_TELEMETRY_NOW") {
            Ok(s) => s.parse::<u64>().map_err(|_| "RANG_TELEMETRY_NOW is not a unix timestamp".to_string())?,
            Err(_) => SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs(),
        };
        if !(endpoint.starts_with("https://") || endpoint.starts_with("http://")) {
            return Err("endpoint must start with https:// or http://".to_string());
        }
        Ok(Env { root, log_dir, os_release, endpoint: endpoint.trim_end_matches('/').to_string(), now })
    }

    fn state_path(&self) -> PathBuf { self.root.join("state.json") }
    fn counters_path(&self) -> PathBuf { self.root.join("counters.json") }
    fn machine_path(&self) -> PathBuf { self.root.join("machine-class.json") }
    fn crash_path(&self) -> PathBuf { self.root.join("pending-crash.json") }
    fn log_path(&self) -> PathBuf { self.log_dir.join("sent.jsonl") }
}

#[derive(Debug, Clone, Default)]
struct State {
    crash: bool,
    usage: bool,
    machine_class: bool,
    install_id: Option<String>,
    install_id_at: u64,
}

impl State {
    fn off(&self) -> bool { !self.crash && !self.usage }

    fn to_value(&self) -> Value {
        let mut m = Vec::new();
        m.push(("crash".into(), Value::Bool(self.crash)));
        m.push(("usage".into(), Value::Bool(self.usage)));
        m.push(("machine_class".into(), Value::Bool(self.machine_class)));
        if let Some(id) = &self.install_id {
            m.push(("install_id".into(), Value::Str(id.clone())));
            m.push(("install_id_at".into(), Value::Num(self.install_id_at.to_string())));
        }
        Value::Obj(m)
    }

    fn from_value(v: &Value) -> Result<Self, String> {
        let flag = |k: &str| -> Result<bool, String> {
            match v.get(k) {
                None => Ok(false),
                Some(Value::Bool(b)) => Ok(*b),
                Some(_) => Err(format!("state: {k} is not a boolean")),
            }
        };
        let install_id = match v.get("install_id") {
            None => None,
            Some(Value::Str(s)) if s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) => Some(s.clone()),
            Some(_) => return Err("state: invalid install id".into()),
        };
        let install_id_at = match v.get("install_id_at") {
            None => 0,
            Some(Value::Num(n)) => n.parse::<u64>().map_err(|_| "state: invalid install_id_at".to_string())?,
            Some(_) => return Err("state: invalid install_id_at".into()),
        };
        Ok(State { crash: flag("crash")?, usage: flag("usage")?, machine_class: flag("machine_class")?, install_id, install_id_at })
    }

    fn read(env: &Env) -> Self {
        match std::fs::read_to_string(env.state_path()) {
            Ok(text) => match json::parse(&text).ok().as_ref().and_then(|v| Self::from_value(v).ok()) {
                Some(s) => s,
                None => State::default(),
            },
            Err(_) => State::default(),
        }
    }

    fn write(&self, env: &Env) -> Result<(), String> {
        let text = format!("{}\n", serialize(&self.to_value()));
        write_atomic(&env.state_path(), text.as_bytes(), 0o600)
    }
}

fn write_atomic(path: &Path, bytes: &[u8], mode: u32) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(&tmp)
        .map_err(|e| format!("{}: {e}", tmp.display()))?;
    f.write_all(bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(())
}

#[derive(Debug, Clone)]
struct System {
    os_version: String,
    channel: String,
    variant: String,
}

fn os_release_value(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(&format!("{key}=")) {
            return Some(rest.trim_matches('"').to_string());
        }
    }
    None
}

fn read_system(env: &Env) -> System {
    let text = std::fs::read_to_string(&env.os_release).unwrap_or_default();
    System {
        os_version: os_release_value(&text, "VERSION_ID").unwrap_or_else(|| "0.0.0".into()),
        channel: os_release_value(&text, "CHANNEL").unwrap_or_else(|| "stable".into()),
        variant: os_release_value(&text, "VARIANT_ID").unwrap_or_else(|| "core-vm".into()),
    }
}

/// Nothing about the machine enters the install id: 128 random bits read from /dev/urandom.
fn random_install_id() -> Result<String, String> {
    use std::io::Read;
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    let mut b = [0u8; 16];
    f.read_exact(&mut b).map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    let mut s = String::with_capacity(32);
    for x in b {
        s.push_str(&format!("{x:02x}"));
    }
    Ok(s)
}

fn ensure_install_id(state: &mut State, env: &Env) -> Result<String, String> {
    let fresh = match &state.install_id {
        Some(id) if env.now.saturating_sub(state.install_id_at) < ID_ROTATION_SECS => id.clone(),
        _ => {
            let id = random_install_id()?;
            state.install_id = Some(id.clone());
            state.install_id_at = env.now;
            id
        }
    };
    Ok(fresh)
}

/// Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm), and back.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

fn iso_week(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let weekday = (days + 3).rem_euclid(7) as i64; // Monday = 0, Thursday = 3
    let thursday = days - weekday + 3;
    let (iso_year, _, _) = civil_from_days(thursday);
    let jan4 = days_from_civil(iso_year, 1, 4);
    let week = ((thursday - jan4) / 7) + 1;
    format!("{iso_year:04}-W{week:02}")
}

/// Compact, canonical JSON: keys are emitted in the vector's order, no whitespace.
pub fn serialize(v: &Value) -> String {
    let mut s = String::new();
    write_value(v, &mut s);
    s
}

fn write_value(v: &Value, s: &mut String) {
    match v {
        Value::Null => s.push_str("null"),
        Value::Bool(b) => s.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => s.push_str(n),
        Value::Str(t) => s.push_str(&json::quote(t)),
        Value::Arr(items) => {
            s.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 { s.push(','); }
                write_value(item, s);
            }
            s.push(']');
        }
        Value::Obj(members) => {
            s.push('{');
            for (i, (k, val)) in members.iter().enumerate() {
                if i > 0 { s.push(','); }
                s.push_str(&json::quote(k));
                s.push(':');
                write_value(val, s);
            }
            s.push('}');
        }
    }
}

struct Schema<'a> {
    root: &'a Value,
}

impl<'a> Schema<'a> {
    fn parse() -> Result<Schema<'static>, String> {
        // Leaked once: the parsed schema is immutable for the life of the process.
        let v = json::parse(SCHEMA_TEXT).map_err(|e| format!("broken telemetry schema: {e}"))?;
        Ok(Schema { root: Box::leak(Box::new(v)) })
    }
    fn get(&self, key: &str) -> Option<&'a Value> { self.root.get(key) }
    fn report(&self) -> &'a Value { self.get("report").unwrap_or(&Value::Null) }
    fn class(&self, name: &str) -> Option<&'a Value> { self.get("classes").and_then(|c| c.get(name)) }
    fn def(&self, name: &str) -> Option<&'a Value> { self.get("$defs").and_then(|d| d.get(name)) }
    fn forbidden_classes(&self, channel: &str) -> Vec<&'a str> {
        self.get("channel_constraints")
            .and_then(|c| c.get(channel))
            .and_then(|c| c.get("forbid_classes"))
            .and_then(|a| a.as_arr())
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default()
    }
    fn cohort_floor(&self) -> u64 {
        self.get("cohort_floor")
            .and_then(|f| f.get("min_installs"))
            .and_then(|v| match v { Value::Num(n) => n.parse().ok(), _ => None })
            .unwrap_or(20)
    }
    fn max_bytes(&self) -> usize {
        self.get("max_bytes")
            .and_then(|v| match v { Value::Num(n) => n.parse().ok(), _ => None })
            .unwrap_or(8192)
    }
}

/// Validates one value against a JSON Schema subset used by telemetry/schema.json.
/// `$ref` resolves inside `$defs`. Unknown keys in an object are always refused.
fn validate_value(schema: &Schema, spec: &Value, v: &Value, path: &str) -> Result<(), String> {
    if let Some(r) = spec.get("$ref").and_then(|x| x.as_str()) {
        let name = r.strip_prefix("#/$defs/").ok_or_else(|| format!("{path}: unsupported $ref {r}"))?;
        let def = schema.def(name).ok_or_else(|| format!("{path}: unknown $defs/{name}"))?;
        return validate_value(schema, def, v, path);
    }
    if let Some(enum_vals) = spec.get("enum").and_then(|e| e.as_arr()) {
        if !enum_vals.contains(v) {
            return Err(format!("{path}: value is not one of the allowed values"));
        }
    }
    match spec.get("type").and_then(|t| t.as_str()) {
        Some("integer") => match v {
            Value::Num(n) if n.parse::<i64>().is_ok() => {}
            _ => return Err(format!("{path}: expected an integer")),
        },
        Some("string") => match v {
            Value::Str(s) => {
                if let Some(pat) = spec.get("pattern").and_then(|p| p.as_str()) {
                    if !Regex::new(pat).map_err(|e| format!("{path}: bad schema pattern: {e}"))?.is_match(s) {
                        return Err(format!("{path}: value does not match the schema format"));
                    }
                }
            }
            _ => return Err(format!("{path}: expected a string")),
        },
        Some("array") => match v {
            Value::Arr(items) => {
                if let Some(max) = spec.get("maxItems").and_then(|n| n.as_str()).and_then(|n| n.parse::<usize>().ok()) {
                    if items.len() > max { return Err(format!("{path}: too many items")); }
                }
                if let Some(item_spec) = spec.get("items") {
                    for (i, item) in items.iter().enumerate() {
                        validate_value(schema, item_spec, item, &format!("{path}[{i}]"))?;
                    }
                }
            }
            _ => return Err(format!("{path}: expected an array")),
        },
        Some("object") => match v {
            Value::Obj(members) => {
                let props = spec.get("properties");
                let extra_closed = spec.get("additionalProperties") == Some(&Value::Bool(false));
                let mut seen = BTreeSet::new();
                for (k, val) in members {
                    let sub = format!("{path}.{k}");
                    match props.and_then(|p| p.get(k)) {
                        Some(field_spec) => validate_value(schema, field_spec, val, &sub)?,
                        None if extra_closed => return Err(format!("dropped: unknown field {sub}")),
                        None => {}
                    }
                    seen.insert(k.as_str());
                }
                if let Some(req) = spec.get("required").and_then(|r| r.as_arr()) {
                    for r in req {
                        if let Some(r) = r.as_str() {
                            if !seen.contains(r) { return Err(format!("{path}: missing required field {r}")); }
                        }
                    }
                }
                if let Some(ap) = spec.get("additionalProperties").and_then(|x| x.as_obj()) {
                    let _ = ap; // handled through `properties` above
                }
            }
            _ => return Err(format!("{path}: expected an object")),
        },
        Some(other) => return Err(format!("{path}: unsupported schema type {other}")),
        None => {}
    }
    if let (Some(min), Value::Num(n)) = (spec.get("minimum").and_then(|x| x.as_str()), v) {
        if let (Ok(min), Ok(val)) = (min.parse::<i64>(), n.parse::<i64>()) {
            if val < min { return Err(format!("{path}: below the minimum")); }
        }
    }
    if let (Some(max), Value::Num(n)) = (spec.get("maximum").and_then(|x| x.as_str()), v) {
        if let (Ok(max), Ok(val)) = (max.parse::<i64>(), n.parse::<i64>()) {
            if val > max { return Err(format!("{path}: above the maximum")); }
        }
    }
    Ok(())
}

/// Checks a whole report against the schema: types, formats, required fields, class switches
/// and channel constraints. Any unknown field, anywhere, drops the report.
fn validate_report(schema: &Schema, report: &Value, channel: &str, state: &State) -> Result<(), String> {
    validate_value(schema, schema.report(), report, "report")?;
    let forbidden = schema.forbidden_classes(channel);
    for name in ["crash", "usage", "machine_class"] {
        let Some(class) = schema.class(name) else { continue };
        let fields: Vec<&str> = class.get("fields").and_then(|f| f.as_arr()).map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        let present = fields.iter().any(|f| report.get(f).is_some());
        if forbidden.contains(&name) && present {
            return Err(format!("dropped: class {name} is forbidden on channel {channel}"));
        }
        let switch = class.get("switch").and_then(|v| v.as_str());
        let enabled = match switch {
            Some("crash") => state.crash,
            Some("usage") => state.usage,
            Some("machine_class") => state.machine_class,
            _ => true,
        };
        if present && !enabled {
            return Err(format!("dropped: class {name} is not enabled"));
        }
        if let Some(needs) = class.get("requires_switch").and_then(|v| v.as_str()) {
            let on = match needs {
                "crash" => state.crash,
                "usage" => state.usage,
                "machine_class" => state.machine_class,
                _ => false,
            };
            if present && !on {
                return Err(format!("dropped: class {name} requires {needs}"));
            }
        }
        if enabled && present && !forbidden.contains(&name) {
            if let Some(req) = class.get("required").and_then(|r| r.as_arr()) {
                for r in req {
                    if let Some(r) = r.as_str() {
                        if report.get(r).is_none() { return Err(format!("dropped: class {name} needs field {r}")); }
                    }
                }
            }
        }
    }
    if serialize(report).len() > schema.max_bytes() {
        return Err("dropped: report exceeds 8192 bytes".into());
    }
    Ok(())
}

fn read_optional_object(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    json::parse(&text).ok()
}

/// Builds the next report. All optional inputs are local JSON objects under the state root:
/// counters.json, machine-class.json, pending-crash.json. Nothing is read from hardware.
fn build_report(schema: &Schema, env: &Env, state: &State, sys: &System) -> Result<String, String> {
    let mut fields: Vec<(String, Value)> = Vec::new();
    let order: Vec<&str> = schema.report().get("properties").and_then(|p| p.as_obj()).map(|m| m.iter().map(|(k, _)| k.as_str()).collect()).unwrap_or_default();
    let mut pick = |values: &Value| {
        for name in &order {
            if let Some(v) = values.get(name) {
                if !fields.iter().any(|(k, _)| k == name) {
                    fields.push(((*name).to_string(), v.clone()));
                }
            }
        }
    };
    let install_id = state.install_id.as_deref().ok_or("no install id")?;
    let mut always = Vec::new();
    always.push(("schema_version".into(), Value::Num("1".into())));
    always.push(("os_version".into(), Value::Str(sys.os_version.clone())));
    always.push(("channel".into(), Value::Str(sys.channel.clone())));
    always.push(("variant".into(), Value::Str(sys.variant.clone())));
    always.push(("install_id".into(), Value::Str(install_id.to_string())));
    always.push(("week".into(), Value::Str(iso_week(env.now))));
    pick(&Value::Obj(always));

    if state.crash {
        if let Some(crash) = read_optional_object(&env.crash_path()) {
            pick(&crash);
        }
    }
    if state.usage {
        let default_usage = vec![
            ("boots".into(), Value::Num("0".into())),
            ("update_outcomes".into(), Value::Obj(vec![
                ("ok".into(), Value::Num("0".into())),
                ("failed".into(), Value::Num("0".into())),
                ("skipped".into(), Value::Num("0".into())),
            ])),
            ("rebuilds".into(), Value::Num("0".into())),
            ("add_try_counts".into(), Value::Obj(vec![
                ("add".into(), Value::Num("0".into())),
                ("try".into(), Value::Num("0".into())),
            ])),
            ("views_opened".into(), Value::Num("0".into())),
            ("views_generated".into(), Value::Num("0".into())),
            ("agent_provider_kind".into(), Value::Obj(vec![
                ("claude".into(), Value::Num("0".into())),
                ("local".into(), Value::Num("0".into())),
                ("other".into(), Value::Num("0".into())),
            ])),
        ];
        let usage = read_optional_object(&env.counters_path()).unwrap_or(Value::Obj(default_usage));
        pick(&usage);
        if state.machine_class && !schema.forbidden_classes(&sys.channel).contains(&"machine_class") {
            if let Some(machine) = read_optional_object(&env.machine_path()) {
                pick(&machine);
            }
        }
    }
    let report = Value::Obj(fields);
    validate_report(schema, &report, &sys.channel, state)?;
    Ok(format!("{}\n", serialize(&report)))
}

/// The exact transport a request will use, decided before any connection, helper call or
/// log write. `Https` keeps the full `https://` URL and disables redirects and TLS
/// verification bypass; `HttpLoopback` is only for a loopback test endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TransportPlan {
    HttpLoopback { addr: SocketAddr, host: String, path: String },
    Https { url: String, curl_args: Vec<String>, wget_args: Vec<String> },
}

pub(crate) fn transport_plan(endpoint: &str, suffix: &str, body_file: &str) -> Result<TransportPlan, String> {
    let full = format!("{}/{}", endpoint.trim_end_matches('/'), suffix);
    let http_only = "HTTP is only allowed to a loopback host:port (use HTTPS for the project endpoint)";
    if let Some(rest) = full.strip_prefix("http://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let addr: SocketAddr = authority.parse().map_err(|_| http_only.to_string())?;
        if !addr.ip().is_loopback() {
            return Err(http_only.to_string());
        }
        let host = if addr.is_ipv6() { format!("[{}]", addr.ip()) } else { addr.ip().to_string() };
        return Ok(TransportPlan::HttpLoopback { addr, host, path: path.to_string() });
    }
    if let Some(url) = full.strip_prefix("https://") {
        if url.contains('@') {
            return Err("HTTPS endpoint must not carry credentials".into());
        }
        let curl_args = vec![
            "-fsS".into(), "--max-time".into(), "5".into(),
            "--max-redirs".into(), "0".into(), "--proto".into(), "=https".into(),
            "-X".into(), "POST".into(), "--data-binary".into(), format!("@{body_file}"),
            "--".into(), full.clone(),
        ];
        let wget_args = vec![
            "-q".into(), "-T".into(), "5".into(), "-t".into(), "1".into(),
            "--max-redirect=0".into(), "--post-file".into(), body_file.to_string(),
            "-O".into(), "/dev/null".into(), "--".into(), full.clone(),
        ];
        return Ok(TransportPlan::Https { url: full, curl_args, wget_args });
    }
    Err("endpoint must start with https:// or http://".into())
}

/// Sends bytes to a pinned endpoint: direct HTTP/1.1 to a loopback host:port for tests,
/// HTTPS through curl or wget otherwise. Fail-closed on transport policy: anything other
/// than `https://` or a loopback `http://` is refused before any connection or log write.
/// No shell is used; TLS verification stays on and redirects are disabled.
fn send(endpoint: &str, suffix: &str, body: &[u8]) -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!("rang-telemetry-{}.json", std::process::id()));
    match transport_plan(endpoint, suffix, tmp.to_str().unwrap_or(""))? {
        TransportPlan::HttpLoopback { addr, host, path } => {
            let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).map_err(|e| format!("connect: {e}"))?;
            stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;
            stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(|e| e.to_string())?;
            let head = format!(
                "POST /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).map_err(|e| format!("write: {e}"))?;
            stream.write_all(body).map_err(|e| format!("write: {e}"))?;
            use std::io::Read;
            let mut response = Vec::new();
            stream.read_to_end(&mut response).map_err(|e| format!("read: {e}"))?;
            let status = String::from_utf8_lossy(&response);
            let line = status.lines().next().unwrap_or("");
            if !line.contains(" 2") {
                return Err(format!("endpoint answered {line}"));
            }
            Ok(())
        }
        TransportPlan::Https { url, curl_args, wget_args } => {
            write_atomic(&tmp, body, 0o600)?;
            let result = run_helper("curl", &curl_args).or_else(|_| run_helper("wget", &wget_args));
            let _ = std::fs::remove_file(&tmp);
            result.map_err(|e| format!("HTTPS POST to {url} failed: {e}"))
        }
    }
}

fn run_helper(program: &str, args: &[String]) -> Result<(), String> {
    use std::process::Command;
    let status = Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("{program}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{program} failed")) }
}

fn log_sent(env: &Env, body: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::create_dir_all(&env.log_dir).map_err(|e| format!("{}: {e}", env.log_dir.display()))?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(env.log_path())
        .map_err(|e| format!("{}: {e}", env.log_path().display()))?;
    f.write_all(body).map_err(|e| format!("{}: {e}", env.log_path().display()))
}

/// Aggregates a simulated weekly cohort reply using the schema's floor: a row below
/// `min_installs` is folded into `other`, never shown as its own row (R09.8). The floor
/// applies uniformly to every row of the reply; machine-class fields are already refused
/// in payloads on `beta` by the schema. Returns lines "cohort installs", with other last.
fn cohort_rows(schema: &Schema, reply: &Value, channel: &str) -> Result<Vec<String>, String> {
    validate_value(schema, schema.get("cohort_reply").unwrap_or(&Value::Null), reply, "cohort_reply")?;
    if reply.get("channel").and_then(|v| v.as_str()) != Some(channel) {
        return Err("cohort reply is for another channel".into());
    }
    let floor = schema.cohort_floor();
    let rows = reply.get("rows").and_then(|v| v.as_arr()).ok_or("cohort reply has no rows")?;
    let mut other = 0u64;
    let mut shown: Vec<(String, u64)> = Vec::new();
    for row in rows {
        let cohort = row.get("cohort").and_then(|v| v.as_str()).unwrap_or("");
        let installs = row.get("installs")
            .and_then(|v| match v { Value::Num(n) => n.parse::<u64>().ok(), _ => None })
            .unwrap_or(0);
        if installs < floor {
            other += installs;
        } else {
            shown.push((cohort.to_string(), installs));
        }
    }
    shown.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<String> = shown.iter().map(|(c, n)| format!("{c} {n}")).collect();
    if other > 0 {
        out.push(format!("other {other}"));
    }
    Ok(out)
}

fn parse_flags(args: &[String], allowed: &[&str], values_allowed: &[&str]) -> Result<(BTreeSet<String>, BTreeMap<String, String>), String> {
    let mut flags = BTreeSet::new();
    let mut values = BTreeMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if values_allowed.contains(&a) {
            i += 1;
            let val = args.get(i).ok_or_else(|| format!("{a}: missing file"))?.clone();
            if val.starts_with('-') { return Err(format!("{a}: missing file")); }
            values.insert(a.to_string(), val);
        } else if allowed.contains(&a) {
            flags.insert(a.to_string());
        } else if a.starts_with('-') {
            return Err(format!("unknown flag: {a}"));
        } else {
            return Err(format!("unexpected argument: {a}"));
        }
        i += 1;
    }
    Ok((flags, values))
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match Env::from_env() {
        Ok(env) => run_with_env(args, &env, out, err),
        Err(e) => {
            let _ = writeln!(err, "rang telemetry: {e}");
            1
        }
    }
}

/// Same client with an explicit environment, for tests that use a scratch root.
fn run_with_env(args: &[String], env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let verb = match args.first().map(String::as_str) {
        Some(v) => v,
        None => {
            let _ = writeln!(err, "usage: rang telemetry <on|off|status|show|forget>");
            return 2;
        }
    };
    let rest = &args[1..];
    match run_inner(verb, rest, env, out, err) {
        Ok(()) => 0,
        Err((2, msg)) => {
            let _ = writeln!(err, "rang telemetry {verb}: {msg}");
            2
        }
        Err((_, msg)) => {
            let _ = writeln!(err, "rang telemetry {verb}: {msg}");
            1
        }
    }
}

type ClientErr = (u8, String);
fn bad(msg: impl Into<String>) -> ClientErr { (1, msg.into()) }
fn usage(msg: impl Into<String>) -> ClientErr { (2, msg.into()) }

/// Delivers the preview before any network work; a write or flush error stops the verb.
fn emit_preview(out: &mut dyn Write, bytes: &str) -> Result<(), String> {
    out.write_all(bytes.as_bytes()).map_err(|e| format!("cannot print preview: {e}; nothing sent or logged"))?;
    out.flush().map_err(|e| format!("cannot flush preview: {e}; nothing sent or logged"))?;
    Ok(())
}

fn run_inner(verb: &str, args: &[String], env: &Env, out: &mut dyn Write, _err: &mut dyn Write) -> Result<(), ClientErr> {
    if verb == "--help" {
        let _ = write!(out, "{HELP}");
        return Ok(());
    }
    let schema = Schema::parse().map_err(bad)?;
    let sys = read_system(env);
    let mut state = State::read(env);

    match verb {
        "on" => {
            let (mut flags, _) = parse_flags(args, &["--crash", "--usage", "--machine-class", "--json"], &[]).map_err(usage)?;
            let json = flags.remove("--json");
            let want_crash = flags.contains("--crash");
            let want_usage = flags.contains("--usage");
            let want_machine = flags.contains("--machine-class");
            if want_machine && !want_usage && !state.usage {
                return Err(usage("--machine-class requires --usage"));
            }
            if want_machine && schema.forbidden_classes(&sys.channel).contains(&"machine_class") {
                return Err(usage(format!("--machine-class is forbidden on channel {}", sys.channel)));
            }
            if !want_crash && !want_usage && !want_machine {
                state.crash = true;
                state.usage = true;
                state.machine_class = false;
            } else {
                state.crash |= want_crash;
                state.usage |= want_usage;
                state.machine_class |= want_machine;
            }
            ensure_install_id(&mut state, env).map_err(bad)?;
            state.write(env).map_err(bad)?;
            if json {
                let _ = writeln!(out, "{{\"ok\":true}}");
            } else {
                let _ = writeln!(out, "on: crash={} usage={} machine_class={}", state.crash, state.usage, state.machine_class);
            }
        }
        "off" => {
            let (mut flags, _) = parse_flags(args, &["--crash", "--usage", "--machine-class", "--json"], &[]).map_err(usage)?;
            let json = flags.remove("--json");
            // Keep the recorded install id on opt-out so a later `forget` still asks for
            // deletion of the id that was actually used.
            if flags.is_empty() {
                state.crash = false;
                state.usage = false;
                state.machine_class = false;
            } else {
                if flags.contains("--crash") { state.crash = false; }
                if flags.contains("--usage") { state.usage = false; state.machine_class = false; }
                if flags.contains("--machine-class") { state.machine_class = false; }
            }
            if state.off() { state.machine_class = false; }
            state.write(env).map_err(bad)?;
            let _ = writeln!(out, "{}", if json { "{\"ok\":true}" } else { "off" });
        }
        "status" => {
            let (flags, values) = parse_flags(args, &["--json"], &["--cohorts"]).map_err(usage)?;
            let json = flags.contains("--json");
            if let Some(path) = values.get("--cohorts") {
                let text = std::fs::read_to_string(path).map_err(|e| bad(format!("{path}: {e}")))?;
                let reply = json::parse(&text).map_err(|e| bad(format!("{path}: {e}")))?;
                let rows = cohort_rows(&schema, &reply, &sys.channel).map_err(bad)?;
                if json {
                    let v = Value::Obj(vec![("rows".into(), Value::Arr(rows.iter().map(|r| Value::Str(r.clone())).collect()))]);
                    let _ = writeln!(out, "{}", serialize(&v));
                } else {
                    for row in rows { let _ = writeln!(out, "{row}"); }
                }
                return Ok(());
            }
            if json {
                let v = Value::Obj(vec![
                    ("off".into(), Value::Bool(state.off())),
                    ("crash".into(), Value::Bool(state.crash)),
                    ("usage".into(), Value::Bool(state.usage)),
                    ("machine_class".into(), Value::Bool(state.machine_class)),
                    ("channel".into(), Value::Str(sys.channel.clone())),
                    ("endpoint".into(), Value::Str(env.endpoint.clone())),
                ]);
                let _ = writeln!(out, "{}", serialize(&v));
            } else if state.off() {
                let _ = writeln!(out, "off");
            } else {
                let _ = writeln!(out, "on");
                let _ = writeln!(out, "crash={}", state.crash);
                let _ = writeln!(out, "usage={}", state.usage);
                let _ = writeln!(out, "machine_class={}", state.machine_class);
                let _ = writeln!(out, "channel={}", sys.channel);
                let _ = writeln!(out, "endpoint={}", env.endpoint);
            }
        }
        "show" => {
            let (flags, values) = parse_flags(args, &["--send", "--json"], &["--payload"]).map_err(usage)?;
            let do_send = flags.contains("--send");
            let payload_path = values.get("--payload").map(String::as_str);
            if state.off() {
                if do_send { return Err(bad("telemetry is off: nothing sent")); }
                let _ = writeln!(out, "{}", if flags.contains("--json") { "{\"off\":true}" } else { "off" });
                return Ok(());
            }
            // Rotate an old install id on the ordinary report path and persist it before
            // building the preview, so preview and sent bytes use the same current id.
            let before_rotation = state.install_id.clone();
            ensure_install_id(&mut state, env).map_err(bad)?;
            if state.install_id != before_rotation {
                state.write(env).map_err(bad)?;
            }
            let bytes = match payload_path {
                Some(path) => {
                    let text = std::fs::read_to_string(path).map_err(|e| bad(format!("{path}: {e}")))?;
                    let value = json::parse(&text).map_err(|e| bad(format!("dropped: {path}: {e}")))?;
                    validate_report(&schema, &value, &sys.channel, &state).map_err(bad)?;
                    format!("{}\n", serialize(&value))
                }
                None => build_report(&schema, env, &state, &sys).map_err(|e| {
                    if do_send { bad(format!("{e}: nothing sent")) } else { bad(e) }
                })?,
            };
            // Print and flush the exact preview before sending (D09.12). If the preview
            // cannot be delivered, nothing is sent or logged. The printed bytes and the
            // sent/logged bytes come from this one String.
            emit_preview(out, &bytes).map_err(bad)?;
            if do_send {
                send(&env.endpoint, "report", bytes.as_bytes()).map_err(|e| bad(format!("{e}: nothing logged")))?;
                log_sent(env, bytes.as_bytes()).map_err(bad)?;
            }
        }
        "forget" => {
            let (flags, _) = parse_flags(args, &["--json"], &[]).map_err(usage)?;
            let json = flags.contains("--json");
            // Use the last recorded id (even after `off`), never invent one just to delete it.
            let Some(id) = state.install_id.clone() else {
                let line = if json { "{\"ok\":true}".to_string() } else { "forget: no install id recorded; nothing to delete".to_string() };
                let _ = writeln!(out, "{line}");
                return Ok(());
            };
            let request = Value::Obj(vec![
                ("action".into(), Value::Str("forget".into())),
                ("schema_version".into(), Value::Num("1".into())),
                ("install_id".into(), Value::Str(id)),
            ]);
            validate_value(&schema, schema.get("forget_request").unwrap_or(&Value::Null), &request, "forget_request").map_err(bad)?;
            let bytes = format!("{}\n", serialize(&request));
            let sent = send(&env.endpoint, "forget", bytes.as_bytes());
            // Rotation and state write happen regardless of the remote outcome, so the old
            // id is never used again even when switches are off.
            state.install_id = None;
            state.install_id_at = 0;
            ensure_install_id(&mut state, env).map_err(bad)?;
            state.write(env).map_err(bad)?;
            let mut problems: Vec<String> = Vec::new();
            if let Err(e) = &sent {
                problems.push(format!("remote delete request failed ({e})"));
            }
            // A missing pending file is already clean; any other error is a real cleanup failure.
            for p in [env.crash_path(), env.counters_path(), env.machine_path()] {
                match std::fs::remove_file(&p) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => problems.push(format!("could not remove {} ({e})", p.display())),
                }
            }
            if sent.is_ok() {
                if let Err(e) = log_sent(env, bytes.as_bytes()) {
                    problems.push(format!("local sent log not written ({e})"));
                }
            }
            if problems.is_empty() {
                let _ = writeln!(out, "{}", if json { "{\"ok\":true}" } else { "forget: delete requested, install id rotated and local data cleared" });
            } else {
                let partial = sent.is_ok();
                let line = if json {
                    if partial { "{\"ok\":false,\"partial\":true}".to_string() } else { "{\"ok\":false}".to_string() }
                } else if partial {
                    format!("forget: delete requested and install id rotated, but local cleanup incomplete ({})", problems.join("; "))
                } else if problems.len() == 1 {
                    "forget: local install id rotated and pending data cleared (remote delete failed)".to_string()
                } else {
                    format!("forget: local install id rotated, but cleanup incomplete (remote delete failed; {})", problems[1..].join("; "))
                };
                let _ = writeln!(out, "{line}");
                return Err(bad(problems.join("; ")));
            }
        }
        _ => return Err(usage(format!("unknown subcommand: {verb}"))),
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// A small backtracking matcher for the ASCII regular expressions used in
// telemetry/schema.json. Keeps the client dependency-free (no regex crate).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Node {
    Byte(u8),
    Any,
    Class(Vec<(u8, u8)>),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Repeat { node: Box<Node>, min: usize, max: Option<usize> },
}

struct Regex {
    node: Node,
    steps: usize,
}

impl Regex {
    fn new(pat: &str) -> Result<Self, String> {
        let s = pat.as_bytes();
        let mut p = Parser { s, i: 0 };
        let anchored_start = s.first() == Some(&b'^');
        if anchored_start { p.i += 1; }
        let anchored_end = s.last() == Some(&b'$');
        let end = if anchored_end { s.len() - 1 } else { s.len() };
        let node = p.alt(end)?;
        if p.i != end { return Err(format!("unparsed pattern at byte {}", p.i)); }
        Ok(Regex { node, steps: 0 })
    }

    fn is_match(&mut self, text: &str) -> bool {
        self.steps = 0;
        let b = text.as_bytes();
        self.match_positions(&self.node.clone(), b, 0).contains(&b.len())
    }

    /// All positions reachable after matching `node` starting at `pos`, in greedy order.
    fn match_positions(&mut self, node: &Node, s: &[u8], pos: usize) -> Vec<usize> {
        self.steps += 1;
        if self.steps > 20000 { return Vec::new(); }
        match node {
            Node::Byte(c) => if s.get(pos) == Some(c) { vec![pos + 1] } else { Vec::new() },
            Node::Any => if pos < s.len() { vec![pos + 1] } else { Vec::new() },
            Node::Class(ranges) => {
                match s.get(pos) {
                    Some(c) if ranges.iter().any(|(a, b)| c >= a && c <= b) => vec![pos + 1],
                    _ => Vec::new(),
                }
            }
            Node::Seq(items) => {
                let mut cur = vec![pos];
                for item in items {
                    let mut next = Vec::new();
                    for &p in &cur {
                        next.extend(self.match_positions(item, s, p));
                    }
                    cur = next;
                    if cur.is_empty() { break; }
                }
                cur
            }
            Node::Alt(options) => {
                let mut out = Vec::new();
                for opt in options {
                    out.extend(self.match_positions(opt, s, pos));
                }
                out
            }
            Node::Repeat { node, min, max } => {
                let mut layers = vec![vec![pos]];
                loop {
                    let last = layers.last().unwrap().clone();
                    if max.is_some_and(|m| layers.len() - 1 >= m) { break; }
                    let mut next = Vec::new();
                    for p in last {
                        next.extend(self.match_positions(node, s, p));
                    }
                    next.retain(|p| !layers.iter().any(|layer| layer.contains(p)));
                    if next.is_empty() { break; }
                    layers.push(next);
                }
                let mut out = Vec::new();
                for layer in layers.iter().skip(*min) {
                    out.extend(layer.iter().copied());
                }
                out.reverse();
                out
            }
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn alt(&mut self, end: usize) -> Result<Node, String> {
        let mut options = vec![self.seq(end)?];
        while self.i < end && self.s[self.i] == b'|' {
            self.i += 1;
            options.push(self.seq(end)?);
        }
        Ok(if options.len() == 1 { options.pop().unwrap() } else { Node::Alt(options) })
    }

    fn seq(&mut self, end: usize) -> Result<Node, String> {
        let mut items = Vec::new();
        while self.i < end && self.s[self.i] != b'|' && self.s[self.i] != b')' {
            let atom = self.atom(end)?;
            let (min, max) = match self.s.get(self.i) {
                Some(b'+') => { self.i += 1; (1, None) }
                Some(b'*') => { self.i += 1; (0, None) }
                Some(b'?') => { self.i += 1; (0, Some(1)) }
                Some(b'{') => {
                    self.i += 1;
                    let a = self.number()?;
                    let b = if self.s.get(self.i) == Some(&b',') {
                        self.i += 1;
                        if self.s.get(self.i) == Some(&b'}') { None } else { Some(self.number()?) }
                    } else { Some(a) };
                    if self.s.get(self.i) != Some(&b'}') { return Err("bad repetition".into()); }
                    self.i += 1;
                    (a, b)
                }
                _ => (1, Some(1)),
            };
            items.push(if min == 1 && max == Some(1) { atom } else { Node::Repeat { node: Box::new(atom), min, max } });
        }
        Ok(Node::Seq(items))
    }

    fn number(&mut self) -> Result<usize, String> {
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit()) { self.i += 1; }
        std::str::from_utf8(&self.s[start..self.i])
            .map_err(|_| "bad number".to_string())?
            .parse::<usize>()
            .map_err(|_| "bad number".to_string())
    }

    fn atom(&mut self, end: usize) -> Result<Node, String> {
        let c = self.s[self.i];
        self.i += 1;
        match c {
            b'\\' => {
                let e = *self.s.get(self.i).ok_or("dangling escape")?;
                self.i += 1;
                Ok(Node::Byte(e))
            }
            b'.' => Ok(Node::Any),
            b'[' => {
                let mut ranges = Vec::new();
                while self.i < end && self.s[self.i] != b']' {
                    let mut a = self.s[self.i];
                    self.i += 1;
                    if a == b'\\' {
                        a = *self.s.get(self.i).ok_or("dangling escape in class")?;
                        self.i += 1;
                    }
                    let b = if self.s.get(self.i) == Some(&b'-') && self.s.get(self.i + 1).is_some_and(|x| *x != b']') {
                        self.i += 1;
                        let mut b = self.s[self.i];
                        self.i += 1;
                        if b == b'\\' {
                            b = *self.s.get(self.i).ok_or("dangling escape in class")?;
                            self.i += 1;
                        }
                        b
                    } else { a };
                    ranges.push((a, b));
                }
                if self.i >= end { return Err("unterminated class".into()); }
                self.i += 1;
                Ok(Node::Class(ranges))
            }
            b'(' => {
                let node = self.alt(end)?;
                if self.s.get(self.i) != Some(&b')') { return Err("unterminated group".into()); }
                self.i += 1;
                Ok(node)
            }
            b')' => Err("unexpected )".into()),
            _ => Ok(Node::Byte(c)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(root: &str, channel: &str, now: u64) -> Env {
        let root = PathBuf::from(root);
        let os_release = root.join("os-release");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(&os_release, format!("ID={}\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL={channel}\n", env!("RANG_PRODUCT_ID"))).unwrap();
        Env { root: root.clone(), log_dir: root.join("logs"), os_release, endpoint: "http://127.0.0.1:1/v1".into(), now }
    }

    fn obj(pairs: Vec<(&str, Value)>) -> Value {
        Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    #[test]
    fn schema_is_valid_and_has_the_expected_classes() {
        let s = Schema::parse().unwrap();
        assert_eq!(s.get("schema_version"), Some(&Value::Num("1".into())));
        assert_eq!(s.forbidden_classes("beta"), vec!["machine_class"]);
        assert!(s.forbidden_classes("stable").is_empty());
        assert_eq!(s.cohort_floor(), 20);
        assert_eq!(s.class("always").unwrap().get("fields").unwrap().as_arr().unwrap().len(), 6);
        for name in ["crash", "usage", "machine_class"] {
            assert!(s.class(name).is_some(), "missing class {name}");
        }
    }

    #[test]
    fn schema_patterns_are_enforced() {
        assert!(Regex::new("^[0-9]+\\.[0-9]+\\.[0-9]+(-beta\\.[0-9]+)?$").unwrap().is_match("0.1.0"));
        assert!(Regex::new("^[0-9]+\\.[0-9]+\\.[0-9]+(-beta\\.[0-9]+)?$").unwrap().is_match("0.1.0-beta.2"));
        assert!(!Regex::new("^[0-9]+\\.[0-9]+\\.[0-9]+(-beta\\.[0-9]+)?$").unwrap().is_match("0.1"));
        assert!(Regex::new("^[0-9]{4}-W(0[1-9]|[1-4][0-9]|5[0-3])$").unwrap().is_match("2026-W01"));
        assert!(!Regex::new("^[0-9]{4}-W(0[1-9]|[1-4][0-9]|5[0-3])$").unwrap().is_match("2026-W54"));
        assert!(Regex::new("^[a-z][a-z0-9_-]{0,31}$").unwrap().is_match("os-netstate"));
        assert!(!Regex::new("^[a-z][a-z0-9_-]{0,31}$").unwrap().is_match("/etc/passwd"));
        assert!(Regex::new("^[A-Za-z_][A-Za-z0-9_:]{0,63}$").unwrap().is_match("os::boot::start"));
        assert!(!Regex::new("^[A-Za-z_][A-Za-z0-9_:]{0,63}$").unwrap().is_match("f(1, 2)"));
    }

    #[test]
    fn iso_week_matches_utc() {
        assert_eq!(iso_week(0), "1970-W01");
        assert_eq!(iso_week(1767139200), "2026-W01"); // 2025-12-31 12:00 UTC -> ISO 2026-W01
    }

    #[test]
    fn an_extra_field_anywhere_drops_the_report() {
        let s = Schema::parse().unwrap();
        let mut e = env("/tmp/opencode/t0910-extra", "stable", 1767225600);
        let mut st = State { crash: false, usage: true, machine_class: true, ..State::default() };
        st.install_id = Some("0123456789abcdef0123456789abcdef".into());
        e.endpoint = "http://127.0.0.1:1/v1".into();
        let good = build_report(&s, &e, &st, &read_system(&e)).unwrap();
        let v = json::parse(&good).unwrap();
        assert!(validate_report(&s, &v, "stable", &st).is_ok());

        let mut with_extra = v.clone();
        if let Value::Obj(ref mut m) = with_extra { m.push(("hostname".into(), Value::Str("x".into()))); }
        assert!(validate_report(&s, &with_extra, "stable", &st).unwrap_err().contains("unknown field"));

        let mut nested_extra = v.clone();
        if let Value::Obj(ref mut m) = nested_extra {
            if let Some((_, Value::Obj(ref mut inner))) = m.iter_mut().find(|(k, _)| k == "update_outcomes") {
                inner.push(("package".into(), Value::Str("vim".into())));
            }
        }
        assert!(validate_report(&s, &nested_extra, "stable", &st).unwrap_err().contains("unknown field"));
        assert!(validate_report(&s, &v, "stable", &st).is_ok());
    }

    #[test]
    fn beta_forbids_machine_class_in_every_payload() {
        let s = Schema::parse().unwrap();
        let e = env("/tmp/opencode/t0910-beta", "beta", 1767225600);
        let mut st = State { crash: false, usage: true, machine_class: true, ..State::default() };
        st.install_id = Some("0123456789abcdef0123456789abcdef".into());
        std::fs::write(e.machine_path(), format!("{}\n", serialize(&obj(vec![
            ("cpu_vendor_family", Value::Str("amd_ryzen".into())),
            ("ram_bucket", Value::Str("16".into())),
            ("gpu_vendor", Value::Str("amd".into())),
            ("firmware_vendor_class", Value::Str("ami".into())),
            ("secure_boot", Value::Str("on".into())),
        ])))).unwrap();
        let report = build_report(&s, &e, &st, &read_system(&e)).unwrap();
        for field in ["cpu_vendor_family", "ram_bucket", "gpu_vendor", "firmware_vendor_class", "secure_boot"] {
            assert!(!report.contains(field), "beta payload holds {field}");
        }
        // Even a prepared payload with machine class is refused on beta.
        let mut with_machine = json::parse(&report).unwrap();
        if let Value::Obj(ref mut m) = with_machine { m.push(("secure_boot".into(), Value::Str("on".into()))); }
        let err = validate_report(&s, &with_machine, "beta", &st).unwrap_err();
        assert!(err.contains("forbidden on channel beta"), "{err}");
    }

    #[test]
    fn stable_cohort_below_floor_folds_into_other() {
        let s = Schema::parse().unwrap();
        let reply = obj(vec![
            ("schema_version", Value::Num("1".into())),
            ("channel", Value::Str("stable".into())),
            ("week", Value::Str("2026-W01".into())),
            ("rows", Value::Arr(vec![
                obj(vec![("cohort", Value::Str("intel_core 16 amd".into())), ("installs", Value::Num("19".into()))]),
                obj(vec![("cohort", Value::Str("amd_ryzen 32 nvidia".into())), ("installs", Value::Num("20".into()))]),
                obj(vec![("cohort", Value::Str("arm_generic 8 none".into())), ("installs", Value::Num("3".into()))]),
            ])),
        ]);
        let rows = cohort_rows(&s, &reply, "stable").unwrap();
        assert_eq!(rows, vec!["amd_ryzen 32 nvidia 20", "other 22"]);
        assert!(!rows.iter().any(|r| r.starts_with("intel_core")));
        assert!(!rows.iter().any(|r| r.starts_with("arm_generic")));

        // On beta the floor applies uniformly: only rows below 20 fold into other.
        let beta_reply = obj(vec![
            ("schema_version", Value::Num("1".into())),
            ("channel", Value::Str("beta".into())),
            ("week", Value::Str("2026-W01".into())),
            ("rows", Value::Arr(vec![
                obj(vec![("cohort", Value::Str("intel_core 16 amd".into())), ("installs", Value::Num("500".into()))]),
                obj(vec![("cohort", Value::Str("arm_generic 8 none".into())), ("installs", Value::Num("3".into()))]),
            ])),
        ]);
        assert_eq!(cohort_rows(&s, &beta_reply, "beta").unwrap(), vec!["intel_core 16 amd 500", "other 3"]);
    }

    #[test]
    fn off_sends_nothing_and_on_shows_deterministic_bytes() {
        let dir = PathBuf::from("/tmp/opencode/t0910-run");
        let _ = std::fs::remove_dir_all(&dir);
        let e = env(dir.to_str().unwrap(), "stable", 1767225600);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let cmd = |args: &[&str], out: &mut Vec<u8>, err: &mut Vec<u8>| {
            let args: Vec<String> = args.iter().skip(1).map(|s| s.to_string()).collect();
            run_with_env(&args, &e, out, err)
        };
        // The verb is really in the dispatcher's table.
        assert_eq!(crate::dispatch(&crate::RANG, &["telemetry".into(), "--help".into()], false, &mut Vec::new(), &mut Vec::new()), 0);
        assert_eq!(cmd(&["telemetry", "status"], &mut out, &mut err), 0);
        assert_eq!(String::from_utf8(out.clone()).unwrap(), "off\n");
        assert_eq!(cmd(&["telemetry", "show", "--send"], &mut out, &mut err), 1);
        assert!(String::from_utf8(err.clone()).unwrap().contains("telemetry is off"));
        assert!(!e.log_path().exists());

        out.clear(); err.clear();
        assert_eq!(cmd(&["telemetry", "on", "--usage"], &mut out, &mut err), 0);
        out.clear(); err.clear();
        assert_eq!(cmd(&["telemetry", "show"], &mut out, &mut err), 0);
        let shown = String::from_utf8(out).unwrap();
        assert!(shown.starts_with("{\"schema_version\":1,"));
        assert!(shown.contains("\"week\":\"2026-W01\""));
        assert!(!shown.contains("crash_kind"));
        assert!(!shown.contains("cpu_vendor_family"));
        assert_eq!(shown.lines().count(), 1);
        assert!(shown.len() <= 8192);
        let id = json::parse(shown.trim_end()).unwrap().get("install_id").unwrap().as_str().unwrap().to_string();
        assert_eq!(id.len(), 32);

        // Id rotation after 30 days, and never hardware-derived.
        let mut st = State::read(&e);
        assert_eq!(st.install_id.as_deref(), Some(id.as_str()));
        let later = Env { now: e.now + 30 * 86400, ..e.clone() };
        let rotated = ensure_install_id(&mut st, &later).unwrap();
        assert_ne!(rotated, id);
        assert_eq!(st.install_id_at, later.now);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flags_refuse_hardware_switch_and_beta_machine_class() {
        let dir = PathBuf::from("/tmp/opencode/t0910-flags");
        let _ = std::fs::remove_dir_all(&dir);
        let stable = env(dir.to_str().unwrap(), "stable", 1767225600);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let cmd = |args: &[&str], out: &mut Vec<u8>, err: &mut Vec<u8>| {
            let args: Vec<String> = args.iter().skip(1).map(|s| s.to_string()).collect();
            run_with_env(&args, &stable, out, err)
        };
        assert_eq!(cmd(&["telemetry", "on", "--hardware"], &mut out, &mut err), 2);
        assert_eq!(cmd(&["telemetry", "on", "--machine-class"], &mut out, &mut err), 2);
        assert_eq!(cmd(&["telemetry", "on", "--usage", "--machine-class"], &mut out, &mut err), 0);
        assert!(State::read(&stable).machine_class);
        assert_eq!(cmd(&["telemetry", "off", "--usage"], &mut out, &mut err), 0);
        assert!(!State::read(&stable).machine_class);

        let os = dir.join("os-release");
        std::fs::write(&os, format!("ID={}\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL=beta\n", env!("RANG_PRODUCT_ID"))).unwrap();
        out.clear(); err.clear();
        assert_eq!(cmd(&["telemetry", "on", "--usage", "--machine-class"], &mut out, &mut err), 2);
        assert!(String::from_utf8(err).unwrap().contains("forbidden on channel beta"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_flag_is_accepted_by_every_verb_and_off_json_still_turns_everything_off() {
        let dir = PathBuf::from("/tmp/opencode/t0910-json");
        let _ = std::fs::remove_dir_all(&dir);
        let e = env(dir.to_str().unwrap(), "stable", 1767225600);
        let cmd = |args: &[&str], out: &mut Vec<u8>| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            run_with_env(&args, &e, out, &mut Vec::new())
        };
        let mut out = Vec::new();
        assert_eq!(cmd(&["status", "--json"], &mut out), 0);
        assert_eq!(json::parse(std::str::from_utf8(&out).unwrap()).unwrap().get("off"), Some(&Value::Bool(true)));
        out.clear();
        assert_eq!(cmd(&["on", "--json"], &mut out), 0);
        assert_eq!(out, b"{\"ok\":true}\n");
        out.clear();
        assert_eq!(cmd(&["show", "--json"], &mut out), 0);
        assert!(json::parse(std::str::from_utf8(&out).unwrap()).is_ok());
        out.clear();
        assert_eq!(cmd(&["off", "--json"], &mut out), 0);
        assert_eq!(out, b"{\"ok\":true}\n");
        assert!(State::read(&e).off());
        out.clear();
        assert_eq!(cmd(&["status", "--json"], &mut out), 0);
        assert_eq!(json::parse(std::str::from_utf8(&out).unwrap()).unwrap().get("off"), Some(&Value::Bool(true)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn http_plain_endpoint_is_loopback_only() {
        for url in ["http://example.invalid/v1", "http://192.0.2.1:8080/v1", "http://no-port/v1", "ftp://example.invalid/v1"] {
            assert!(transport_plan(url, "report", "/tmp/body").is_err(), "{url} must be refused");
            let err = send(url, "report", b"{}").unwrap_err();
            assert!(err.contains("loopback") || err.contains("https://"), "{url}: {err}");
        }
        assert_eq!(
            transport_plan("http://127.0.0.1:1234/v1", "report", "/tmp/body").unwrap(),
            TransportPlan::HttpLoopback { addr: "127.0.0.1:1234".parse().unwrap(), host: "127.0.0.1".into(), path: "v1/report".into() }
        );
    }

    #[test]
    fn https_transport_plan_keeps_the_full_url_and_no_downgrade_flags() {
        let plan = transport_plan("https://telemetry.invalid/v1", "report", "/tmp/body").unwrap();
        let TransportPlan::Https { url, curl_args, wget_args } = plan else { panic!("expected HTTPS plan") };
        assert_eq!(url, "https://telemetry.invalid/v1/report");
        assert!(curl_args.contains(&"https://telemetry.invalid/v1/report".to_string()));
        assert!(curl_args.windows(2).any(|w| w == ["--proto", "=https"]));
        assert!(curl_args.windows(2).any(|w| w == ["--max-redirs", "0"]));
        assert!(wget_args.contains(&"https://telemetry.invalid/v1/report".to_string()));
        assert!(wget_args.contains(&"--max-redirect=0".to_string()));
        for arg in curl_args.iter().chain(wget_args.iter()) {
            assert!(!arg.contains("--insecure") && arg != "-k" && arg != "-L", "unsafe flag {arg}");
        }
        let mut with_credentials = String::from("https://telemetry.invalid/v1");
        with_credentials.insert_str(8, "user:pass@");
        assert!(transport_plan(&with_credentials, "report", "/tmp/body").is_err());
    }

    #[test]
    fn show_path_rotates_an_old_install_id_and_persists_it() {
        let dir = PathBuf::from("/tmp/opencode/t0910-rotate");
        let _ = std::fs::remove_dir_all(&dir);
        let e = env(dir.to_str().unwrap(), "stable", 1767225600);
        let cmd = |args: &[&str], clock: u64, out: &mut Vec<u8>| {
            let e = Env { now: clock, ..e.clone() };
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            run_with_env(&args, &e, out, &mut Vec::new())
        };
        let mut out = Vec::new();
        assert_eq!(cmd(&["on", "--usage"], e.now, &mut out), 0);
        let first = State::read(&e).install_id.unwrap();
        out.clear();
        assert_eq!(cmd(&["show"], e.now + 31 * 86400, &mut out), 0);
        let rotated = json::parse(std::str::from_utf8(&out).unwrap()).unwrap().get("install_id").unwrap().as_str().unwrap().to_string();
        assert_ne!(rotated, first);
        let persisted = State::read(&e);
        assert_eq!(persisted.install_id.as_deref(), Some(rotated.as_str()));
        assert_eq!(persisted.install_id_at, e.now + 31 * 86400);
        out.clear();
        assert_eq!(cmd(&["show"], e.now + 31 * 86400, &mut out), 0);
        assert_eq!(json::parse(std::str::from_utf8(&out).unwrap()).unwrap().get("install_id").unwrap().as_str(), Some(rotated.as_str()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn machine_class_requires_usage_on_either_already_or_in_the_same_command() {
        let dir = PathBuf::from("/tmp/opencode/t0910-mc");
        let _ = std::fs::remove_dir_all(&dir);
        let e = env(dir.to_str().unwrap(), "stable", 1767225600);
        let cmd = |args: &[&str]| {
            let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            run_with_env(&args, &e, &mut Vec::new(), &mut Vec::new())
        };
        assert_eq!(cmd(&["on", "--machine-class"]), 2, "usage is off");
        assert_eq!(cmd(&["on", "--usage"]), 0);
        assert_eq!(cmd(&["on", "--machine-class"]), 0, "usage is already on");
        assert!(State::read(&e).machine_class);
        std::fs::write(&e.os_release, format!("ID={}\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL=beta\n", env!("RANG_PRODUCT_ID"))).unwrap();
        assert_eq!(cmd(&["on", "--machine-class"]), 2, "beta forbids machine class even with usage on");
        let _ = std::fs::remove_dir_all(&dir);
    }

    struct FailingWriter {
        fail_write: bool,
        fail_flush: bool,
    }

    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.fail_write {
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "preview write failed"))
            } else {
                Ok(buf.len())
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            if self.fail_flush {
                Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "preview flush failed"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn preview_write_or_flush_failure_stops_send_and_log() {
        assert!(emit_preview(&mut FailingWriter { fail_write: true, fail_flush: false }, "{}")
            .unwrap_err().contains("cannot print preview"));
        assert!(emit_preview(&mut FailingWriter { fail_write: false, fail_flush: true }, "{}")
            .unwrap_err().contains("cannot flush preview"));

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port(); // privacy-check: allow (std TcpListener method, not a host name)
        listener.set_nonblocking(true).unwrap();
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let shared = std::sync::Arc::clone(&calls);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_shared = std::sync::Arc::clone(&stop);
        let watcher = std::thread::spawn(move || {
            while !stop_shared.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok(_) => { shared.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
        });
        let dir = PathBuf::from("/tmp/opencode/t0910-preview-fail");
        let _ = std::fs::remove_dir_all(&dir);
        let mut e = env(dir.to_str().unwrap(), "stable", 1767225600);
        e.endpoint = format!("http://127.0.0.1:{port}/v1");
        let args: Vec<String> = ["on", "--usage"].iter().map(|s| s.to_string()).collect();
        assert_eq!(run_with_env(&args, &e, &mut Vec::new(), &mut Vec::new()), 0);
        let send_args: Vec<String> = ["show", "--send"].iter().map(|s| s.to_string()).collect();
        for mut failing in [FailingWriter { fail_write: true, fail_flush: false }, FailingWriter { fail_write: false, fail_flush: true }] {
            let mut err = Vec::new();
            let code = run_with_env(&send_args, &e, &mut failing, &mut err);
            assert_eq!(code, 1);
            assert!(String::from_utf8(err).unwrap().contains("preview"));
        }
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(!e.log_path().exists());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        watcher.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
