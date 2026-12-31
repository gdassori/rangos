//! T09.10 end-to-end client test on the host with a loopback stub endpoint (no VM, no /data,
//! no external network). All check logic lives here in Rust; `test/telemetry.sh` only invokes
//! this integration test.
//!
//! Covers the Done-check: off => zero packets to the endpoint; usage on => `rang telemetry
//! show` bytes equal the captured/emitted payload and the local log; extra fields (top-level
//! and nested) dropped by the client; beta machine-class fields absent from every payload;
//! a simulated stable cohort below the schema's floor folded into "other" (R09.8); forget
//! delete request and id rotation.

use rangcli::json::{self, Value};

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::thread;

type Captures = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

struct Stub {
    endpoint: String,
    captures: Captures,
}

const OK_200: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
const ERR_500: &[u8] = b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

impl Stub {
    fn start() -> Self { Self::start_with(OK_200) }

    fn failing() -> Self { Self::start_with(ERR_500) }

    fn start_with(response: &'static [u8]) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback stub");
        let port = listener.local_addr().unwrap().port(); // privacy-check: allow (std TcpListener method, not a host name)
        let captures: Captures = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&captures);
        thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let Some((path, body)) = read_request(&mut stream) else { continue };
                shared.lock().unwrap().push((path, body));
                let _ = stream.write_all(response);
            }
        });
        Stub { endpoint: format!("http://127.0.0.1:{port}/v1"), captures }
    }

    fn count(&self) -> usize {
        self.captures.lock().unwrap().len()
    }

    fn last(&self) -> (String, Vec<u8>) {
        self.captures.lock().unwrap().last().cloned().expect("no request captured")
    }
}

fn read_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 { return None; }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > 1_000_000 { return None; }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut line = head.lines();
    let request = line.next()?;
    let path = request.split_whitespace().nth(1)?.to_string();
    let length: usize = head.lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.eq_ignore_ascii_case("content-length") { v.trim().parse().ok() } else { None }
        })
        .unwrap_or(0);
    let mut body = buf[header_end..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 { return None; }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(length);
    Some((path, body))
}

struct Fixture {
    root: PathBuf,
    os_release: PathBuf,
    endpoint: String,
    now: &'static str,
}

impl Fixture {
    fn new(dir: &PathBuf, endpoint: &str, channel: &str) -> Self {
        fs::create_dir_all(dir).unwrap();
        let os_release = dir.join("os-release");
        Self { root: dir.join("state"), os_release, endpoint: endpoint.to_string(), now: "1767225600" }
            .with_channel(channel)
    }

    fn with_channel(self, channel: &str) -> Self {
        fs::write(&self.os_release, format!("ID={}\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL={channel}\n", env!("RANG_PRODUCT_ID"))).unwrap();
        self
    }

    fn call(&self, args: &[&str]) -> Output {
        self.call_endpoint(&self.endpoint, args)
    }

    fn call_endpoint(&self, endpoint: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rang"))
            .arg("telemetry")
            .args(args)
            .env("RANG_TELEMETRY_ROOT", &self.root)
            .env("RANG_TELEMETRY_OS_RELEASE", &self.os_release)
            .env("RANG_TELEMETRY_ENDPOINT", endpoint)
            .env("RANG_TELEMETRY_NOW", self.now)
            .output()
            .expect("run rang telemetry")
    }
}

fn obj(text: &[u8]) -> Value {
    json::parse(&String::from_utf8_lossy(text)).unwrap()
}

fn serialize(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true".into() } else { "false".into() },
        Value::Num(n) => n.clone(),
        Value::Str(s) => rangcli::json::quote(s),
        Value::Arr(items) => format!("[{}]", items.iter().map(serialize).collect::<Vec<_>>().join(",")),
        Value::Obj(members) => format!("{{{}}}", members.iter().map(|(k, v)| format!("{}:{}", rangcli::json::quote(k), serialize(v))).collect::<Vec<_>>().join(",")),
    }
}

fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or_else(|| panic!("missing field {key} in {}", serialize(v)))
}

fn write_json(path: &PathBuf, v: &Value) {
    fs::write(path, format!("{}\n", serialize(v))).unwrap();
}

fn ok(msg: &str) { println!("ok   - {msg}"); }

fn check(cond: bool, msg: &str, fails: &mut Vec<String>) {
    if cond {
        ok(msg);
    } else {
        println!("FAIL - {msg}");
        fails.push(msg.to_string());
    }
}

