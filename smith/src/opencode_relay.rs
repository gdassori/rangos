// SPDX-License-Identifier: Apache-2.0
//! Explicit, fixed OpenCode file-demo relay. Authentication is provisioned externally.
#[path = "../../cli/src/json.rs"]
mod json;

use json::{parse, quote, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LIMIT: usize = 128 * 1024;
const TURNS: usize = 4;
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const ENDPOINT: &str = "https://opencode.ai/inference/openai/v1/chat/completions";
type Result<T> = std::result::Result<T, &'static str>;

fn model_ok(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
}

fn token_ok(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 4096
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
}

fn bounded_frame(input: &mut impl BufRead) -> Result<Option<String>> {
    let mut bytes = Vec::new();
    input
        .take((LIMIT + 1) as u64)
        .read_until(b'\n', &mut bytes)
        .map_err(|_| "Smith frame read failed")?;
    if bytes.is_empty() {
        return Ok(None);
    }
    if bytes.last() != Some(&b'\n') {
        return Err("Missing or oversized Smith frame");
    }
    bytes.pop();
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| "Invalid Smith frame encoding")
}

fn validate_request(raw: &str, model: &str, turn: usize) -> Result<()> {
    if raw.len() > LIMIT || turn >= TURNS {
        return Err("Invalid request size or turn");
    }
    let value = parse(raw).map_err(|_| "Invalid Smith request JSON")?;
    if !unique(&value)
        || value.as_obj().map(|v| v.len()) != Some(5)
        || value.get("model").and_then(Value::as_str) != Some(model)
        || value.get("stream") != Some(&Value::Bool(false))
        || value
            .get("messages")
            .and_then(Value::as_arr)
            .map(|v| v.len())
            != Some(2 + 2 * turn)
        || value.get("tools").and_then(Value::as_arr).map(|v| v.len()) != Some(3)
    {
        return Err("Unexpected Smith request envelope");
    }
    let choice = value
        .get("tool_choice")
        .ok_or("Missing Smith tool choice")?;
    let expected = ["create_file", "read_file", "replace_file"];
    let tools = value
        .get("tools")
        .and_then(Value::as_arr)
        .ok_or("Missing Smith tools")?;
    if !tools.iter().zip(expected).all(|(tool, name)| {
        tool.get("type").and_then(Value::as_str) == Some("function")
            && tool
                .get("function")
                .and_then(|v| v.get("name"))
                .and_then(Value::as_str)
                == Some(name)
    }) {
        return Err("Unexpected Smith tool inventory");
    }
    if turn == TURNS - 1 {
        if choice.as_str() != Some("none") {
            return Err("Unexpected final tool choice");
        }
    } else if choice
        .get("function")
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        != Some(expected[turn])
    {
        return Err("Unexpected Smith tool choice");
    }
    Ok(())
}

fn compact(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => out.push_str(n),
        Value::Str(s) => out.push_str(&quote(s)),
        Value::Arr(a) => {
            out.push('[');
            for (i, item) in a.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                compact(item, out);
            }
            out.push(']');
        }
        Value::Obj(o) => {
            out.push('{');
            for (i, (key, item)) in o.iter().enumerate() {
                if i != 0 {
                    out.push(',');
                }
                out.push_str(&quote(key));
                out.push(':');
                compact(item, out);
            }
            out.push('}');
        }
    }
}

fn unique(value: &Value) -> bool {
    match value {
        Value::Obj(o) => {
            let mut keys = std::collections::HashSet::new();
            o.iter().all(|(k, v)| keys.insert(k) && unique(v))
        }
        Value::Arr(a) => a.iter().all(unique),
        _ => true,
    }
}

struct Response {
    frame: String,
    tokens: Option<u64>,
}

fn checked_response(raw: &[u8], model: &str) -> Result<Response> {
    // The transport appends a separate three-digit HTTP status line.
    let body = raw
        .strip_suffix(b"\n200")
        .ok_or("Provider HTTP status was not 200")?;
    if body.len() > LIMIT {
        return Err("Provider response exceeded limit");
    }
    let value = parse(std::str::from_utf8(body).map_err(|_| "Invalid provider encoding")?)
        .map_err(|_| "Invalid provider JSON")?;
    if !unique(&value) || value.get("model").and_then(Value::as_str) != Some(model) {
        return Err("Provider model was absent, inconsistent or ambiguous");
    }
    let tokens = match value.get("usage").and_then(|v| v.get("total_tokens")) {
        Some(Value::Num(n)) => n.parse::<u64>().ok(),
        _ => None,
    };
    let mut frame = String::new();
    compact(&value, &mut frame);
    if frame.len() > LIMIT {
        return Err("Compacted response exceeded limit");
    }
    frame.push('\n');
    Ok(Response { frame, tokens })
}

