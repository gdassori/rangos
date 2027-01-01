//! `rang shot`, `rang win`, `rang open` and `rang clip` (T08.5, D08.5): the desktop for a program
//! that cannot reach it, a coding agent for one. Each hands one request to `os-privd`, which has the
//! rules and asks the person (`deskd` is its half), and shows what comes back. Nothing is decided here.
//!
//! Where there is no desktop that is the answer, as D03.7 has it, and no error: `"available":false`
//! with a reason, and exit status 0.
use crate::json::{self, quote as js, Value};
use crate::{deskd, privcmd, privd};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SHOT: &str = "\
usage: rang shot [--json] [--reason <text>] [--to <file>|-] <what>
  --window [<id>]   one window, by its number in rang win list; without: the one in front
  --region          a part of the screen, which the person draws with the mouse
  --output          the whole screen
The picture is a PNG in ~/Pictures/Screenshots/agent, for 7 days, or in the file of --to.
--json: available, file, width, height, bytes
";
const WIN: &str = "\
usage: rang win list [--titles]           the windows; their titles only with --titles
       rang win act <id> close|focus      the same for each window: --json, --reason <text>
       rang win act <id> move <workspace>
       rang win act <id> resize <width> <height>
       rang win agent                     the window this runs in
       rang win agent attention|move <workspace>   marks it; moves it; never the focus
--json: available, and windows (list), window (agent), or done
";
const OPEN: &str = "\
usage: rang open [--json] [--reason <text>] <application>
Starts an application of the system by the name of its file in /usr/share/applications.
--json: available, done
";
const CLIP: &str = "\
usage: rang clip read [--json] [--reason <text>]    the text on the clipboard
       rang clip write [--json] [--reason <text>]   puts there what it reads on stdin
--json: available, and text (read) or bytes (write); 1 MiB of text at most
";
/// Below the usage of each.
const STATUS: &str = "Exit status: 0 done, or no desktop here; 1 failed; 2 usage error; 3 denied or no answer.\n";
/// How long a picture is kept that was not asked for by a name.
const KEPT: Duration = Duration::from_secs(7 * 86400);

pub const MAN: &str = "\
.SH THE DESKTOP FOR A PROGRAM THAT CANNOT REACH IT
.B rang shot
[\\-\\-window [\\fIid\\fR]|\\-\\-region|\\-\\-output] [\\-\\-to \\fIfile\\fR|\\-],
.B rang win
list [\\-\\-titles]|act \\fIid\\fR \\fIcommand\\fR|agent [\\fIcommand\\fR],
.B rang open
\\fIapplication\\fR,
.B rang clip
read|write
.PP
A coding agent gets neither the socket of the screen nor that of the window manager: who has them sees
every window and the clipboard, and types into them. These ask instead, by the way of \\fBrang priv\\fR,
and the person at the machine answers on console 12.
.PP
.nf
a picture                    asked each time; for a window, A says yes until it is closed
the list of the windows      asked; A says yes until the desktop session ends
rang win act, clip read      asked each time
rang win agent, open,        not asked; a notification says that the clipboard was written
  clip write
.fi
.PP
The picture and the text of the clipboard are taken before the question, so that what is handed out is
what was there then. They are in the memory of the daemon only, and dropped after a no, when nobody
answers, and when the program that asked is gone. \\fBD\\fR is a no for good to all requests of that kind:
\\fBrang priv rules\\fR shows it and \\fBrang priv forget\\fR takes it back. What a window is
called is what the program in it says; it is in quotes and cut after 100 characters. A window of an agent never takes the
focus by itself: what is typed at that moment would go to it.
.PP
The window that \\fBrang win agent\\fR is about is the one of the terminal it was started in. In tmux
there is none: a server that belongs to no window started it.
.PP
Nothing types or clicks for a program. Every request is a line in the system log (user.notice) and, with the
answer, in that of \\fBrang priv\\fR; the text of the clipboard is in neither. The rules are the lines of priv.policy (PRIV).
.PP
\\fB\\-\\-json\\fR prints one object. Without a desktop it is available, false, and reason, and the exit status is 0.
Otherwise available is true, and there are: for a picture file, width, height and bytes; for the list windows, each with id, app,
title (null when it was not asked for), workspace, focused, visible, floating, x, y, width and height; for
\\fBrang win agent\\fR window, the same; for a command and \\fBopen\\fR done; for the clipboard text or bytes. When it was
not done there is error.
.SH NET LOGIN
";

