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
use std::sync::{Arc, Mutex};
use std::thread;

type Captures = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

struct Stub {
    endpoint: String,
    captures: Captures,
}

impl Stub {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback stub");
        let port = listener.local_addr().unwrap().port(); // privacy-check: allow (std TcpListener method, not a host name)
        let captures: Captures = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&captures);
        thread::spawn(move || {
            for incoming in listener.incoming() {
                let Ok(mut stream) = incoming else { break };
                let Some((path, body)) = read_request(&mut stream) else { continue };
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                shared.lock().unwrap().push((path, body));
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
        fs::write(&self.os_release, format!("ID=rangos\nVERSION_ID=0.1.0\nVARIANT_ID=core-vm\nCHANNEL={channel}\n")).unwrap();
        self
    }

    fn call(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rang"))
            .arg("telemetry")
            .args(args)
            .env("RANG_TELEMETRY_ROOT", &self.root)
            .env("RANG_TELEMETRY_OS_RELEASE", &self.os_release)
            .env("RANG_TELEMETRY_ENDPOINT", &self.endpoint)
            .env("RANG_TELEMETRY_NOW", self.now)
            .output()
            .expect("run rang telemetry")
    }
}

fn obj(text: &[u8]) -> Value {
    json::parse(&String::from_utf8_lossy(text)).unwrap()
}

fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or_else(|| panic!("missing field {key} in {}", rangcli::telemetry::serialize(v)))
}

fn write_json(path: &PathBuf, v: &Value) {
    fs::write(path, format!("{}\n", rangcli::telemetry::serialize(v))).unwrap();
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
        "with telemetry off, a session produces zero packets to the endpoint", &mut fails);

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
