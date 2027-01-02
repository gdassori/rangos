//! A run as its run.json tells it. Every reader returns None for what is missing or of the
//! wrong type, so that no run can stop the site.

use crate::json::{self, Value};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub struct Run {
    /// The name of its directory under runs/, which is what every link uses.
    pub id: String,
    pub dir: PathBuf,
    pub data: Value,
    /// Why run.json could not be read; the run then has a page that says so.
    pub unreadable: Option<String>,
}

/// One line of the table of tests.
#[derive(Clone)]
pub struct Test {
    /// Its place in ci.tests, from 0.
    pub index: usize,
    pub cmd: String,
    pub passed: bool,
    pub seconds: Option<f64>,
    pub ok: Option<f64>,
    pub fail: Option<f64>,
}

/// One capture of showcase/index.json.
pub struct Capture {
    pub id: String,
    pub title: String,
    pub command: String,
    pub kind: String,
    /// The plain name of its file in showcase/.
    pub file: String,
    pub note: String,
    pub keys: Vec<String>,
    pub shows: bool,
    /// What the file holds; "" for a picture, or when it cannot be read.
    pub text: String,
}

/// One picture the graphical smoke test lists in run.json.
pub struct Shot<'a> {
    pub name: &'a str,
    pub caption: &'a str,
    pub is_view: bool,
}

/// A number a page can show: of a size that means something (so that sums of them stay
/// finite), and not a truth value or a string.
pub fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Num(s) => s.parse().ok().filter(|n: &f64| n.abs() < 1e15),
        _ => None,
    }
}

/// PNG_NAME_RE of site/add_run.py.
fn picture_name(name: &str) -> bool {
    let plain = |c: char| c.is_ascii_digit() || c.is_ascii_lowercase();
    name.strip_suffix(".png").is_some_and(|n| n.starts_with(plain) && n.chars().all(|c| plain(c) || c == '-'))
}