type Io<'a> = (&'a mut dyn Write, &'a mut dyn Write);

/// What was asked for: the words, and the flags that every one of these has.
#[derive(Default)]
struct Words<'a> {
    json: bool,
    reason: &'a str,
    to: Option<&'a str>,
    rest: Vec<&'a str>,
}

/// Splits the words; `None`: a flag without its value.
fn words(args: &[String]) -> Option<Words<'_>> {
    let mut w = Words::default();
    let mut args = args.iter().map(String::as_str);
    while let Some(a) = args.next() {
        match a {
            "--json" => w.json = true,
            "--reason" => w.reason = args.next()?,
            "--to" => w.to = Some(args.next()?),
            _ => w.rest.push(a),
        }
    }
    Some(w)
}

/// What to print of an answer: the fields of the object, and the words for a person.
type Shown = Result<(String, Vec<u8>), (u8, String)>;

/// Sends the request and shows what `show` makes of the answer.
fn ask(bin: &str, w: &Words, request: &[&str], data: Option<&[u8]>, (out, err): Io, show: &mut dyn FnMut(Vec<u8>) -> Shown) -> u8 {
    let parts: Vec<&str> = [request[0], w.reason].iter().chain(&request[1..]).copied().collect();
    let (mut got, mut told) = (Vec::new(), String::new());
    let code = if Path::new(privd::SOCKET).exists() {
        privcmd::talk(&parts, data, &mut |kind, bytes| match kind {
            privd::OUT => got.extend_from_slice(bytes),
            _ => {
                let said = String::from_utf8_lossy(bytes).into_owned();
                if said.starts_with(privd::ON_CONSOLE) {
                    let _ = writeln!(err, "{bin}: {said}");
                } else {
                    told = said;
                }
            }
        })
    } else {
        Ok(deskd::NO_DESKTOP).inspect(|_| told = format!("{} does not run here", privd::NAME))
    };
    let shown = match code {
        Ok(0) => show(got),
        Ok(code) => Err((code, told)),
        Err(e) => Err((1, e)),
    };
    let (code, line) = match shown {
        Ok((fields, text)) => {
            let _ = if w.json { writeln!(out, "{{\"available\":true,{fields}}}") } else { out.write_all(&text).and_then(|()| out.flush()) };
            return 0;
        }
        Err((deskd::NO_DESKTOP, why)) if w.json => (0, format!("{{\"available\":false,\"reason\":{}}}", js(&why))),
        Err((deskd::NO_DESKTOP, why)) => (0, format!("Not available: {why}.")),
        Err((code, why)) => {
            let _ = writeln!(err, "{bin}: {why}");
            if !w.json {
                return code;
            }
            (code, format!("{{\"available\":true,\"error\":{}}}", js(&why)))
        }
    };
    let _ = writeln!(out, "{line}");
    code
}

fn usage(help: &str, asked: bool, (out, err): Io) -> u8 {
    let _ = write!(if asked { out } else { err }, "{help}{STATUS}");
    if asked { 0 } else { 2 }
}

fn done(_: Vec<u8>) -> Shown {
    Ok(("\"done\":true".into(), Vec::new()))
}

pub fn run_shot(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let asked = args.first().is_some_and(|a| a == "--help");
    let Some(w) = words(args).filter(|w| !asked && !(w.json && w.to == Some("-"))) else {
        return usage(SHOT, asked, (out, err));
    };
    let request: Vec<&str> = match w.rest.as_slice() {
        ["--window"] => vec!["shot-window"],
        ["--window", id] => vec!["shot-window", id],
        ["--region"] => vec!["shot-region"],
        ["--output"] => vec!["shot-output"],
        _ => return usage(SHOT, false, (out, err)),
    };
    let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute());
    let dir = home.map(|h| h.join("Pictures/Screenshots/agent"));
    if let Some(dir) = &dir {
        tidy(dir, SystemTime::now());
    }
    ask("rang shot", &w, &request, None, (out, err), &mut |png| {
        let (width, height) = deskd::size(&png).ok_or((1, "the answer is no picture".to_string()))?;
        if w.to == Some("-") {
            return Ok((String::new(), png));
        }
        let file = save(&png, w.to.map(Path::new), dir.as_deref()).map_err(|e| (1, format!("the picture cannot be written: {e}")))?;
        let file = file.display().to_string();
        Ok((format!("\"file\":{},\"width\":{width},\"height\":{height},\"bytes\":{}", js(&file), png.len()), format!("{file}\n").into_bytes()))
    })
}

