// SPDX-License-Identifier: Apache-2.0
//! The transport-neutral native tool loop for the fixed Smith file demo (GUI-239).

use super::{choice, decode, field, quote, single, string, Value, LIMIT};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

const NAME: &str = "hello.txt";
const INITIAL: &str = "hi\n";
const UPDATED: &str = "hello from Smith\n";
const FINISH: &str = "done";
const SYSTEM: &str =
    "You are Smith. Follow the exact four-turn file demo and use only the provided tools.";
const PROMPT: &str = "Use exactly one native tool call per tool turn, with no text. First call create_file with path hello.txt and content \"hi\\n\". Then call read_file with path hello.txt. Then call replace_file with path hello.txt and content \"hello from Smith\\n\". The content arguments end with a newline byte. After the third tool result, reply with exactly done and no tool call.";

type DemoResult<T> = Result<T, &'static str>;

struct Directory(PathBuf);

impl Directory {
    fn new() -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let temp = std::env::temp_dir();
        for _ in 0..128 {
            let index = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = temp.join(format!("smith-file-demo-{}-{index}", std::process::id()));
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not allocate a private demo directory",
        ))
    }

    fn file(&self) -> PathBuf {
        self.0.join(NAME)
    }

    fn check_identity(&self, file: &File) -> DemoResult<()> {
        let opened = file
            .metadata()
            .map_err(|_| "could not inspect opened file")?;
        let named = fs::symlink_metadata(self.file()).map_err(|_| "could not inspect hello.txt")?;
        if !named.is_file()
            || named.dev() != opened.dev()
            || named.ino() != opened.ino()
            || opened.nlink() != 1
        {
            return Err("hello.txt is not the exclusively created file");
        }
        Ok(())
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.file());
        let _ = fs::remove_dir(&self.0);
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Create,
    Read,
    Replace,
    Finish,
    Done,
}

impl Phase {
    fn tool(self) -> Option<(&'static str, Option<&'static str>, Self)> {
        match self {
            Self::Create => Some(("create_file", Some(INITIAL), Self::Read)),
            Self::Read => Some(("read_file", None, Self::Replace)),
            Self::Replace => Some(("replace_file", Some(UPDATED), Self::Finish)),
            Self::Finish | Self::Done => None,
        }
    }
}

struct AcceptedCall {
    id: String,
    tool: &'static str,
    content: Option<&'static str>,
    result: String,
}