#[test]
fn telemetry_done_check_on_host() {
    let dir = std::env::temp_dir().join(format!("rang-t0910-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let stub = Stub::start();
    let mut fx = Fixture::new(&dir, &stub.endpoint, "stable");
    let mut fails: Vec<String> = Vec::new();

    // 1. Off by default, status prints off, zero packets in a session.
    let r = fx.call(&["status"]);
    check(r.status.success() && r.stdout == b"off\n", "telemetry is off by default and status prints off", &mut fails);
    for args in [&["status"][..], &["show"][..], &["off"][..]] {
        fx.call(args);
    }
    let r = fx.call(&["show", "--send"]);
    check(r.status.code() == Some(1) && String::from_utf8_lossy(&r.stderr).contains("off") && stub.count() == 0,
        "with telemetry off, a session produces zero accepted connections and zero bytes to the endpoint (listener counter, not a packet capture)", &mut fails);

    // 2. Usage on: show bytes equal the captured/emitted payload and the local log.
    let r = fx.call(&["on", "--usage"]);
    check(r.status.success() && String::from_utf8_lossy(&r.stdout).contains("usage=true"),
        "rang telemetry on --usage enables only the usage switch", &mut fails);
    let shown = fx.call(&["show"]);
    let bytes = shown.stdout.clone();
    check(shown.status.success() && bytes.starts_with(b"{\"schema_version\":1,") && bytes.ends_with(b"\n") && bytes.iter().filter(|&&b| b == b'\n').count() == 1,
        "show prints one deterministic canonical JSON line", &mut fails);
    let payload = obj(&bytes);
    check(field(&payload, "week").as_str() == Some("2026-W01")
        && field(&payload, "channel").as_str() == Some("stable")
        && field(&payload, "install_id").as_str().is_some_and(|s| s.len() == 32),
        "report carries schema version, version, channel, variant, random install id and week", &mut fails);
    check(field(&payload, "boots") == &Value::Num("0".into())
        && payload.get("update_outcomes").is_some()
        && payload.get("agent_provider_kind").is_some()
        && payload.get("crash_kind").is_none()
        && payload.get("cpu_vendor_family").is_none()
        && payload.get("ram_bucket").is_none()
        && payload.get("secure_boot").is_none(),
        "usage-only report carries usage counters and no crash or machine-class fields", &mut fails);

    let before = stub.count();
    let sent = fx.call(&["show", "--send"]);
    let fresh = stub.count() == before + 1;
    let emitted = if fresh { stub.last().1 } else { Vec::new() };
    check(sent.status.success() && sent.stdout == bytes && fresh && emitted == bytes,
        "with usage on, rang telemetry show bytes equal the captured/emitted payload", &mut fails);
    let logged = fs::read(fx.root.join("logs/sent.jsonl")).unwrap_or_default();
    check(fresh && logged == emitted,
        "the local sent log under logs/sent.jsonl holds the exact bytes sent", &mut fails);

    // Plain HTTP outside loopback is refused before any connection or log write.
    let before = stub.count();
    let bad = Command::new(env!("CARGO_BIN_EXE_rang"))
        .arg("telemetry")
        .args(["show", "--send"])
        .env("RANG_TELEMETRY_ROOT", &fx.root)
        .env("RANG_TELEMETRY_OS_RELEASE", &fx.os_release)
        .env("RANG_TELEMETRY_ENDPOINT", "http://example.invalid/v1")
        .env("RANG_TELEMETRY_NOW", fx.now)
        .output()
        .unwrap();
    let logged_after = fs::read(fx.root.join("logs/sent.jsonl")).unwrap_or_default();
    check(bad.status.code() == Some(1)
        && String::from_utf8_lossy(&bad.stderr).contains("loopback")
        && stub.count() == before
        && logged_after == logged,
        "a non-loopback HTTP endpoint is refused before any send or log", &mut fails);

    // 3. Extra fields (top-level and nested) are dropped by the client, with zero sends.
    let mut extra = payload.clone();
    if let Value::Obj(ref mut m) = extra {
        m.push(("command_line".into(), Value::Str("secret command with /path".into())));
    }
    let extra_path = dir.join("extra.json");
    write_json(&extra_path, &extra);
    let mut nested = payload.clone();
    if let Value::Obj(ref mut m) = nested {
        if let Some((_, Value::Obj(ref mut inner))) = m.iter_mut().find(|(k, _)| k == "update_outcomes") {
            inner.push(("package".into(), Value::Str("vim".into())));
        }
    }
    let nested_path = dir.join("nested.json");
    write_json(&nested_path, &nested);
    for (label, path) in [("extra top-level field", &extra_path), ("extra nested field", &nested_path)] {
        let before = stub.count();
        let r = fx.call(&["show", "--payload", path.to_str().unwrap(), "--send"]);
        check(r.status.code() == Some(1) && String::from_utf8_lossy(&r.stderr).contains("dropped") && stub.count() == before,
            &format!("a payload with an {label} is dropped by the client with zero sends"), &mut fails);
    }

    // 4. Beta channel: machine-class fields are absent from every payload (schema test).
    let schema = obj(include_bytes!("../../telemetry/schema.json"));
    let mc_fields: Vec<&str> = field(&schema, "classes")
        .get("machine_class").and_then(|c| c.get("fields")).and_then(|f| f.as_arr())
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    let beta_forbids = field(&schema, "channel_constraints")
        .get("beta").and_then(|c| c.get("forbid_classes")).and_then(|f| f.as_arr())
        .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("machine_class")));
    check(beta_forbids && mc_fields.len() == 5,
        "the schema explicitly forbids machine_class on beta", &mut fails);

    fx = fx.with_channel("beta");
    let r = fx.call(&["on", "--usage", "--machine-class"]);
    check(r.status.code() == Some(2) && String::from_utf8_lossy(&r.stderr).contains("forbidden on channel beta"),
        "on --machine-class is refused on beta", &mut fails);
    // Local coarse buckets exist, but beta must never emit them.
    let machine = obj(br#"{"cpu_vendor_family":"amd_ryzen","ram_bucket":"16","gpu_vendor":"amd","firmware_vendor_class":"ami","secure_boot":"on"}"#);
    write_json(&fx.root.join("machine-class.json"), &machine);
    let before = stub.count();
    let r = fx.call(&["show", "--send"]);
    let fresh = stub.count() == before + 1;
    let emitted = if fresh { stub.last().1 } else { Vec::new() };
    check(r.status.success() && fresh && mc_fields.iter().all(|f| !emitted.windows(f.len()).any(|w| w == f.as_bytes())),
        "beta channel emits no machine-class field in any payload", &mut fails);

    let mut stable_mc = payload.clone();
    if let Value::Obj(ref mut m) = stable_mc {
        for (k, v) in machine.as_obj().unwrap() {
            m.push((k.clone(), v.clone()));
        }
    }
    let beta_mc_path = dir.join("beta-mc.json");
    write_json(&beta_mc_path, &stable_mc);
    let before = stub.count();
    let r = fx.call(&["show", "--payload", beta_mc_path.to_str().unwrap(), "--send"]);
    check(r.status.code() == Some(1) && String::from_utf8_lossy(&r.stderr).contains("forbidden on channel beta") && stub.count() == before,
        "a prepared payload with machine-class fields is dropped on beta with zero sends", &mut fails);

    // On beta the cohort floor applies uniformly (no blanket folding).
    let beta_reply = obj(br#"{"schema_version":1,"channel":"beta","week":"2026-W01","rows":[
        {"cohort":"intel_core 16 amd","installs":500},
        {"cohort":"arm_generic 8 none","installs":3}]}"#);
    let beta_reply_path = dir.join("beta-cohorts.json");
    write_json(&beta_reply_path, &beta_reply);
    let r = fx.call(&["status", "--cohorts", beta_reply_path.to_str().unwrap()]);
    let lines: Vec<String> = String::from_utf8_lossy(&r.stdout).lines().map(String::from).collect();
    check(r.status.success() && lines == vec!["intel_core 16 amd 500", "other 3"],
        "the cohort floor applies uniformly on beta, folding only rows below 20", &mut fails);

    // 5. Simulated stable cohort below the floor is reported as "other", not its own row (R09.8).
    fx = fx.with_channel("stable");
    let floor = field(&schema, "cohort_floor").get("min_installs")
        .and_then(|v| v.as_str()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(20);
    let reply = obj(br#"{"schema_version":1,"channel":"stable","week":"2026-W01","rows":[
        {"cohort":"intel_core 16 amd","installs":19},
        {"cohort":"amd_ryzen 32 nvidia","installs":20},
        {"cohort":"arm_generic 8 none","installs":3}]}"#);
    let reply_path = dir.join("cohorts.json");
    write_json(&reply_path, &reply);
    let r = fx.call(&["status", "--cohorts", reply_path.to_str().unwrap()]);
    let lines: Vec<String> = String::from_utf8_lossy(&r.stdout).lines().map(String::from).collect();
    check(r.status.success() && lines == vec!["amd_ryzen 32 nvidia 20", "other 22"],
        &format!("stable cohort below {floor} installs is reported as other, not its own row"), &mut fails);

    let mut extra_reply = reply.clone();
    if let Value::Obj(ref mut m) = extra_reply {
        m.push(("extra".into(), Value::Str("nope".into())));
    }
    let extra_reply_path = dir.join("cohorts-extra.json");
    write_json(&extra_reply_path, &extra_reply);
    let r = fx.call(&["status", "--cohorts", extra_reply_path.to_str().unwrap()]);
    check(r.status.code() == Some(1) && String::from_utf8_lossy(&r.stderr).contains("unknown field"),
        "a cohort reply with an unknown field is refused", &mut fails);

    // 6. forget sends a delete request for the old install id and rotates it.
    let old_id = field(&payload, "install_id").as_str().unwrap().to_string();
    let before = stub.count();
    let r = fx.call(&["forget"]);
    let fresh = stub.count() == before + 1;
    let (path, body) = if fresh { stub.last() } else { (String::new(), Vec::new()) };
    let shown = fx.call(&["show"]);
    let new_id = if shown.status.success() {
        obj(&shown.stdout).get("install_id").and_then(|v| v.as_str()).unwrap_or("").to_string()
    } else {
        String::new()
    };
    let forgot = if body.is_empty() { Value::Null } else { obj(&body) };
    check(r.status.success() && fresh && path == "/v1/forget"
        && field(&forgot, "action").as_str() == Some("forget")
        && field(&forgot, "install_id").as_str() == Some(old_id.as_str())
        && !new_id.is_empty() && new_id != old_id,
        "forget sends a delete request for the old install id and rotates it", &mut fails);

    // User sovereignty: opt-out keeps the recorded id so forget deletes the id actually used.
    let r = fx.call(&["on", "--usage"]);
    let id_used = if r.status.success() { obj(&fx.call(&["show"]).stdout).get("install_id").unwrap().as_str().unwrap().to_string() } else { String::new() };
    let off = fx.call(&["off"]);
    let status = fx.call(&["status"]);
    let before = stub.count();
    let forgot = fx.call(&["forget"]);
    let fresh = stub.count() == before + 1;
    let (_, body) = if fresh { stub.last() } else { (String::new(), Vec::new()) };
    let requested = if body.is_empty() { Value::Null } else { obj(&body) };
    let after_forget = fx.call(&["show"]);
    let status_after = fx.call(&["status"]);
    check(off.status.success() && status.stdout == b"off\n" && after_forget.stdout == b"off\n"
        && forgot.status.success() && fresh
        && field(&requested, "install_id").as_str() == Some(id_used.as_str())
        && String::from_utf8_lossy(&status_after.stdout).contains("off"),
        "on -> off (zero sends) -> forget requests deletion of the same previously used id", &mut fails);

    // Remote deletion failure is distinguished from the local reset, which still happens.
    let failing = Stub::failing();
    let recorded = std::fs::read_to_string(fx.root.join("state.json")).unwrap();
    let old_id = obj(recorded.as_bytes()).get("install_id").unwrap().as_str().unwrap().to_string();
    let r = fx.call_endpoint(&failing.endpoint, &["forget"]);
    let recorded_after = std::fs::read_to_string(fx.root.join("state.json")).unwrap();
    let new_id = obj(recorded_after.as_bytes()).get("install_id").unwrap().as_str().unwrap().to_string();
    let stderr = String::from_utf8_lossy(&r.stderr);
    let stdout = String::from_utf8_lossy(&r.stdout);
    check(r.status.code() == Some(1) && failing.count() == 1
        && obj(&failing.last().1).get("install_id").unwrap().as_str() == Some(old_id.as_str())
        && stderr.contains("remote delete request failed") && stdout.contains("local install id rotated")
        && new_id != old_id,
        "a failed remote delete reports failure while still rotating the local id", &mut fails);

    // --machine-class requires usage on (already on or in the same command).
    fx.call(&["off"]);
    let r = fx.call(&["on", "--machine-class"]);
    check(r.status.code() == Some(2), "--machine-class is refused with usage off", &mut fails);
    let r = fx.call(&["on", "--usage"]);
    let r = if r.status.success() { fx.call(&["on", "--machine-class"]) } else { r };
    let status = fx.call(&["status"]);
    check(r.status.success() && String::from_utf8_lossy(&status.stdout).contains("machine_class=true"),
        "--machine-class is accepted when usage is already on", &mut fails);
    fx.call(&["off"]);

    let _ = fs::remove_dir_all(&dir);
    assert!(fails.is_empty(), "{} check(s) failed", fails.len());
}

