//! What `ao` says of a command that is not installed (D08.10, the row `install`): the argv
//! that installs it and the one that tries it, as `ao which --json <name>` gives them.
//!
//! `ao` is asked when Enter is pressed on such a row, and by `query --json`; never while a
//! line is being typed. It answers from local files and installs nothing. The argv is run
//! as it was given, each element one argument: no text is split here, and no shell reads it.
use crate::index::{self, Index};
use std::path::Path;
use std::process::{Command, Stdio};

/// The answer to "how does this command get here?".
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The argv that installs it and, for a package of the system, the one that tries it.
    Install { install: Vec<String>, try_it: Option<Vec<String>> },
    /// It is there already, at this path: installed since the rows were read, or in a place
    /// they are not read from (the shims of a toolchain).
    There(String),
    /// Nothing installs it from here, and why, as a sentence.
    No(String),
}

/// Ask the `ao` of the login `PATH`.
pub fn ask(index: &Index, name: &str) -> Answer {
    let Some(ao) = index.which("ao") else { return Answer::No("ao is not installed: nothing can be installed from here".to_string()) };
    let out = Command::new(ao).args(["which", "--json", "--", name]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    match out {
        Ok(o) => read(name, &String::from_utf8_lossy(&o.stdout)),
        Err(e) => Answer::No(format!("cannot run {ao}: {e}")),
    }
}

/// The answer in the object `ao which --json` printed.
fn read(name: &str, json: &str) -> Answer {
    let Some(fields) = object(json) else { return Answer::No(format!("ao gave no answer about {name} that can be read")) };
    let text = |key: &str| fields.iter().find_map(|(k, v)| if let (true, Value::Text(t)) = (k == key, v) { Some(t.clone()) } else { None });
    // A program by its path and its arguments: anything else is not run.
    let argv = |key: &str| {
        fields.iter().find_map(|(k, v)| match v {
            Value::List(l) if k == key && l.len() > 1 && l[0].starts_with('/') => Some(l.clone()),
            _ => None,
        })
    };
    if let Some(install) = argv("install_argv") {
        return Answer::Install { install, try_it: argv("try_argv") };
    }
    match (text("path").filter(|p| p.starts_with('/')), text("no_install")) {
        (Some(path), _) => Answer::There(path),
        (_, Some(why)) => Answer::No(format!("not installed from here: {why}")),
        _ => Answer::No(format!("ao knows no way to install {name}")),
    }
}

/// The argv of `then` (a command as it was typed: its name, its arguments) once `ao` has
/// ended well: the program of that name in the rows as they are now, else where `ao` finds
/// it. `Err` is why it does not run.
pub fn installed(index: &Index, then: &[String], ask: &mut dyn FnMut(&str) -> Answer) -> Result<Vec<String>, String> {
    let (name, args) = then.split_first().ok_or("nothing to run")?;
    let path = match index.which(name) {
        Some(path) => path.to_string(),
        None => match ask(name) {
            Answer::There(path) if index::executable_file(Path::new(&path)) => path,
            _ => return Err(format!("ao is done, and there is still no command {name}: nothing was run")),
        },
    };
    Ok(std::iter::once(path).chain(args.iter().cloned()).collect())
}

#[derive(Debug, PartialEq)]
enum Value {
    Text(String),
    List(Vec<String>),
}

/// One JSON object whose values are strings and lists of strings, which is all that
/// `ao which --json` prints; `None` for anything else.
fn object(json: &str) -> Option<Vec<(String, Value)>> {
    let mut s = json.trim().strip_prefix('{')?.trim_start();
    let mut fields = vec![];
    loop {
        let (key, rest) = string(s)?;
        s = rest.trim_start().strip_prefix(':')?.trim_start();
        let value = if let Some(mut rest) = s.strip_prefix('[') {
            let mut list = vec![];
            loop {
                let (item, after) = string(rest.trim_start())?;
                list.push(item);
                let after = after.trim_start();
                if let Some(end) = after.strip_prefix(']') {
                    s = end;
                    break;
                }
                rest = after.strip_prefix(',')?;
            }
            Value::List(list)
        } else {
            let (text, after) = string(s)?;
            s = after;
            Value::Text(text)
        };
        fields.push((key, value));
        s = s.trim_start();
        match s.strip_prefix(',') {
            Some(rest) => s = rest.trim_start(),
            None => return (s == "}").then_some(fields),
        }
    }
}

/// The JSON string at the start of `s`, and what follows it.
fn string(s: &str) -> Option<(String, &str)> {
    let body = s.strip_prefix('"')?;
    let mut out: Vec<u16> = vec![];
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((String::from_utf16(&out).ok()?, &body[i + 1..])),
            '\\' => match chars.next()?.1 {
                'u' => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        unit = unit * 16 + chars.next()?.1.to_digit(16)?;
                    }
                    out.push(unit as u16);
                }
                c => out.push(match c {
                    '"' | '\\' | '/' => c as u16,
                    'n' => 10,
                    't' => 9,
                    'r' => 13,
                    'b' => 8,
                    'f' => 12,
                    _ => return None,
                }),
            },
            c if (c as u32) < 0x20 => return None,
            c => out.extend(c.encode_utf16(&mut [0; 2]).iter()),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(w: &[&str]) -> Vec<String> {
        w.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_answers_of_ao() {
        let package = r#"{"command":"htop","status":"known","route":"apk","target":"htop","install":"ao htop","install_argv":["/usr/bin/ao","add","--","htop"],"try_argv":["/usr/bin/ao","try","--","htop"],"description":"processes"}"#;
        assert_eq!(
            read("htop", &format!("{package}\n")),
            Answer::Install { install: words(&["/usr/bin/ao", "add", "--", "htop"]), try_it: Some(words(&["/usr/bin/ao", "try", "--", "htop"])) }
        );
        let route = r#"{"command":"node","install":"ao mise node@lts","install_argv":["/usr/bin/ao","mise","node@lts"]}"#;
        assert_eq!(read("node", route), Answer::Install { install: words(&["/usr/bin/ao", "mise", "node@lts"]), try_it: None });
        assert_eq!(read("x", r#"{"command":"x","status":"known","no_install":"it belongs in the sandbox"}"#), Answer::No("not installed from here: it belongs in the sandbox".to_string()));
        assert_eq!(read("x", r#"{"command":"x","status":"elsewhere","path":"/home/user/shims/x"}"#), Answer::There("/home/user/shims/x".to_string()));
        assert_eq!(read("x", r#"{"command":"x","status":"unknown"}"#), Answer::No("ao knows no way to install x".to_string()));
        // The text is never used in place of the argv, and an argv is a program by its path.
        for only in [r#"{"install":"ao x"}"#, r#"{"install":"ao x","install_argv":["ao","x"]}"#, r#"{"install_argv":["/usr/bin/ao"]}"#, r#"{"install_argv":"/usr/bin/ao x"}"#] {
            assert_eq!(read("x", only), Answer::No("ao knows no way to install x".to_string()), "{only}");
        }
        for broken in ["", "{}", "{", "[]", r#"{"a":1}"#, r#"{"a":"b"} x"#, r#"{"a":"b""#, r#"{"a":[]}"#, r#"{"a":["b",]}"#, "{\"a\":\"\x1b\"}", r#"{"a":"\u12"}"#] {
            assert_eq!(read("x", broken), Answer::No("ao gave no answer about x that can be read".to_string()), "{broken}");
        }
    }

    #[test]
    fn strings_are_decoded() {
        assert_eq!(object(r#" { "a\"\\\n\u00e9" : [ "x y" , "\ud83d\ude00é" ] , "b" : "" } "#), Some(vec![("a\"\\\né".to_string(), Value::List(words(&["x y", "\u{1f600}é"]))), ("b".to_string(), Value::Text(String::new()))]));
    }
}
