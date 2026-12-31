// SPDX-License-Identifier: Apache-2.0
//! Mock native tool responses for the fixed Smith file demo (GUI-239).
#![cfg(unix)]

use super::{choice, decode, field, quote, single, string, Value};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

const NAME: &str = "hello.txt";
const INITIAL: &str = "hi\n";
const UPDATED: &str = "hello from Smith\n";
const FINISH: &str = "done";

type DemoResult<T> = Result<T, Box<dyn std::error::Error>>;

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

    fn step(&mut self, raw: &str) -> DemoResult<Option<String>> {
        let value = decode(raw)?;
        let turn = choice(&value)?;
        let message = field(turn, "message")?;
        if !matches!(message.get("function_call"), None | Some(Value::Null)) {
            return Err("unexpected legacy function call".into());
        }

        let (tool, content, next) = match self.phase {
            Phase::Create => ("create_file", Some(INITIAL), Phase::Read),
            Phase::Read => ("read_file", None, Phase::Replace),
            Phase::Replace => ("replace_file", Some(UPDATED), Phase::Finish),
            Phase::Finish => {
                if string(turn, "finish_reason")? != "stop"
                    || !matches!(message.get("tool_calls"), None | Some(Value::Null))
                    || string(message, "content")? != FINISH
                {
                    return Err("expected the exact final answer".into());
                }
                self.phase = Phase::Done;
                return Ok(None);
            }
            Phase::Done => return Err("demo already finished".into()),
        };

        if string(turn, "finish_reason")? != "tool_calls"
            || !matches!(message.get("content"), None | Some(Value::Null))
        {
            return Err("expected a native tool call".into());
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
            return Err("invalid or repeated tool call ID".into());
        }
        let function = field(call, "function")?;
        if string(call, "type")? != "function" || string(function, "name")? != tool {
            return Err("unexpected tool for this phase".into());
        }
        let args = decode(string(function, "arguments")?)?;
        let expected_count = if content.is_some() { 2 } else { 1 };
        if args.as_obj().map(|items| items.len()) != Some(expected_count)
            || string(&args, "path")? != NAME
        {
            return Err("unexpected file arguments".into());
        }
        if let Some(expected) = content {
            if string(&args, "content")? != expected {
                return Err("unexpected file content".into());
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
                    .open(self.directory.file())?;
                file.write_all(INITIAL.as_bytes())?;
                self.file = Some(file);
                "created".to_owned()
            }
            Phase::Read => self.read_initial()?.1,
            Phase::Replace => {
                let (file, _) = self.read_initial()?;
                file.seek(SeekFrom::Start(0))?;
                file.set_len(0)?;
                file.write_all(UPDATED.as_bytes())?;
                "replaced".to_owned()
            }
            Phase::Finish | Phase::Done => unreachable!(),
        };

        self.ids.push(id.to_owned());
        self.phase = next;
        Ok(Some(format!(
            r#"{{"role":"tool","tool_call_id":{},"content":{}}}"#,
            quote(id),
            quote(&result)
        )))
    }

    fn read_initial(&mut self) -> DemoResult<(&mut File, String)> {
        let file = self.file.as_mut().ok_or("missing created file")?;
        let opened = file.metadata()?;
        let named = fs::symlink_metadata(self.directory.file())?;
        if !named.is_file()
            || named.dev() != opened.dev()
            || named.ino() != opened.ino()
            || opened.nlink() != 1
        {
            return Err("hello.txt is not the exclusively created file".into());
        }

        // All reads and writes use the descriptor obtained at creation.
        file.seek(SeekFrom::Start(0))?;
        let mut contents = String::new();
        file.take((INITIAL.len() + 1) as u64)
            .read_to_string(&mut contents)?;
        if contents != INITIAL {
            return Err("hello.txt does not contain the exact initial bytes".into());
        }
        Ok((file, contents))
    }
}

fn native_call(id: &str, name: &str, args: &str) -> String {
    format!(
        r#"{{"choices":[{{"finish_reason":"tool_calls","message":{{"role":"assistant","content":null,"tool_calls":[{{"id":{},"type":"function","function":{{"name":{},"arguments":{}}}}}]}}}}]}}"#,
        quote(id),
        quote(name),
        quote(args)
    )
}

const CREATE: &str = r#"{"path":"hello.txt","content":"hi\n"}"#;
const READ: &str = r#"{"path":"hello.txt"}"#;
const REPLACE: &str = r#"{"path":"hello.txt","content":"hello from Smith\n"}"#;
const FINAL: &str =
    r#"{"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":"done"}}]}"#;

fn assert_result(demo: &mut Demo, id: &str, tool: &str, args: &str, expected: &str) {
    let output = demo.step(&native_call(id, tool, args)).unwrap().unwrap();
    let result = decode(&output).unwrap();
    assert_eq!(string(&result, "role").unwrap(), "tool");
    assert_eq!(string(&result, "tool_call_id").unwrap(), id);
    assert_eq!(string(&result, "content").unwrap(), expected);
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