/// Offline HTTPS transport contract: a fake helper earlier in PATH records the exact argv,
/// so the full `https://` URL and strict transport flags are verified without any network.
#[test]
fn https_transport_contract_with_fake_helper() {
    let dir = std::env::temp_dir().join(format!("rang-t0910-https-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let log = dir.join("helper-argv.txt");
    for name in ["curl", "wget"] {
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$FAKE_HELPER_LOG\"\n");
        let path = bin.join(name);
        fs::write(&path, script).unwrap();
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let https = "https://telemetry.example/v1";
    let fx = Fixture::new(&dir, https, "stable");
    fx.call(&["on", "--usage"]);
    let preview = fx.call(&["show"]);
    assert!(preview.status.success());

    let call_with_fake = |endpoint: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rang"));
        cmd.arg("telemetry").args(["show", "--send"])
            .env("RANG_TELEMETRY_ROOT", &fx.root)
            .env("RANG_TELEMETRY_OS_RELEASE", &fx.os_release)
            .env("RANG_TELEMETRY_ENDPOINT", endpoint)
            .env("RANG_TELEMETRY_NOW", fx.now)
            .env("PATH", &bin)
            .env("FAKE_HELPER_LOG", &log);
        cmd.output().unwrap()
    };
    let r = call_with_fake(https);
    let argv = fs::read_to_string(&log).unwrap_or_default();
    let args: Vec<&str> = argv.lines().collect();
    let full = format!("{https}/report");
    let strict = r.status.success()
        && args.contains(&full.as_str())
        && args.windows(2).any(|w| w == ["--proto", "=https"])
        && args.windows(2).any(|w| w == ["--max-redirs", "0"])
        && !args.contains(&"--insecure")
        && !args.contains(&"-k")
        && !args.contains(&"-L")
        && !args.contains(&"/v1/report");
    assert!(strict, "HTTPS contract failed: status={} argv={args:?}", r.status);
    assert_eq!(fs::read(fx.root.join("logs/sent.jsonl")).unwrap(), preview.stdout);
    ok("HTTPS POST passes the full https:// URL to the helper with TLS verification on and redirects disabled");

    let before = fs::read_to_string(&log).unwrap_or_default();
    let logged = fs::read(fx.root.join("logs/sent.jsonl")).unwrap();
    let r = call_with_fake("http://example.invalid/v1");
    let after = fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("loopback"));
    assert_eq!(before, after, "helper must not be invoked for a rejected endpoint");
    assert_eq!(fs::read(fx.root.join("logs/sent.jsonl")).unwrap(), logged);
    ok("a non-https non-loopback endpoint is refused with zero helper invocations");

    let _ = fs::remove_dir_all(&dir);
}