impl AcceptedCall {
    fn history(&self) -> String {
        let content = self
            .content
            .map(|content| format!(r#","content":{}"#, quote(content)))
            .unwrap_or_default();
        let args = format!(r#"{{"path":{}{content}}}"#, quote(NAME));
        format!(
            r#",{{"role":"assistant","content":null,"tool_calls":[{{"id":{},"type":"function","function":{{"name":{},"arguments":{}}}}}]}},{{"role":"tool","tool_call_id":{},"content":{}}}"#,
            quote(&self.id),
            quote(self.tool),
            quote(&args),
            quote(&self.id),
            quote(&self.result)
        )
    }
}

struct Demo {
    directory: Directory,
    file: Option<File>,
    ids: Vec<String>,
    phase: Phase,
}

impl Demo {
    fn new() -> io::Result<Self> {
        Ok(Self {
            directory: Directory::new()?,
            file: None,
            ids: Vec::new(),
            phase: Phase::Create,
        })
    }

    fn accept(&mut self, value: &Value) -> DemoResult<Option<AcceptedCall>> {
        if !matches!(value.get("error"), None | Some(Value::Null)) {
            return Err("provider error response");
        }
        let turn = choice(value)?;
        let message = field(turn, "message")?;
        if !matches!(message.get("function_call"), None | Some(Value::Null)) {
            return Err("unexpected legacy function call");
        }
        if !matches!(message.get("refusal"), None | Some(Value::Null)) {
            return Err("provider refused the request");
        }

        let Some((tool, content, next)) = self.phase.tool() else {
            if matches!(self.phase, Phase::Done) {
                return Err("demo already finished");
            }
            if string(turn, "finish_reason")? != "stop"
                || !matches!(message.get("tool_calls"), None | Some(Value::Null))
                || string(message, "content")? != FINISH
            {
                return Err("expected the exact final answer");
            }
            self.verify_bytes(UPDATED)?;
            self.phase = Phase::Done;
            return Ok(None);
        };

        if string(turn, "finish_reason")? != "tool_calls"
            || !matches!(message.get("content"), None | Some(Value::Null))
        {
            return Err("expected a native tool call");
        }
        let call = single(message, "tool_calls")?;
        let id = string(call, "id")?;
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
            || self.ids.iter().any(|seen| seen == id)
        {
            return Err("invalid or repeated tool call ID");
        }
        let function = field(call, "function")?;
        if string(call, "type")? != "function" || string(function, "name")? != tool {
            return Err("unexpected tool for this phase");
        }
        let args = decode(string(function, "arguments")?)?;
        let expected_count = if content.is_some() { 2 } else { 1 };
        if args.as_obj().map(|items| items.len()) != Some(expected_count)
            || string(&args, "path")? != NAME
        {
            return Err("unexpected file arguments");
        }
        if let Some(expected) = content {
            if string(&args, "content")? != expected {
                return Err("unexpected file content");
            }
        }

        let result = match self.phase {
            Phase::Create => {
                // Exclusive creation rejects every pre-existing entry, including symlinks.
                let mut file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(self.directory.file())
                    .map_err(|_| "could not exclusively create hello.txt")?;
                file.write_all(INITIAL.as_bytes())
                    .map_err(|_| "could not write initial bytes")?;
                self.file = Some(file);
                "created".to_owned()
            }
            Phase::Read => self.read_initial()?.1,
            Phase::Replace => {
                let (file, _) = self.read_initial()?;
                file.seek(SeekFrom::Start(0))
                    .and_then(|_| file.set_len(0))
                    .and_then(|_| file.write_all(UPDATED.as_bytes()))
                    .map_err(|_| "could not replace hello.txt contents")?;
                "replaced".to_owned()
            }
            Phase::Finish | Phase::Done => unreachable!(),
        };

        self.verify_bytes(if matches!(self.phase, Phase::Replace) {
            UPDATED
        } else {
            INITIAL
        })?;
        self.ids.push(id.to_owned());
        self.phase = next;
        Ok(Some(AcceptedCall {
            id: id.to_owned(),
            tool,
            content,
            result,
        }))
    }

    fn verify_bytes(&self, expected: &str) -> DemoResult<()> {
        let file = self.file.as_ref().ok_or("missing created file")?;
        self.directory.check_identity(file)?;
        let mut contents = vec![0; expected.len()];
        let size = file
            .metadata()
            .map_err(|_| "could not inspect opened file")?
            .len();
        if size != expected.len() as u64
            || file.read_exact_at(&mut contents, 0).is_err()
            || contents != expected.as_bytes()
        {
            return Err("hello.txt does not contain the exact expected bytes");
        }
        self.directory.check_identity(file)
    }

    fn read_initial(&mut self) -> DemoResult<(&mut File, String)> {
        let file = self.file.as_mut().ok_or("missing created file")?;
        self.directory.check_identity(file)?;

        // All reads and writes use the descriptor obtained at creation.
        file.seek(SeekFrom::Start(0))
            .map_err(|_| "could not seek in hello.txt")?;
        let mut contents = String::new();
        file.take((INITIAL.len() + 1) as u64)
            .read_to_string(&mut contents)
            .map_err(|_| "could not read initial bytes")?;
        if contents != INITIAL {
            return Err("hello.txt does not contain the exact initial bytes");
        }
        Ok((file, contents))
    }
}

fn tool_schema(name: &str, content: Option<&str>) -> String {
    let (property, required) = match content {
        Some(content) => (
            format!(
                r#", "content":{{"type":"string","enum":[{}]}}"#,
                quote(content)
            ),
            r#", "content""#,
        ),
        None => (String::new(), ""),
    };
    format!(
        r#"{{"type":"function","function":{{"name":{},"parameters":{{"type":"object","properties":{{"path":{{"type":"string","enum":[{}]}}{property}}},"required":["path"{required}],"additionalProperties":false}}}}}}"#,
        quote(name),
        quote(NAME)
    )
}

fn request(model: &str, phase: Phase, history: &str, tools: &str) -> String {
    let choice = match phase.tool() {
        Some((tool, _, _)) => format!(
            r#"{{"type":"function","function":{{"name":{}}}}}"#,
            quote(tool)
        ),
        None => r#""none""#.to_owned(),
    };
    format!(
        r#"{{"model":{},"messages":[{{"role":"system","content":{}}},{{"role":"user","content":{}}}{history}],"tools":[{tools}],"tool_choice":{choice},"stream":false}}"#,
        quote(model),
        quote(SYSTEM),
        quote(PROMPT)
    )
}

fn read_frame(input: &mut impl BufRead) -> DemoResult<String> {
    let mut raw = Vec::new();
    input
        .take((LIMIT + 1) as u64)
        .read_until(b'\n', &mut raw)
        .map_err(|_| "failed to read response frame")?;
    if raw.last() == Some(&b'\n') {
        raw.pop();
        return String::from_utf8(raw).map_err(|_| "response frame is not UTF-8");
    }
    if raw.len() > LIMIT {
        return Err("response frame too large");
    }
    Err("expected a newline-terminated response frame")
}

pub(super) fn run(
    model: &str,
    mut input: impl BufRead,
    mut output: impl Write,
    mut summary: impl Write,
) -> DemoResult<()> {
    let mut demo = Demo::new().map_err(|_| "could not create private demo directory")?;
    let mut history = String::new();
    let tools = [Phase::Create, Phase::Read, Phase::Replace]
        .iter()
        .filter_map(|phase| phase.tool())
        .map(|(name, content, _)| tool_schema(name, content))
        .collect::<Vec<_>>()
        .join(",");

    for turn in 1..=4 {
        writeln!(output, "{}", request(model, demo.phase, &history, &tools))
            .and_then(|_| output.flush())
            .map_err(|_| "could not send request frame")?;
        let sent = Instant::now();
        let raw = read_frame(&mut input)?;
        let wait_ms = sent.elapsed().as_millis();
        let value = decode(&raw)?;
        let response_model = match value.get("model").and_then(Value::as_str) {
            Some(reported) if reported == model => "matches_requested",
            Some(reported) if super::valid_model(reported) => "differs_from_requested",
            _ => "absent_or_invalid",
        };
        let operation = match demo.accept(&value)? {
            Some(call) => {
                history.push_str(&call.history());
                call.tool
            }
            None => "final_answer",
        };
        writeln!(
            summary,
            "file-demo turn={turn} operation={operation} result=verified round_trip_wait_ms={wait_ms} response_model={response_model}"
        )
        .map_err(|_| "could not write demo summary")?;
    }
    writeln!(
        summary,
        "PASS file-demo requested_model={model} provenance=unverified"
    )
    .and_then(|_| summary.flush())
    .map_err(|_| "could not write demo summary")
}

#[cfg(test)]
impl Demo {
    fn step(&mut self, raw: &str) -> DemoResult<Option<AcceptedCall>> {
        self.accept(&decode(raw)?)
    }
}

#[cfg(test)]
fn native_call(id: &str, name: &str, args: &str) -> String {
    format!(
        r#"{{"choices":[{{"finish_reason":"tool_calls","message":{{"role":"assistant","content":null,"tool_calls":[{{"id":{},"type":"function","function":{{"name":{},"arguments":{}}}}}]}}}}]}}"#,
        quote(id),
        quote(name),
        quote(args)
    )
}

#[cfg(test)]
const CREATE: &str = r#"{"path":"hello.txt","content":"hi\n"}"#;
#[cfg(test)]
const READ: &str = r#"{"path":"hello.txt"}"#;
#[cfg(test)]
const REPLACE: &str = r#"{"path":"hello.txt","content":"hello from Smith\n"}"#;
#[cfg(test)]
const FINAL: &str =
    r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]}"#;

#[cfg(test)]
fn assert_result(demo: &mut Demo, id: &str, tool: &str, args: &str, expected: &str) {
    let accepted = demo.step(&native_call(id, tool, args)).unwrap().unwrap();
    assert_eq!(accepted.id, id);
    assert_eq!(accepted.tool, tool);
    assert_eq!(accepted.result, expected);
}

#[test]
fn exchanges_four_correlated_frames_with_a_synthetic_transport() {
    let responses = [
        native_call("create-1", "create_file", CREATE).replacen(
            "{",
            r#"{"model":"test-model","ignored":"discard me","usage":{"total_tokens":42},"#,
            1,
        ),
        native_call("read-2", "read_file", READ).replacen("{", r#"{"model":"different-model","#, 1),
        native_call("replace-3", "replace_file", REPLACE),
        FINAL.to_owned(),
    ];
    let transcript = format!("{}\nunused frame\n", responses.join("\n"));
    let mut input = transcript.as_bytes();
    let mut output = Vec::new();
    let mut summary = Vec::new();
    run("test-model", &mut input, &mut output, &mut summary).unwrap();
    assert_eq!(input, b"unused frame\n");
    let output = String::from_utf8(output).unwrap();
    let requests: Vec<_> = output.lines().map(|line| decode(line).unwrap()).collect();
    assert_eq!(requests.len(), 4);
    let expected = [
        ("create_file", "create-1", CREATE, "created"),
        ("read_file", "read-2", READ, INITIAL),
        ("replace_file", "replace-3", REPLACE, "replaced"),
    ];

    for (turn, request) in requests.iter().enumerate() {
        assert_eq!(string(request, "model").unwrap(), "test-model");
        assert_eq!(field(request, "stream").unwrap(), &Value::Bool(false));
        let advertised = field(request, "tools").unwrap().as_arr().unwrap();
        assert_eq!(advertised.len(), expected.len());
        let messages = field(request, "messages").unwrap().as_arr().unwrap();
        assert_eq!(messages.len(), 2 + 2 * turn);
        let choice = field(request, "tool_choice").unwrap();
        if turn < expected.len() {
            assert_eq!(
                string(field(choice, "function").unwrap(), "name").unwrap(),
                expected[turn].0
            );
        } else {
            assert_eq!(choice.as_str(), Some("none"));
        }
        for (index, (name, id, args, result)) in expected.iter().enumerate() {
            assert_eq!(
                string(field(&advertised[index], "function").unwrap(), "name").unwrap(),
                *name
            );
            if index >= turn {
                continue;
            }
            let assistant = &messages[2 + 2 * index];
            let tool_result = &messages[3 + 2 * index];
            assert_eq!(string(assistant, "role").unwrap(), "assistant");
            assert_eq!(field(assistant, "content").unwrap(), &Value::Null);
            let call = single(assistant, "tool_calls").unwrap();
            assert_eq!(string(call, "id").unwrap(), *id);
            let function = field(call, "function").unwrap();
            assert_eq!(string(function, "name").unwrap(), *name);
            assert_eq!(
                decode(string(function, "arguments").unwrap()).unwrap(),
                decode(args).unwrap()
            );
            assert_eq!(string(tool_result, "role").unwrap(), "tool");
            assert_eq!(string(tool_result, "tool_call_id").unwrap(), *id);
            assert_eq!(string(tool_result, "content").unwrap(), *result);
        }
    }
    assert!(!output.contains("discard me"));
    let summary = String::from_utf8(summary).unwrap();
    assert_eq!(summary.matches("round_trip_wait_ms=").count(), 4);
    assert!(summary.contains("response_model=matches_requested"));
    assert!(summary.contains("response_model=differs_from_requested"));
    assert!(summary.contains("response_model=absent_or_invalid"));
    assert!(summary.contains("PASS file-demo requested_model=test-model provenance=unverified"));
    for private in ["different-model", "discard me", "create-1", "total_tokens"] {
        assert!(!summary.contains(private));
    }
}

#[test]
fn stops_issuing_requests_after_a_rejected_response() {
    let create = native_call("create-1", "create_file", CREATE);
    let read = native_call("read-2", "read_file", READ);
    for (input, requests) in [
        (
            format!("{{\"error\":{{\"message\":\"private provider detail\"}}}}\n{create}\n"),
            1,
        ),
        (
            format!(
                "{create}\n{}\n{read}\n",
                native_call("create-1", "read_file", READ)
            ),
            2,
        ),
        (format!("{create}\n{read}"), 2),
        (format!("{}\n{create}\n", " ".repeat(LIMIT + 1)), 1),
        (format!("{create} {read}\n"), 1),
    ] {
        let mut output = Vec::new();
        let mut summary = Vec::new();
        let error = run("test-model", input.as_bytes(), &mut output, &mut summary).unwrap_err();
        assert!(!error.contains("private provider detail"));
        assert_eq!(String::from_utf8(output).unwrap().lines().count(), requests);
        let summary = String::from_utf8(summary).unwrap();
        assert!(!summary.contains("PASS"));
        assert!(!summary.contains("private provider detail"));
    }
}

#[test]
fn bounds_each_response_frame_and_requires_its_delimiter() {
    let limit_frame = format!("{}\n{FINAL}\n", " ".repeat(LIMIT));
    let mut input = limit_frame.as_bytes();
    assert_eq!(read_frame(&mut input).unwrap().len(), LIMIT);
    assert_eq!(read_frame(&mut input).unwrap(), FINAL);
    assert!(read_frame(&mut input).is_err());
    assert!(read_frame(&mut b"{}".as_slice()).is_err());
    assert!(read_frame(&mut b"\xFF\n".as_slice()).is_err());

    let overlong = format!("{}\n", " ".repeat(LIMIT + 2));
    let mut input = overlong.as_bytes();
    assert_eq!(read_frame(&mut input), Err("response frame too large"));
    assert_eq!(input, b" \n");
}

#[test]
fn verifies_the_fixed_file_again_on_the_final_response() {
    let mut demo = Demo::new().unwrap();
    assert_result(&mut demo, "one", "create_file", CREATE, "created");
    assert_result(&mut demo, "two", "read_file", READ, INITIAL);
    assert_result(&mut demo, "three", "replace_file", REPLACE, "replaced");

    let path = demo.directory.file();
    for changed in ["hello from smith\n", "hello from Smith\n\n", ""] {
        fs::write(&path, changed).unwrap();
        assert!(demo.step(FINAL).is_err());
    }
    fs::write(&path, UPDATED).unwrap();
    assert!(demo.step(FINAL).unwrap().is_none());
}

#[test]
fn native_file_demo_round_trip() {
    let mut demo = Demo::new().unwrap();
    let path = demo.directory.file();
    assert_result(&mut demo, "create-1", "create_file", CREATE, "created");
    assert_eq!(fs::read(&path).unwrap(), b"hi\n");
    assert_result(&mut demo, "read-2", "read_file", READ, "hi\n");
    assert_eq!(fs::read(&path).unwrap(), b"hi\n");
    assert_result(&mut demo, "replace-3", "replace_file", REPLACE, "replaced");
    assert_eq!(fs::read(&path).unwrap(), b"hello from Smith\n");
    assert!(demo.step(FINAL).unwrap().is_none());
    assert!(demo.step(FINAL).is_err());
    assert!(demo
        .step(&native_call("create-4", "create_file", CREATE))
        .is_err());
    assert_eq!(fs::read(&path).unwrap(), b"hello from Smith\n");
    drop(demo);
    assert!(!path.parent().unwrap().exists());
}

#[test]
fn rejects_invalid_calls_before_creating_a_file() {
    let mut demo = Demo::new().unwrap();
    let valid = native_call("call-1", "create_file", CREATE);
    let multiple = valid.replace(r#""tool_calls":["#, r#""tool_calls":[{"id":"extra"},"#);
    for raw in [
        native_call("call-1", "read_file", READ),
        native_call("call-1", "replace_file", REPLACE),
        native_call("", "create_file", CREATE),
        native_call("bad id", "create_file", CREATE),
        native_call(&"a".repeat(129), "create_file", CREATE),
        native_call(
            "call-1",
            "create_file",
            &CREATE.replace(NAME, "../hello.txt"),
        ),
        native_call("call-1", "create_file", &CREATE.replace(NAME, "/hello.txt")),
        native_call(
            "call-1",
            "create_file",
            &CREATE.replace(NAME, "./hello.txt"),
        ),
        native_call("call-1", "create_file", &CREATE.replace(NAME, "other.txt")),
        native_call(
            "call-1",
            "create_file",
            r#"{"path":"hello.txt","path":"hello.txt"}"#,
        ),
        native_call(
            "call-1",
            "create_file",
            r#"{"path":"hello.txt","content":17}"#,
        ),
        native_call(
            "call-1",
            "create_file",
            &CREATE.replace("hi", &"x".repeat(8192)),
        ),
        native_call("call-1", "create_file", "{"),
        valid.replace(r#""type":"function""#, r#""type":"custom""#),
        valid.replace(r#""id":"call-1""#, r#""id":"call-1","id":"other""#),
        valid.replace(r#""role":"assistant""#, r#""role":"user""#),
        valid.replace(r#""content":null"#, r#""content":"mixed message""#),
        multiple,
        format!("{valid} trailing"),
        " ".repeat(super::LIMIT + 1),
        FINAL.to_owned(),
    ] {
        assert!(demo.step(&raw).is_err(), "accepted invalid response");
        assert!(!demo.directory.file().exists());
    }
    assert_result(&mut demo, "call-1", "create_file", CREATE, "created");
}

#[test]
fn rejects_replayed_ids_and_out_of_order_calls_without_changing_bytes() {
    let mut demo = Demo::new().unwrap();
    assert_result(&mut demo, "one", "create_file", CREATE, "created");
    assert!(demo
        .step(&native_call("two", "replace_file", REPLACE))
        .is_err());
    assert!(demo.step(&native_call("one", "read_file", READ)).is_err());
    assert_eq!(fs::read(demo.directory.file()).unwrap(), b"hi\n");
    assert_result(&mut demo, "two", "read_file", READ, "hi\n");
    for id in ["one", "two"] {
        assert!(demo
            .step(&native_call(id, "replace_file", REPLACE))
            .is_err());
    }
    assert!(demo.step(&native_call("three", "read_file", READ)).is_err());
    for rejected in [
        REPLACE.replace(NAME, "../hello.txt"),
        REPLACE.replace("hello from Smith", &"x".repeat(8192)),
    ] {
        assert!(demo
            .step(&native_call("three", "replace_file", &rejected))
            .is_err());
        assert_eq!(fs::read(demo.directory.file()).unwrap(), b"hi\n");
    }
    assert_result(&mut demo, "three", "replace_file", REPLACE, "replaced");
    for raw in [
        FINAL.replace("done", "done "),
        FINAL.replace("stop", "length"),
        FINAL.replace(r#""content":"done""#, r#""content":"done","tool_calls":[]"#),
        native_call("four", "read_file", READ),
    ] {
        assert!(
            demo.step(&raw).is_err(),
            "accepted an invalid finish: {raw}"
        );
    }
    assert!(demo.step(FINAL).unwrap().is_none());
    assert_eq!(
        fs::read(demo.directory.file()).unwrap(),
        b"hello from Smith\n"
    );
}

#[test]
fn rejects_symlinks_during_create_read_and_replace() {
    use std::os::unix::fs::symlink;

    let mut target = Demo::new().unwrap();
    assert_result(&mut target, "target", "create_file", CREATE, "created");
    let target_path = target.directory.file();

    let mut demo = Demo::new().unwrap();
    let path = demo.directory.file();
    symlink(&target_path, &path).unwrap();
    assert!(demo
        .step(&native_call("one", "create_file", CREATE))
        .is_err());
    fs::remove_file(&path).unwrap();
    assert_result(&mut demo, "one", "create_file", CREATE, "created");

    let parked = Directory::new().unwrap();
    let linked_path = parked.file();
    fs::rename(&path, &linked_path).unwrap();
    symlink(&linked_path, &path).unwrap();
    assert!(demo.step(&native_call("two", "read_file", READ)).is_err());
    fs::remove_file(&path).unwrap();
    fs::rename(&linked_path, &path).unwrap();
    assert_result(&mut demo, "two", "read_file", READ, "hi\n");

    fs::rename(&path, &linked_path).unwrap();
    symlink(&target_path, &path).unwrap();
    let result = demo.step(&native_call("three", "replace_file", REPLACE));
    let target_bytes = fs::read(&target_path).unwrap();
    let original_bytes = fs::read(&linked_path).unwrap();
    fs::remove_file(&path).unwrap();
    fs::rename(&linked_path, &path).unwrap();
    assert!(result.is_err());
    assert_eq!(target_bytes, b"hi\n");
    assert_eq!(original_bytes, b"hi\n");
}