/// Writes the picture where it was asked for, or under a new name of ours. Only its owner reads it.
fn save(png: &[u8], to: Option<&Path>, dir: Option<&Path>) -> std::io::Result<PathBuf> {
    let mut open = std::fs::OpenOptions::new();
    open.write(true).mode(0o600);
    if let Some(to) = to {
        open.create(true).truncate(true).open(to)?.write_all(png)?;
        return Ok(to.into());
    }
    let dir = dir.ok_or_else(|| std::io::Error::other("HOME is not set"))?;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let file = dir.join(format!("shot-{now}.png"));
    open.create_new(true).open(&file)?.write_all(png)?;
    Ok(file)
}

/// Removes the pictures that `save` has named and that are older than `KEPT`; nothing else.
fn tidy(dir: &Path, now: SystemTime) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().into_string().unwrap_or_default();
        let ours = name.strip_prefix("shot-").and_then(|n| n.strip_suffix(".png")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEPT));
        if ours && old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

pub fn run_win(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let asked = args.first().is_some_and(|a| a == "--help");
    let Some(w) = words(args).filter(|w| !asked && w.to.is_none()) else {
        return usage(WIN, asked, (out, err));
    };
    let (request, show): (Vec<&str>, fn(Vec<u8>) -> Shown) = match w.rest.as_slice() {
        ["list"] => (vec!["win-list"], list),
        ["list", "--titles"] => (vec!["win-list", "titles"], list),
        ["act", id, command @ ..] if !command.is_empty() => ([&["win-act", id], command].concat(), done),
        ["agent"] => (vec!["win-agent"], own),
        ["agent", command @ ..] => ([&["win-agent"], command].concat(), done),
        _ => return usage(WIN, false, (out, err)),
    };
    ask("rang win", &w, &request, None, (out, err), &mut { show })
}

/// The windows, one line for each; what a program chose is in quotes there where it is more than a word.
fn table(windows: &[Value]) -> Vec<u8> {
    let of = |w: &Value, key: &str| match w.get(key) {
        Some(Value::Num(n)) => n.clone(),
        Some(Value::Str(s)) => privd::quote(s),
        _ => String::new(),
    };
    let mark = |w: &Value| if w.get("focused") == Some(&Value::Bool(true)) { "*" } else { " " };
    windows.iter().map(|w| format!("{}{:<5} {:<4} {:<24} {}", mark(w), of(w, "id"), of(w, "workspace"), of(w, "app"), of(w, "title")).trim_end().to_string() + "\n").collect::<String>().into_bytes()
}

fn read(json: Vec<u8>) -> Result<(String, Value), (u8, String)> {
    let text = String::from_utf8_lossy(&json).into_owned();
    let value = json::parse(&text).map_err(|e| (1, format!("the answer is not understood: {e}")))?;
    Ok((text, value))
}
fn list(got: Vec<u8>) -> Shown {
    let (text, value) = read(got)?;
    Ok((format!("\"windows\":{text}"), table(value.as_arr().unwrap_or_default())))
}
fn own(got: Vec<u8>) -> Shown {
    let (text, value) = read(got)?;
    Ok((format!("\"window\":{text}"), table(&[value])))
}

pub fn run_open(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let asked = args.first().is_some_and(|a| a == "--help");
    match words(args) {
        Some(w) if !asked && w.to.is_none() && w.rest.len() == 1 && !w.rest[0].starts_with('-') => ask("rang open", &w, &["open", w.rest[0]], None, (out, err), &mut done),
        _ => usage(OPEN, asked, (out, err)),
    }
}