/// The value as words, whatever it is; "" for null, lists and objects.
pub fn words(v: Option<&Value>) -> String {
    match v {
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Num(n)) => n.clone(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// Parses what a Python script wrote. It writes a number that has no value as NaN, Infinity or
/// -Infinity, which is no JSON: outside a string each counts as null.
fn parse(text: &str) -> Result<Value, String> {
    let mut clean = String::with_capacity(text.len());
    // Every second piece is a string; a quote after a backslash does not end one.
    let (mut rest, mut in_string) = (text, false);
    while !rest.is_empty() {
        let end = if in_string {
            let mut escaped = false;
            let closes = |c: char| {
                let quote = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                quote
            };
            rest.find(closes).map_or(rest.len(), |at| at + 1)
        } else {
            rest.find('"').map_or(rest.len(), |at| at + 1)
        };
        let (piece, after) = rest.split_at(end);
        if in_string {
            clean.push_str(piece);
        } else {
            clean.push_str(&piece.replace("-Infinity", "null").replace("Infinity", "null").replace("NaN", "null"));
        }
        (rest, in_string) = (after, !in_string);
    }
    json::parse(&clean)
}

impl Run {
    pub fn new(id: &str, dir: PathBuf, text: &str) -> Run {
        let (data, unreadable) = match parse(text) {
            Ok(v @ Value::Obj(_)) => (v, None),
            Ok(_) => (Value::Null, Some("it is not a JSON object".into())),
            Err(e) => (Value::Null, Some(e)),
        };
        Run { id: id.into(), dir, data, unreadable }
    }

    pub fn dig(&self, path: &[&str]) -> Option<&Value> {
        path.iter().try_fold(&self.data, |v, key| v.get(key))
    }
    pub fn num(&self, path: &[&str]) -> Option<f64> {
        self.dig(path).and_then(number)
    }
    /// A string with something in it.
    pub fn text(&self, path: &[&str]) -> Option<&str> {
        self.dig(path).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
    }
    fn members(&self, path: &[&str]) -> &[(String, Value)] {
        self.dig(path).and_then(Value::as_obj).unwrap_or(&[])
    }

    /// Only a run that says so passed.
    pub fn passed(&self) -> bool {
        self.dig(&["pass"]) == Some(&Value::Bool(true))
    }
    pub fn branch(&self) -> Option<&str> {
        self.text(&["ci", "branch"])
    }

    /// The table of tests; empty when the run recorded none.
    pub fn tests(&self) -> Vec<Test> {
        let list = self.dig(&["ci", "tests"]).and_then(Value::as_arr).unwrap_or(&[]);
        let test = |(index, t): (usize, &Value)| {
            t.as_obj()?;
            let num = |key| t.get(key).and_then(number).filter(|n| *n >= 0.0);
            let cmd = words(t.get("cmd"));
            Some(Test {
                index,
                cmd: if cmd.is_empty() { "?".into() } else { cmd },
                passed: t.get("result").and_then(Value::as_str) == Some("pass"),
                seconds: num("seconds"),
                ok: num("ok"),
                fail: num("fail"),
            })
        };
        list.iter().enumerate().filter_map(test).collect()
    }

    /// (tests that passed, tests), or None when the run recorded none.
    pub fn test_counts(&self) -> Option<(usize, usize)> {
        let tests = self.tests();
        (!tests.is_empty()).then(|| (tests.iter().filter(|t| t.passed).count(), tests.len()))
    }

    /// The steps of the jobs, in the order they were recorded.
    pub fn steps(&self) -> Vec<(String, Option<f64>)> {
        let list = self.dig(&["ci", "steps_s"]).and_then(Value::as_arr).unwrap_or(&[]);
        let step = |s: &Value| match s.as_arr()? {
            [name, seconds] => Some((words(Some(name)), number(seconds).filter(|n| *n >= 0.0))),
            _ => None,
        };
        list.iter().filter_map(step).collect()
    }

    /// The numbers of an object of run.json, by name.
    pub fn numbers(&self, path: &[&str]) -> Vec<(&str, Option<f64>)> {
        let mut out: Vec<_> = self.members(path).iter().map(|(k, v)| (k.as_str(), number(v))).collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }

    /// The steps of the graphical smoke test: (name, it went well), by name.
    pub fn smoke_steps(&self) -> Vec<(&str, bool)> {
        let mut out: Vec<_> =
            self.members(&["steps"]).iter().map(|(k, v)| (k.as_str(), v.as_str() == Some("ok"))).collect();
        out.sort();
        out
    }

    /// The screenshots that were taken, by name. A name that site/add_run.py would not copy is
    /// no file of the run and would be a link to anywhere: it is left out.
    pub fn shots(&self) -> Vec<Shot<'_>> {
        let taken = |v: &Value| match v {
            Value::Null | Value::Bool(false) => false,
            Value::Obj(m) => !m.is_empty(),
            Value::Str(s) => !s.is_empty(),
            Value::Arr(a) => !a.is_empty(),
            v => number(v) != Some(0.0),
        };
        let mut out: Vec<_> = self
            .members(&["images"])
            .iter()
            .filter(|(name, v)| taken(v) && picture_name(name))
            .map(|(name, v)| Shot {
                name,
                caption: v.get("caption").and_then(Value::as_str).unwrap_or(""),
                is_view: v.get("view").and_then(Value::as_str).is_some_and(|s| !s.is_empty()),
            })
            .collect();
        out.sort_by_key(|s| s.name);
        out
    }

    /// The captures of the showcase and its vw_mode. One whose file is missing is kept
    /// without text, so that site/check.py reports it instead of it silently vanishing.
    pub fn showcase(&self) -> (Vec<Capture>, String) {
        let base = self.dir.join("showcase");
        let index = fs::read(base.join("index.json")).map(|b| String::from_utf8_lossy(&b).into_owned());
        let Some(index) = index.ok().and_then(|t| parse(&t).ok()) else {
            return (Vec::new(), String::new());
        };
        let listed = index.get("captures").and_then(Value::as_arr).unwrap_or(&[]);
        let capture = |c: &Value| {
            let id = words(c.get("id"));
            if id.is_empty() {
                return None;
            }
            let file = words(c.get("file")).rsplit('/').next().unwrap_or("").to_string();
            let kind = words(c.get("kind"));
            let text = if kind == "picture" || file.is_empty() {
                String::new()
            } else {
                fs::read(base.join(&file)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
            };
            let title = words(c.get("title"));
            Some(Capture {
                title: if title.is_empty() { id.clone() } else { title },
                id,
                command: words(c.get("command")),
                kind,
                file,
                note: c.get("note").and_then(Value::as_str).unwrap_or("").into(),
                keys: c.get("keys").and_then(Value::as_arr).unwrap_or(&[]).iter().map(|k| words(Some(k))).collect(),
                shows: c.get("shows").and_then(Value::as_str).is_some(),
                text,
            })
        };
        (listed.iter().filter_map(capture).collect(), words(index.get("vw_mode")))
    }
}

/// Every runs/<id>/ with a run.json, newest first. The ids are those of GitHub Actions, which
/// only grow; a name that is no number counts as the oldest.
pub fn load_all(root: &Path) -> io::Result<Vec<Run>> {
    let dir = root.join("runs");
    let mut runs = Vec::new();
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no such directory"));
    }
    if dir.is_dir() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path().join("run.json");
            if path.is_file() {
                let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
                runs.push(Run::new(&entry.file_name().to_string_lossy(), entry.path(), &text));
            }
        }
    }
    runs.sort_by(|a, b| a.id.cmp(&b.id));
    runs.sort_by_key(|r| std::cmp::Reverse(r.id.parse::<u64>().unwrap_or(0)));
    for run in &runs {
        if let Some(why) = &run.unreadable {
            eprintln!("ci-pages: run.json of run {} cannot be read: {why}", run.id);
        }
    }
    Ok(runs)
}