fn curl_quote(value: &str) -> String {
    // curl config double-quoted values use backslash escapes.
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn authorized_post(token: &str, raw: &str) -> Result<Vec<u8>> {
    if !token_ok(token) || raw.len() > LIMIT || raw.contains(['\r', '\n', '\0']) {
        return Err("Invalid transport input");
    }
    // No shell, redirects, proxy environment, user curlrc or credential on argv.
    let mut child = Guard(
        Command::new("/usr/bin/curl")
            .env_clear()
            .args([
                "--disable",
                "--silent",
                "--fail",
                "--proto",
                "=https",
                "--connect-timeout",
                "10",
                "--max-time",
                "30",
                "--max-filesize",
                "131072",
                "--request",
                "POST",
                "--url",
                ENDPOINT,
                "--header",
                "Content-Type: application/json",
                "--write-out",
                "\n%{http_code}",
                "--config",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Unable to start authorized HTTPS transport")?,
    );
    let config = format!(
        "header = {}\ndata-binary = {}\n",
        curl_quote(&format!("Authorization: Bearer {token}")),
        curl_quote(raw)
    );
    child
        .0
        .stdin
        .take()
        .ok_or("Transport input unavailable")?
        .write_all(config.as_bytes())
        .map_err(|_| "Transport input failed")?;
    let mut output = Vec::new();
    child
        .0
        .stdout
        .take()
        .ok_or("Transport output unavailable")?
        .take((LIMIT + 5) as u64)
        .read_to_end(&mut output)
        .map_err(|_| "Transport output failed")?;
    if output.len() > LIMIT + 4 {
        return Err("Transport output exceeded limit");
    }
    if !child
        .0
        .wait()
        .map_err(|_| "Transport exit unavailable")?
        .success()
    {
        return Err("Authorized HTTPS transport failed");
    }
    Ok(output)
}

fn run_exchange(
    model: &str,
    mut request: impl FnMut() -> Result<String>,
    mut post: impl FnMut(&str) -> Result<Vec<u8>>,
    mut respond: impl FnMut(String) -> Result<()>,
    mut report: impl FnMut(usize, u128, Option<u64>),
) -> Result<()> {
    for turn in 0..TURNS {
        let raw = request()?;
        validate_request(&raw, model, turn)?;
        let started = Instant::now();
        let response = checked_response(&post(&raw)?, model)?;
        let elapsed = started.elapsed().as_millis();
        respond(response.frame)?;
        report(turn + 1, elapsed, response.tokens);
    }
    Ok(())
}

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..128 {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("smith-relay-{}-{index}", std::process::id()));
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err("Could not create private relay scratch directory"),
            }
        }
        Err("Could not allocate private relay scratch directory")
    }
    fn check_clean(&self) -> Result<()> {
        // Do not recursively remove anything: normal Smith shutdown must clean its own directory.
        std::fs::remove_dir(&self.0).map_err(|_| "Smith scratch directory cleanup incomplete")
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// Run the reviewed Smith binary with a caller-supplied transport.
/// Production uses only the fixed Console endpoint; tests inject offline responses.
pub fn run_harness(
    path: &std::path::Path,
    model: &str,
    post: impl FnMut(&str) -> Result<Vec<u8>>,
    report: impl FnMut(usize, u128, Option<u64>),
) -> Result<()> {
    if !model_ok(model) {
        return Err("Invalid model");
    }
    let scratch = Scratch::new()?;
    // The reviewed sibling harness never inherits service authorization.
    let mut smith = Guard(
        Command::new(path)
            .env_clear()
            .env("TMPDIR", &scratch.0)
            .args(["file-demo", model])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|_| "Unable to start Smith")?,
    );
    let mut input = smith.0.stdin.take().ok_or("Smith input unavailable")?;
    let output = smith.0.stdout.take().ok_or("Smith output unavailable")?;
    let (frames_tx, frames_rx) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut reader = BufReader::new(output);
        for _ in 0..=TURNS {
            let frame = bounded_frame(&mut reader);
            let failed = !matches!(frame, Ok(Some(_)));
            if frames_tx.send(frame).is_err() || failed {
                break;
            }
        }
    });
    let (responses_tx, responses_rx) = mpsc::sync_channel::<String>(1);
    let (acks_tx, acks_rx) = mpsc::channel();
    let writer = std::thread::spawn(move || {
        for frame in responses_rx {
            let result = input
                .write_all(frame.as_bytes())
                .and_then(|_| input.flush())
                .map_err(|_| "Smith response write failed");
            let failed = result.is_err();
            if acks_tx.send(result).is_err() || failed {
                break;
            }
        }
    });
    let outcome = run_exchange(
        model,
        || {
            frames_rx
                .recv_timeout(IO_TIMEOUT)
                .map_err(|_| "Smith request timeout")??
                .ok_or("Smith exited before completing four turns")
        },
        post,
        |frame| {
            responses_tx
                .try_send(frame)
                .map_err(|_| "Smith response channel blocked")?;
            acks_rx
                .recv_timeout(IO_TIMEOUT)
                .map_err(|_| "Smith response timeout")?
        },
        report,
    );
    drop(responses_tx);
    // Closing the input lets Smith reject EOF and run its normal cleanup.
    // On failure, give it a bounded grace period before Guard kills/reaps it.
    if outcome.is_err() {
        let deadline = Instant::now() + Duration::from_secs(1);
        while Instant::now() < deadline {
            match smith.0.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    }
    let result = outcome.and_then(|_| {
        let deadline = Instant::now() + IO_TIMEOUT;
        loop {
            if let Ok(Some(status)) = smith.0.try_wait() {
                if !status.success() {
                    return Err("Smith rejected the provider response");
                }
                // EOF is expected after the fourth response, never a fifth request.
                match frames_rx.recv_timeout(IO_TIMEOUT) {
                    Ok(Ok(Some(_))) | Ok(Err(_)) => {
                        return Err("Smith emitted an invalid extra frame")
                    }
                    Ok(Ok(None)) => return Ok(()),
                    Err(_) => return Err("Smith output did not terminate"),
                }
            }
            if Instant::now() >= deadline {
                return Err("Smith exit timeout");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    drop(smith);
    let _ = reader.join();
    let _ = writer.join();
    scratch.check_clean()?;
    result
}

fn run(model: &str, token: &str) -> Result<()> {
    if !token_ok(token) {
        return Err("Invalid externally supplied authorization");
    }
    let path = std::env::current_exe()
        .map_err(|_| "Relay path unavailable")?
        .with_file_name("smith");
    run_harness(
        &path,
        model,
        |raw| authorized_post(token, raw),
        |turn, elapsed, tokens| {
            eprintln!(
                "relay turn={turn} provider_http_ms={elapsed} total_tokens={}",
                tokens.map_or_else(|| "unavailable".to_owned(), |n| n.to_string())
            );
        },
    )?;
    eprintln!("PASS opencode-file-demo model={model} turns={TURNS} endpoint=console");
    Ok(())
}

pub fn main_entry() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [model] => std::env::var("OPENCODE_API_KEY")
            .map_err(|_| "Authorized transport credential unavailable")
            .and_then(|token| run(model, &token)),
        _ => Err("usage: smith-opencode-demo MODEL"),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("smith-opencode-demo: {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(turn: usize) -> String {
        let messages = vec!["{}"; 2 + 2 * turn].join(",");
        let choice = [
            r#"{"function":{"name":"create_file"}}"#,
            r#"{"function":{"name":"read_file"}}"#,
            r#"{"function":{"name":"replace_file"}}"#,
            r#""none""#,
        ][turn];
        format!(
            r#"{{"model":"test","stream":false,"messages":[{messages}],"tools":[{{"type":"function","function":{{"name":"create_file"}}}},{{"type":"function","function":{{"name":"read_file"}}}},{{"type":"function","function":{{"name":"replace_file"}}}}],"tool_choice":{choice}}}"#
        )
    }

    #[test]
    fn four_turns_only_and_fail_closed() {
        let mut index = 0;
        let mut sent = 0;
        run_exchange(
            "test",
            || {
                let r = request(index);
                index += 1;
                Ok(r)
            },
            |_| Ok(b"{\n\"model\":\"test\",\"usage\":{\"total_tokens\":7}}\n200".to_vec()),
            |response| {
                assert_eq!(response.lines().count(), 1);
                sent += 1;
                Ok(())
            },
            |_, _, tokens| assert_eq!(tokens, Some(7)),
        )
        .unwrap();
        assert_eq!((index, sent), (4, 4));
        let mut count = 0;
        assert!(run_exchange(
            "test",
            || Ok(request(1)),
            |_| {
                count += 1;
                Ok(vec![])
            },
            |_| Ok(()),
            |_, _, _| {}
        )
        .is_err());
        assert_eq!(count, 0);
    }

    #[test]
    fn response_requires_success_exact_model_and_unique_json() {
        assert!(checked_response(b"{\"model\":\"test\"}\n200", "test").is_ok());
        for bad in [
            b"{\"model\":\"other\"}\n200".as_slice(),
            b"{}\n200",
            b"{\"model\":\"test\",\"model\":\"test\"}\n200",
            b"{\"model\":\"test\"}\n302",
            b"bad\n200",
        ] {
            assert!(checked_response(bad, "test").is_err());
        }
        assert!(
            checked_response(&[vec![b' '; LIMIT + 1], b"\n200".to_vec()].concat(), "test").is_err()
        );
    }

    #[test]
    fn bounds_frames_and_configuration_input() {
        assert_eq!(
            bounded_frame(&mut b"{}\n".as_slice()).unwrap().as_deref(),
            Some("{}")
        );
        assert_eq!(bounded_frame(&mut b"".as_slice()).unwrap(), None);
        assert!(bounded_frame(&mut b"{}".as_slice()).is_err());
        assert!(bounded_frame(&mut vec![b'a'; LIMIT + 2].as_slice()).is_err());
        assert!(token_ok("example-._~+/="));
        assert!(!token_ok("example\nheader"));
        assert!(!model_ok("model\n"));
        assert_eq!(
            curl_quote(r#"{"content":"a\nb"}"#),
            r#""{\"content\":\"a\\nb\"}""#
        );
    }
}