pub fn run_clip(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let asked = args.first().is_some_and(|a| a == "--help");
    let Some(w) = words(args).filter(|w| !asked && w.to.is_none()) else {
        return usage(CLIP, asked, (out, err));
    };
    match w.rest.as_slice() {
        ["read"] => ask("rang clip", &w, &["clip-read"], None, (out, err), &mut |text| Ok((format!("\"text\":{}", js(&String::from_utf8_lossy(&text))), text))),
        ["write"] => {
            let mut text = Vec::new();
            let read = std::io::stdin().take(deskd::CLIP as u64 + 1).read_to_end(&mut text);
            if read.is_err() || text.len() > deskd::CLIP {
                let _ = writeln!(err, "rang clip: stdin cannot be read, or has more than 1 MiB");
                return 1;
            }
            ask("rang clip", &w, &["clip-write"], Some(&text), (out, err), &mut |_| Ok((format!("\"bytes\":{}", text.len()), Vec::new())))
        }
        _ => usage(CLIP, false, (out, err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Run = fn(&[String], &mut dyn Write, &mut dyn Write) -> u8;

    fn told(run: Run, args: &str) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        let code = run(&args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn a_line_that_is_not_one_of_the_usage_asks_for_nothing() {
        for (run, name, lines) in [
            (run_shot as Run, "shot", &["", "--json", "--window 1 2", "--region --output", "--to", "--output --json --to -", "all"][..]),
            (run_win, "win", &["", "act", "act 3", "agents", "list --all", "list --to x"]),
            (run_open, "open", &["", "a b", "--bogus"]),
            (run_clip, "clip", &["", "write text", "paste", "read --reason"]),
        ] {
            for line in lines {
                let (code, out, err) = told(run, line);
                assert!(code == 2 && out.is_empty() && err.starts_with(&format!("usage: rang {name} ")), "{name} {line}: {code} {out}{err}");
            }
            let (code, help, _) = told(run, "--help");
            assert!(code == 0 && help.ends_with(STATUS) && help.lines().all(|l| l.len() <= 100), "{help}");
        }
    }

    // The machine that builds this has no broker, as an image without a desktop has no desktop.
    #[test]
    fn without_a_desktop_that_is_the_answer() {
        if Path::new(privd::SOCKET).exists() {
            return;
        }
        for (run, line) in [(run_shot as Run, "--window 3"), (run_shot, "--output"), (run_win, "list"), (run_win, "act 3 close"), (run_win, "agent"), (run_open, "foot"), (run_clip, "read")] {
            assert_eq!(told(run, &format!("{line} --json")), (0, "{\"available\":false,\"reason\":\"os-privd does not run here\"}\n".into(), String::new()));
            assert_eq!(told(run, line), (0, "Not available: os-privd does not run here.\n".into(), String::new()));
        }
    }

    #[test]
    fn the_list_shows_nothing_a_terminal_would_obey() {
        let (fields, text) = list(b"[{\"id\":7,\"app\":\"foot\",\"title\":\"a\\u001b[2J b\",\"workspace\":\"1\",\"focused\":true},{\"id\":12,\"app\":\"x\",\"title\":null,\"workspace\":\"\",\"focused\":false}]".to_vec()).unwrap();
        assert!(fields.starts_with("\"windows\":[{\"id\":7,"));
        assert_eq!(String::from_utf8(text).unwrap(), "*7     1    foot                     \"a\\u{1b}[2J b\"\n 12    \"\"   x\n");
    }

    #[test]
    fn only_our_own_old_pictures_go() {
        let dir = std::env::temp_dir().join(format!("desk-{}/a/b", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let new = save(b"png", None, Some(&dir)).unwrap();
        for name in ["shot-1.png", "shot-x.png", "holiday.png", "shot-.png"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&new).unwrap().permissions().mode() & 0o777, 0o600);
        let left = || {
            let mut n: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            n.sort();
            n
        };
        tidy(&dir, SystemTime::now() + KEPT - Duration::from_secs(60));
        assert_eq!(left().len(), 5);
        tidy(&dir, SystemTime::now() + KEPT + Duration::from_secs(60));
        assert_eq!(left(), ["holiday.png", "shot-.png", "shot-x.png"]);
        std::fs::remove_dir_all(dir.parent().unwrap().parent().unwrap()).unwrap();
    }
}