/// D09.12 preview ordering: show prints the exact bytes before calling send, even if the
/// send fails; nothing is logged on failure.
#[test]
fn preview_is_emitted_before_send_even_when_send_fails() {
    let dir = std::env::temp_dir().join(format!("rang-t0910-preview-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let stub = Stub::failing();
    let fx = Fixture::new(&dir, &stub.endpoint, "stable");
    fx.call(&["on", "--usage"]);
    let preview = fx.call(&["show"]).stdout;
    let r = fx.call_endpoint(&stub.endpoint, &["show", "--send"]);
    assert_eq!(r.status.code(), Some(1));
    assert_eq!(r.stdout, preview, "preview must be emitted before send and equal the intended bytes");
    assert!(String::from_utf8_lossy(&r.stderr).contains("endpoint answered"));
    assert_eq!(stub.count(), 1);
    assert!(!fx.root.join("logs/sent.jsonl").exists(), "failed send must not be logged");
    ok("show prints and flushes the preview before send; a failed send exits nonzero with nothing logged");
    let _ = fs::remove_dir_all(&dir);
}

/// How the guard signals a child. Every helper invocation is bounded: spawned, polled with
/// `try_wait` against a deadline, then killed and reaped if it stalls. The variants with
/// injectable first-call failure/stall are for harmless test fixtures only.
#[derive(Clone)]
enum Signaler {
    Sudo,
    Direct,
    StalledFirstThenDirect(Arc<AtomicUsize>),
    FailFirstThenDirect(Arc<AtomicUsize>),
    AlwaysFail,
}

fn bounded_helper(program: &str, args: &[String], timeout: std::time::Duration) -> Result<(), String> {
    use std::process::Stdio;
    use std::time::Instant;

    let mut helper = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let deadline = Instant::now() + timeout;
    loop {
        match helper.try_wait().map_err(|e| format!("{program} wait: {e}"))? {
            Some(status) if status.success() => return Ok(()),
            Some(status) => return Err(format!("{program} {} failed: {status}", args.join(" "))),
            None if Instant::now() >= deadline => {
                let killed = helper.kill().is_ok();
                let kill_deadline = Instant::now() + std::time::Duration::from_secs(2);
                while helper.try_wait().ok().flatten().is_none() && Instant::now() < kill_deadline {
                    thread::sleep(std::time::Duration::from_millis(20));
                }
                let reaped = matches!(helper.try_wait(), Ok(Some(_)));
                let outcome = match (killed, reaped) {
                    (true, true) => "and was killed and reaped".to_string(),
                    (true, false) => "and SIGKILL was sent, but reaping was not confirmed".to_string(),
                    (false, true) => "and exited while being signalled".to_string(),
                    (false, false) => "and SIGKILL could not be confirmed (kill/reap failed)".to_string(),
                };
                return Err(format!("{program} cleanup helper exceeded {timeout:?} {outcome}"));
            }
            None => thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

impl Signaler {
    fn invoke(&self, sig: &str, pid: u32) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        use std::time::Duration;
        let (program, args, timeout) = match self {
            Signaler::Sudo => ("sudo", vec!["-n".into(), "kill".into(), sig.into(), pid.to_string()], Duration::from_secs(3)),
            Signaler::Direct => ("kill", vec![sig.into(), pid.to_string()], Duration::from_secs(3)),
            Signaler::StalledFirstThenDirect(calls) if calls.fetch_add(1, Ordering::SeqCst) == 0 => {
                ("sh", vec!["-c".into(), "exec sleep 60".into(), "--".into(), sig.into(), pid.to_string()], Duration::from_millis(300))
            }
            Signaler::StalledFirstThenDirect(_) => return Signaler::Direct.invoke(sig, pid),
            Signaler::FailFirstThenDirect(calls) if calls.fetch_add(1, Ordering::SeqCst) == 0 => {
                ("false", vec![sig.into(), pid.to_string()], Duration::from_secs(1))
            }
            Signaler::FailFirstThenDirect(_) => return Signaler::Direct.invoke(sig, pid),
            Signaler::AlwaysFail => ("false", vec![sig.into(), pid.to_string()], Duration::from_secs(1)),
        };
        bounded_helper(program, &args, timeout)
    }
}

/// Scope-owned child lifetime: created immediately after spawn, so readiness failures,
/// assertions, panics in the capture body and normal return all terminate and reap the
/// child with bounded waits covering both the signal helper and the child (SIGINT first,
/// SIGKILL fallback). Cleanup failures are recorded and reported loudly on Drop.
struct ProcGuard {
    child: std::process::Child,
    signaler: Signaler,
    reaped: bool,
    diagnostics: Arc<Mutex<Vec<String>>>,
}

impl ProcGuard {
    fn new(child: std::process::Child, via_sudo: bool) -> Self {
        Self::with_signaler(child, if via_sudo { Signaler::Sudo } else { Signaler::Direct }, Arc::new(Mutex::new(Vec::new())))
    }

    fn with_signaler(child: std::process::Child, signaler: Signaler, diagnostics: Arc<Mutex<Vec<String>>>) -> Self {
        ProcGuard { child, signaler, reaped: false, diagnostics }
    }

    fn diagnostics(&self) -> Vec<String> {
        self.diagnostics.lock().unwrap().clone()
    }

    fn fail(&self, reason: String) -> String {
        self.diagnostics.lock().unwrap().push(reason.clone());
        reason
    }

    fn stop(&mut self, sig: &str, timeout: std::time::Duration) -> Result<std::process::ExitStatus, String> {
        use std::time::Instant;
        if self.reaped { return Err("child was already reaped".into()); }
        let started = Instant::now();
        // An already-exited child is reaped directly, never treated as a signal error.
        if let Some(status) = self.child.try_wait().map_err(|e| self.fail(e.to_string()))? {
            self.reaped = true;
            return Ok(status);
        }
        let mut first_error = String::new();
        if let Err(e) = self.signaler.invoke(sig, self.child.id()) {
            // The child may have exited while the helper ran (ESRCH): reap it cleanly.
            if let Some(status) = self.child.try_wait().map_err(|e| self.fail(e.to_string()))? {
                self.reaped = true;
                return Ok(status);
            }
            first_error = e;
        }
        // Total deadline covers the helper's time as well as the child's.
        let deadline = started + timeout;
        loop {
            if let Some(status) = self.child.try_wait().map_err(|e| self.fail(e.to_string()))? {
                self.reaped = true;
                return if first_error.is_empty() { Ok(status) } else { Err(self.fail(format!("{first_error}; child exited {status}"))) };
            }
            if Instant::now() >= deadline { break; }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        // Fallback is attempted even when the first signal failed.
        let kill_deadline = Instant::now() + std::time::Duration::from_secs(5);
        let kill_error = match self.signaler.invoke("-KILL", self.child.id()) {
            Ok(()) => String::new(),
            Err(e) => {
                if let Some(status) = self.child.try_wait().map_err(|e| self.fail(e.to_string()))? {
                    self.reaped = true;
                    return Ok(status);
                }
                e
            }
        };
        loop {
            if let Some(status) = self.child.try_wait().map_err(|e| self.fail(e.to_string()))? {
                self.reaped = true;
                let mut parts = Vec::new();
                if !first_error.is_empty() { parts.push(first_error); }
                if !kill_error.is_empty() { parts.push(kill_error); }
                return if parts.is_empty() {
                    Err(self.fail(format!("child needed SIGKILL after {sig}, exit {status}")))
                } else {
                    Err(self.fail(format!("{}; child exited {status}", parts.join("; "))))
                };
            }
            if Instant::now() >= kill_deadline { break; }
            thread::sleep(std::time::Duration::from_millis(20));
        }
        Err(self.fail(format!(
            "child {} did not terminate after cleanup (signal: {}; kill: {})",
            self.child.id(), first_error, kill_error
        )))
    }
}

impl Drop for ProcGuard {
    fn drop(&mut self) {
        if self.reaped { return; }
        let result = self.stop("-INT", std::time::Duration::from_secs(5));
        match result {
            Ok(_) if self.reaped => {}
            Err(e) if self.reaped => {
                eprintln!("rang telemetry test guard: child {} was reaped with degraded cleanup: {e}", self.child.id());
            }
            result => {
                let reason = match result {
                    Ok(_) => "child still running after stop".to_string(),
                    Err(e) => e,
                };
                let reason = self.fail(format!("DROP cleanup failed for pid {}: {reason}", self.child.id()));
                eprintln!("rang telemetry test guard: {reason}");
                if !std::thread::panicking() {
                    panic!("{reason}");
                }
            }
        }
    }
}

/// Runs `sudo -n tcpdump -i lo` on `filter` into `pcap` while `prepare` executes, then
/// stops it with SIGINT through a scope-owned guard and counts the packets in the pcap
/// with `tcpdump -nn -r`. Returns (packet count, exact tcpdump command).
fn tcpdump_pcap_capture(filter: &str, pcap: &PathBuf, prepare: impl FnOnce()) -> (u64, String) {
    use std::process::Stdio;
    use std::time::Duration;

    let log = pcap.with_extension("log");
    let cmd = format!("sudo -n tcpdump -i lo -n -U -w {} '{}'", pcap.display(), filter);
    let child = Command::new("sudo")
        .args(["-n", "tcpdump", "-i", "lo", "-n", "-U", "-w", pcap.to_str().unwrap(), filter])
        .stdout(Stdio::inherit())
        .stderr(Stdio::from(fs::File::create(&log).unwrap()))
        .spawn()
        .expect("start sudo -n tcpdump");
    let mut guard = ProcGuard::new(child, true);
    let mut ready = false;
    for _ in 0..100 {
        if fs::read_to_string(&log).unwrap_or_default().contains("listening on lo") {
            ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(ready, "tcpdump did not start: {}", fs::read_to_string(&log).unwrap_or_default());
    // libpcap prints "listening on lo" before it enters the dispatch loop; give it a
    // moment so packets are actually written rather than only counted by pcap_stats.
    thread::sleep(Duration::from_millis(500));
    prepare();
    thread::sleep(Duration::from_millis(300));
    let status = match guard.stop("-INT", Duration::from_secs(10)) {
        Ok(status) => status,
        Err(e) => panic!("tcpdump did not exit cleanly after SIGINT: {e}; log: {}", fs::read_to_string(&log).unwrap_or_default()),
    };
    assert!(status.success(), "tcpdump exited with {status} instead of a clean SIGINT exit; log: {}", fs::read_to_string(&log).unwrap_or_default());

    // Verify the capture's integrity before trusting a zero packet count.
    let meta = fs::metadata(pcap).unwrap_or_else(|e| panic!("pcap {} missing: {e}", pcap.display()));
    assert!(meta.len() >= 24, "pcap {} has only {} bytes (no valid header)", pcap.display(), meta.len());
    let head = fs::read(pcap).unwrap();
    let magic = &head[..4];
    assert!(
        magic == b"\xd4\xc3\xb2\xa1" || magic == b"\xa1\xb2\xc3\xd4" || magic == b"\x0a\x0d\x0d\x0a",
        "pcap {} has an invalid header magic", pcap.display()
    );
    let dump = Command::new("sudo").args(["-n", "tcpdump", "-nn", "-r", pcap.to_str().unwrap()]).output().unwrap();
    let dump_err = String::from_utf8_lossy(&dump.stderr);
    assert!(dump.status.success(), "tcpdump -r failed: {dump_err}");
    assert!(!dump_err.contains("truncated") && !dump_err.contains("bad dump"), "pcap is incomplete: {dump_err}");
    let count = String::from_utf8_lossy(&dump.stdout).lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
        .count() as u64;
    (count, cmd)
}

/// Done-check acceptance: with telemetry off, an isolated session over the window makes no
/// sends. In CI (default short window, no pcap) this uses accepted-connection and byte
/// counters only, never called "packets". With RANG_TELEMETRY_PCAP=1 it additionally runs a
/// real tcpdump pcap capture on lo with a positive control and counts captured packets.
/// Set RANG_TELEMETRY_CAPTURE_SECS=600 and RANG_TELEMETRY_PCAP=1 for the 10-minute capture.
#[test]
fn off_session_zero_sends_capture() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    let secs: u64 = std::env::var("RANG_TELEMETRY_CAPTURE_SECS")
        .unwrap_or_else(|_| "2".into())
        .parse()
        .expect("RANG_TELEMETRY_CAPTURE_SECS must be a number");
    let pcap = std::env::var("RANG_TELEMETRY_PCAP").unwrap_or_default() == "1";
    let dir = std::env::temp_dir().join(format!("rang-t0910-capture-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port(); // privacy-check: allow (std TcpListener method, not a host name)
    listener.set_nonblocking(true).unwrap();
    let connections = Arc::new(AtomicUsize::new(0));
    let bytes = Arc::new(AtomicUsize::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (c, b, s) = (Arc::clone(&connections), Arc::clone(&bytes), Arc::clone(&stop));
    let watcher = thread::spawn(move || {
        while !s.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    c.fetch_add(1, Ordering::Relaxed);
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = stream.read(&mut buf) {
                        if n == 0 { break; }
                        b.fetch_add(n, Ordering::Relaxed);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(20)),
                Err(_) => break,
            }
        }
    });
    let endpoint = format!("http://127.0.0.1:{port}/v1");
    let fx = Fixture::new(&dir, &endpoint, "stable");
    let rounds = Arc::new(AtomicUsize::new(0));
    let measured = Arc::new(Mutex::new(Duration::ZERO));
    let mut run_session = || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(secs) {
            for args in [&["status"][..], &["show"][..], &["off"][..]] {
                let r = fx.call(args);
                assert!(r.status.success() && r.stdout == b"off\n", "off session must stay off: {args:?} {}", String::from_utf8_lossy(&r.stderr));
            }
            // Explicit send refusal while off (D01.9 / D09.12).
            let r = fx.call(&["show", "--send"]);
            assert_eq!(r.status.code(), Some(1));
            assert!(String::from_utf8_lossy(&r.stderr).contains("telemetry is off: nothing sent"));
            rounds.fetch_add(1, Ordering::Relaxed);
            if start.elapsed() < Duration::from_secs(secs) {
                thread::sleep(Duration::from_secs(1));
            }
        }
        *measured.lock().unwrap() = start.elapsed();
    };

    let mut control_note = String::new();
    let mut pcap_result: Option<(u64, String, String)> = None;
    if pcap {
        // Positive control: prove the sudo/tcpdump/pcap pipeline sees packets on a distinct
        // port before relying on zero packets for the endpoint filter.
        let control = TcpListener::bind("127.0.0.1:0").unwrap();
        let control_port = control.local_addr().unwrap().port(); // privacy-check: allow (std TcpListener method, not a host name)
        control.set_nonblocking(true).unwrap();
        let ctrl_stop = Arc::new(AtomicBool::new(false));
        let cs = Arc::clone(&ctrl_stop);
        let accepter = thread::spawn(move || {
            while !cs.load(Ordering::Relaxed) {
                match control.accept() {
                    Ok((mut stream, _)) => { let _ = stream.write_all(b"x"); }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
        });
        let control_filter = format!("host 127.0.0.1 and port {control_port}");
        let (positive, _) = tcpdump_pcap_capture(&control_filter, &dir.join("control.pcap"), || {
            for _ in 0..20 {
                let _ = TcpStream::connect(("127.0.0.1", control_port));
                thread::sleep(Duration::from_millis(25));
            }
            thread::sleep(Duration::from_millis(300));
        });
        ctrl_stop.store(true, Ordering::Relaxed);
        accepter.join().unwrap();
        assert!(positive > 0, "positive control saw zero packets; capture pipeline is not proven");
        control_note = format!("positive control {positive} packets on port {control_port}");

        let filter = format!("host 127.0.0.1 and port {port}");
        let (packets, cmd) = tcpdump_pcap_capture(&filter, &dir.join("endpoint.pcap"), &mut run_session);
        pcap_result = Some((packets, filter, cmd));
    } else {
        run_session();
    }
    let elapsed = *measured.lock().unwrap();
    stop.store(true, Ordering::Relaxed);
    watcher.join().unwrap();
    let accepted = connections.load(Ordering::Relaxed);
    let received = bytes.load(Ordering::Relaxed);
    assert_eq!(accepted, 0);
    assert_eq!(received, 0);
    let rounds = rounds.load(Ordering::Relaxed);
    if let Some((packets, filter, cmd)) = pcap_result {
        assert_eq!(packets, 0, "pcap captured {packets} packets on the endpoint filter");
        println!(
            "ok   - real tcpdump pcap off capture over {:.1}s ({} command rounds; command [{}]; {}; endpoint filter [{}]): 0 captured packets, 0 accepted connections, 0 bytes; show --send refused",
            elapsed.as_secs_f64(), rounds, cmd, control_note, filter
        );
    } else {
        println!(
            "ok   - telemetry off over {:.1}s ({} command rounds; accepted-connection/byte counters only, no pcap): 0 accepted connections, 0 bytes; show --send refused",
            elapsed.as_secs_f64(), rounds
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// A preview that cannot be written to stdout stops the verb before send or log.
#[test]
fn preview_write_failure_sends_nothing() {
    use std::process::Stdio;

    let dir = std::env::temp_dir().join(format!("rang-t0910-full-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let stub = Stub::start();
    let fx = Fixture::new(&dir, &stub.endpoint, "stable");
    assert!(fx.call(&["on", "--usage"]).status.success());
    let full = fs::File::create("/dev/full").expect("open /dev/full");
    let r = Command::new(env!("CARGO_BIN_EXE_rang"))
        .arg("telemetry").args(["show", "--send"])
        .env("RANG_TELEMETRY_ROOT", &fx.root)
        .env("RANG_TELEMETRY_OS_RELEASE", &fx.os_release)
        .env("RANG_TELEMETRY_ENDPOINT", &stub.endpoint)
        .env("RANG_TELEMETRY_NOW", fx.now)
        .stdout(Stdio::from(full))
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&r.stderr).contains("cannot print preview"), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(stub.count(), 0, "a failed preview must not trigger a send");
    assert!(!fx.root.join("logs/sent.jsonl").exists());
    ok("a preview that cannot be written (/dev/full) exits nonzero with zero sends and no log");
    let _ = fs::remove_dir_all(&dir);
}

/// forget local cleanup: normal removal and an injected non-NotFound removal error.
#[test]
fn forget_reports_local_cleanup_failure_accurately() {
    let dir = std::env::temp_dir().join(format!("rang-t0910-cleanup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let stub = Stub::start();
    let fx = Fixture::new(&dir, &stub.endpoint, "stable");
    assert!(fx.call(&["on", "--usage"]).status.success());
    let old_id = obj(&fx.call(&["show"]).stdout).get("install_id").unwrap().as_str().unwrap().to_string();
    fs::write(fx.root.join("pending-crash.json"), "{}").unwrap();
    fs::write(fx.root.join("counters.json"), "{}").unwrap();
    fs::write(fx.root.join("machine-class.json"), "{}").unwrap();

    // (a) Normal cleanup: all pending files removed, success reported.
    let r = fx.call(&["forget"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains("local data cleared"), "{out}");
    for name in ["pending-crash.json", "counters.json", "machine-class.json"] {
        assert!(!fx.root.join(name).exists(), "{name} should have been removed");
    }
    let rotated = obj(fs::read_to_string(fx.root.join("state.json")).unwrap().as_bytes())
        .get("install_id").unwrap().as_str().unwrap().to_string();
    assert_ne!(rotated, old_id);
    ok("forget removes existing pending files and reports local data cleared");

    // (b) Injected cleanup failure: pending-crash.json is a non-empty directory, so
    // remove_file fails with EISDIR (distinct from NotFound).
    assert!(fx.call(&["on", "--usage"]).status.success());
    let old_id = obj(&fx.call(&["show"]).stdout).get("install_id").unwrap().as_str().unwrap().to_string();
    fs::create_dir_all(fx.root.join("pending-crash.json")).unwrap();
    fs::write(fx.root.join("pending-crash.json/keep"), "x").unwrap();
    fs::write(fx.root.join("counters.json"), "{}").unwrap();
    let before = stub.count();
    let r = fx.call(&["forget"]);
    assert_eq!(r.status.code(), Some(1));
    assert_eq!(stub.count(), before + 1, "remote delete was still attempted");
    assert_eq!(obj(&stub.last().1).get("install_id").unwrap().as_str(), Some(old_id.as_str()));
    let out = String::from_utf8_lossy(&r.stdout);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(out.contains("local cleanup incomplete") && !out.contains("local data cleared"), "{out}");
    assert!(err.contains("could not remove") && err.contains("pending-crash.json"), "{err}");
    assert!(!fx.root.join("counters.json").exists(), "other pending files are still removed");
    let rotated = obj(fs::read_to_string(fx.root.join("state.json")).unwrap().as_bytes())
        .get("install_id").unwrap().as_str().unwrap().to_string();
    assert_ne!(rotated, old_id, "rotation is still persisted");

    // JSON must not claim ok:true on a partial failure.
    fs::create_dir_all(fx.root.join("pending-crash.json")).unwrap();
    fs::write(fx.root.join("pending-crash.json/keep"), "x").unwrap();
    let r = fx.call(&["forget", "--json"]);
    assert_eq!(r.status.code(), Some(1));
    let json = obj(&r.stdout);
    assert_eq!(json.get("ok"), Some(&Value::Bool(false)));
    assert_eq!(json.get("partial"), Some(&Value::Bool(true)));
    ok("a local cleanup error reports partial failure, nonzero exit, no cleared claim, and persisted rotation");
    let _ = fs::remove_dir_all(&dir);
}

/// Safe fixture for the capture lifecycle guard: a harmless `sleep 30` child is owned by
/// ProcGuard and must be terminated and reaped even when an early readiness failure panics,
/// and on the normal stop path (including a bounded termination check).
#[test]
fn proc_guard_reaps_child_on_early_failure_and_normal_stop() {
    use std::time::{Duration, Instant};

    fn alive(pid: u32) -> bool {
        Command::new("kill").args(["-0", &pid.to_string()]).status().map(|s| s.success()).unwrap_or(false)
    }

    let mut pid = 0u32;
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        pid = child.id();
        let _guard = ProcGuard::new(child, false);
        panic!("simulated readiness failure");
    }));
    assert!(panicked.is_err());
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(pid), "guarded child {pid} survived an early failure");
    ok("ProcGuard terminates and reaps a child on an early readiness failure (harmless sleep fixture)");

    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let mut guard = ProcGuard::new(child, false);
    let result = guard.stop("-INT", Duration::from_secs(5));
    assert!(result.is_ok(), "normal stop failed: {result:?}");
    assert!(!alive(pid), "guarded child {pid} survived SIGINT and reaping");
    ok("ProcGuard stops and reaps a child within a bounded deadline on the normal path");
}

/// Bounded failure-path fixtures with harmless children (no sudo/tcpdump): stalled signal
/// helper, failing signal helper, already-exited child, and observable Drop failure.
#[test]
fn proc_guard_bounds_helper_failures_and_reports_drop_failure() {
    use std::time::{Duration, Instant};

    fn alive(pid: u32) -> bool {
        // An unreaped zombie is a terminated process, not a live one.
        if let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) {
            if let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r.trim()) {
                return !rest.starts_with('Z');
            }
        }
        Command::new("kill").args(["-0", &pid.to_string()]).status().map(|s| s.success()).unwrap_or(false)
    }

    // 1. Stalled signal helper is bounded; fallback SIGKILL still reaps the child.
    let calls = Arc::new(AtomicUsize::new(0));
    let diag = Arc::new(Mutex::new(Vec::new()));
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let mut guard = ProcGuard::with_signaler(child, Signaler::StalledFirstThenDirect(calls), Arc::clone(&diag));
    let start = Instant::now();
    let err = guard.stop("-INT", Duration::from_secs(1)).err().expect("stalled helper must surface an error");
    let elapsed = start.elapsed();
    assert!(err.contains("cleanup helper exceeded") && err.contains("was killed"), "{err}");
    assert!(elapsed < Duration::from_secs(4), "cleanup exceeded bounded time: {elapsed:?}");
    assert!(guard.reaped && !alive(pid), "child must be reaped after fallback");
    assert!(!guard.diagnostics().is_empty(), "cleanup error must be recorded");
    ok("ProcGuard bounds a stalled signal helper and reaps the child via fallback");

    // 2. Failing signal while the child is alive falls through to fallback and surfaces the error.
    let calls = Arc::new(AtomicUsize::new(0));
    let diag = Arc::new(Mutex::new(Vec::new()));
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let pid = child.id();
    let mut guard = ProcGuard::with_signaler(child, Signaler::FailFirstThenDirect(calls), Arc::clone(&diag));
    let err = guard.stop("-INT", Duration::from_secs(1)).err().expect("failed helper must surface an error");
    assert!(err.contains("false") && err.contains("child exited"), "{err}");
    assert!(guard.reaped && !alive(pid), "child must be reaped after fallback");
    ok("ProcGuard falls through to fallback when the signal helper fails with the child alive");

    // 3. Already-exited child is reaped cleanly even with a failing signal helper.
    let diag = Arc::new(Mutex::new(Vec::new()));
    let child = Command::new("sh").args(["-c", "exit 7"]).spawn().unwrap();
    thread::sleep(Duration::from_millis(150));
    let mut guard = ProcGuard::with_signaler(child, Signaler::AlwaysFail, Arc::clone(&diag));
    let status = guard.stop("-INT", Duration::from_secs(1)).expect("already-exited child must be reaped cleanly");
    assert_eq!(status.code(), Some(7));
    assert!(guard.reaped && diag.lock().unwrap().is_empty(), "signal helper must not be blamed for an already-exited child");
    ok("ProcGuard reaps an already-exited child without treating signal failure as an error");

    // 4. Drop failure is observable (loud panic + diagnostic record); fixture cleans up.
    let diag = Arc::new(Mutex::new(Vec::new()));
    let mut escaped_pid = 0u32;
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        escaped_pid = child.id();
        let guard = ProcGuard::with_signaler(child, Signaler::AlwaysFail, Arc::clone(&diag));
        drop(guard);
    }));
    assert!(panicked.is_err(), "Drop must report cleanup failure loudly");
    let diagnostics = diag.lock().unwrap().clone();
    assert!(
        diagnostics.iter().any(|d| d.contains("DROP cleanup failed") && d.contains(&escaped_pid.to_string())),
        "{diagnostics:?}"
    );
    let _ = Command::new("kill").args(["-KILL", &escaped_pid.to_string()]).status();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(escaped_pid) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!alive(escaped_pid), "fixture must clean up its child");
    ok("ProcGuard reports Drop cleanup failure loudly with pid and diagnostic record");
}

/// The separate `rang-telemetry` executable runs standalone and `rang telemetry` delegates
/// to it with identical results.
#[test]
fn separate_binary_runs_standalone_and_rang_delegates() {
    let dir = std::env::temp_dir().join(format!("rang-t0910-delegate-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let stub = Stub::start();
    let fx = Fixture::new(&dir, &stub.endpoint, "stable");
    let run_bin = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rang-telemetry"))
            .args(args)
            .env("RANG_TELEMETRY_ROOT", &fx.root)
            .env("RANG_TELEMETRY_OS_RELEASE", &fx.os_release)
            .env("RANG_TELEMETRY_ENDPOINT", &stub.endpoint)
            .env("RANG_TELEMETRY_NOW", fx.now)
            .output()
            .unwrap()
    };
    let off = run_bin(&["status"]);
    assert!(off.status.success() && off.stdout == b"off\n");
    let man = run_bin(&["--man"]);
    assert!(man.status.success() && String::from_utf8_lossy(&man.stdout).contains(".SH TELEMETRY"));
    let help = fx.call(&["--help"]);
    assert!(help.status.success() && String::from_utf8_lossy(&help.stdout).contains("usage: rang telemetry"));
    assert!(fx.call(&["on", "--usage"]).status.success());
    assert_eq!(fx.call(&["show"]).stdout, run_bin(&["show"]).stdout);
    assert_eq!(fx.call(&["status"]).stdout, run_bin(&["status"]).stdout);
    ok("rang telemetry delegates identically to the small separate rang-telemetry binary, which also runs standalone");
    let _ = fs::remove_dir_all(&dir);
}

/// Acceptance for the static binaries built by build.sh into out/bin (and installed into the
/// image): when RANG_TELEMETRY_INSTALLED_DIR is set, verify `rang telemetry` delegates to the
/// sibling `rang-telemetry` there, and fails clearly when that sibling is absent. When unset,
/// report the skip honestly rather than claiming the installed-binary check passed.
#[test]
fn installed_static_binaries_delegate() {
    use std::os::unix::fs::PermissionsExt;

    let Some(installed) = std::env::var_os("RANG_TELEMETRY_INSTALLED_DIR") else {
        println!("ok   - installed static binaries delegation skipped (RANG_TELEMETRY_INSTALLED_DIR unset)");
        return;
    };
    let installed = PathBuf::from(installed);
    let rang = installed.join("rang");
    let telemetry = installed.join("rang-telemetry");
    for p in [&rang, &telemetry] {
        assert!(p.is_file(), "missing installed binary {}", p.display());
        assert_ne!(fs::metadata(p).unwrap().permissions().mode() & 0o111, 0, "{} is not executable", p.display());
    }
    let dir = std::env::temp_dir().join(format!("rang-t0910-installed-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let os_release = dir.join("os-release");
    fs::write(&os_release, format!("ID={}\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL=stable\n", env!("RANG_PRODUCT_ID"))).unwrap();
    let root = dir.join("state");
    let run = |program: &PathBuf, args: &[&str]| {
        Command::new(program)
            .args(args)
            .env("RANG_TELEMETRY_ROOT", &root)
            .env("RANG_TELEMETRY_OS_RELEASE", &os_release)
            .env("RANG_TELEMETRY_ENDPOINT", "https://telemetry.invalid/v1")
            .env("RANG_TELEMETRY_NOW", "1767225600")
            .output()
            .unwrap()
    };

    let via_rang = run(&rang, &["telemetry", "status", "--json"]);
    let via_bin = run(&telemetry, &["status", "--json"]);
    assert_eq!(via_rang.status.code(), via_bin.status.code());
    assert!(via_rang.status.success());
    assert_eq!(via_rang.stdout, via_bin.stdout);
    assert_eq!(via_rang.stderr, via_bin.stderr);
    assert_eq!(obj(&via_rang.stdout).get("off"), Some(&Value::Bool(true)));
    ok("installed static binaries: rang telemetry status --json prints off and matches rang-telemetry byte for byte");

    let (via_rang, via_bin) = (run(&rang, &["telemetry", "show"]), run(&telemetry, &["show"]));
    assert_eq!((via_rang.status.code(), &via_rang.stdout, &via_rang.stderr), (via_bin.status.code(), &via_bin.stdout, &via_bin.stderr));
    assert_eq!(via_rang.stdout, b"off\n");
    let (help, bin_help) = (run(&rang, &["telemetry", "--help"]), run(&telemetry, &["--help"]));
    assert_eq!(help.status.code(), Some(0));
    assert_eq!(bin_help.status.code(), Some(0));
    assert_eq!(help.stderr, bin_help.stderr);
    assert!(String::from_utf8_lossy(&help.stdout).contains("usage: rang telemetry"));
    assert!(String::from_utf8_lossy(&bin_help.stdout).contains("usage: rang telemetry"));
    ok("installed static binaries: show and --help delegate correctly (dispatcher adds the summary line to --help)");

    let on = run(&rang, &["telemetry", "on", "--usage"]);
    assert!(on.status.success(), "{}", String::from_utf8_lossy(&on.stderr));
    let (via_rang, via_bin) = (run(&rang, &["telemetry", "show"]), run(&telemetry, &["show"]));
    assert_eq!(via_rang.status.code(), via_bin.status.code());
    assert_eq!(via_rang.stdout, via_bin.stdout);
    assert_eq!(via_rang.stderr, via_bin.stderr);
    assert_eq!(obj(&via_rang.stdout).get("week").and_then(|v| v.as_str()), Some("2026-W01"));
    assert!(run(&rang, &["telemetry", "off"]).status.success());
    ok("installed static binaries: usage report bytes from rang telemetry show equal rang-telemetry show");

    // Missing sibling: copy rang alone to a scratch dir with an empty PATH so it cannot find
    // rang-telemetry anywhere; the delegated verb must fail clearly and nonzero.
    let alone = dir.join("alone");
    fs::create_dir_all(&alone).unwrap();
    let lone = alone.join("rang");
    fs::copy(&rang, &lone).unwrap();
    fs::set_permissions(&lone, fs::Permissions::from_mode(0o755)).unwrap();
    let missing = Command::new(&lone)
        .args(["telemetry", "status"])
        .env("PATH", &alone)
        .env_remove("RANG_TELEMETRY_BIN")
        .env("RANG_TELEMETRY_ROOT", &root)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&missing.stderr);
    assert_eq!(missing.status.code(), Some(1));
    assert!(err.contains("rang-telemetry") && err.contains("cannot run"), "{err}");
    ok("installed static binaries: missing sibling rang-telemetry fails clearly with nonzero exit");
    let _ = fs::remove_dir_all(&dir);
}
