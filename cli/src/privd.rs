//! `os-privd` (T06.2, D06.8): the root daemon behind `rang priv`. A program of the account may
//! ask for a root action here; the person at the machine is asked on console 12 (`privtty`), and
//! only then is it done.
//!
//! Whoever connects is taken for hostile: it has the uid of the account, and nothing more is known
//! of it. What it could try here, and where that ends:
//! - send what is no request, too much of it, or nothing at all: `receive`, `Request`, `serve`;
//! - hide what it asks for in unusual characters, or ask for one thing and mean another: `quote`,
//!   and `plan`, which makes what is run and what is shown from the same list of words;
//! - have a program or a file run that it changes after the answer: `only_roots`;
//! - ask until the person gives in, or hold others up: `Queue`;
//! - make a rule that lets more through than was answered: `Rule`, `may_be_allowed`, `Act::once`,
//!   and `certain`, which looks at every request anew, whatever a rule says;
//! - get at a secret of the vault, or at its key, without that question: `vaultd`;
//! - see or change what is on the desktop, or its clipboard, in the same way: `deskd`;
//! - go away, or be somebody else, when the answer comes: `peer`, `account`, `Client::there`;
//! - have an act nobody can find later: `Log`, and no act without its line on the disk.
//!
//! The order is fixed, and every step refuses or goes on: who it is, what it asks, its turn, what
//! would be run, what the rules say, the question, the line in the log, the act, how it ended.
//! What is run has a fixed environment, `/` as its directory and no input; no shell is involved.
use crate::{agent::json_string, cnf, deskd, mise, pkg, privtty, sha256, sub, vaultd, vaultwifi, vendor};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{c_int, c_void};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{chown, FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const NAME: &str = "os-privd";
pub const SOCKET: &str = "/run/os/priv.sock";
const PROMPT: &str = "/usr/libexec/os/os-priv-prompt";
const PRIV_RUN: &str = "/usr/libexec/os/priv-run";
const PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";
/// The longest request, and the longest reason in it.
const MESSAGE: usize = 4096;
const REASON: usize = 300;
/// The most seconds a question stands.
const TIMEOUT: u64 = 120;
/// A rule of the list that lets something through is gone when it was not used for so many days.
const UNUSED: u64 = 180;
/// The verbs of D06.8 that are not built, and the task that brings each, where there is one.
/// `pkg-upgrade`: an update is for the person to start (`rang update apply`; T11.17).
const NOT_BUILT: &[(&str, &str)] = &[("pkg-upgrade", ""), ("rollback", "T05.12"), ("net", ""), ("mount", ""), ("repo-trust", ""), ("key-use", "T11.14")];
/// The groups whose members may type into any console or draw over it.
const NOT_IN: &[&str] = &["input", "tty", "video"];

// --- words, and how they are written ---------------------------------------------------------

/// `word` as the question, the rules and the log write it: as it is when it is plain, else in
/// quotes, with every character that is not printable ASCII as `\u{...}`. One word, one writing.
pub fn quote(word: &str) -> String {
    if !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b)) {
        return word.to_string();
    }
    let mut s = String::from("\"");
    for c in word.chars() {
        match c {
            '"' | '\\' => s.extend(['\\', c]),
            ' '..='~' => s.push(c),
            c => s += &format!("\\u{{{:x}}}", c as u32),
        }
    }
    s + "\""
}

pub fn quoted(words: &[String]) -> String {
    words.iter().map(|w| quote(w)).collect::<Vec<_>>().join(" ")
}

/// Reads a line of `quote`d words: each word, and whether it stood there without quotes.
pub fn split(line: &str) -> Result<Vec<(String, bool)>, String> {
    let mut words = Vec::new();
    let mut c = line.chars().peekable();
    while let Some(first) = c.next() {
        let mut word = String::new();
        match first {
            '#' => break,
            first if first.is_whitespace() => continue,
            '"' => loop {
                match c.next().ok_or("a quote is not closed")? {
                    '"' => break,
                    '\\' => match c.next() {
                        Some(e @ ('"' | '\\')) => word.push(e),
                        Some('u') => {
                            let hex: String = c.by_ref().skip_while(|c| *c == '{').take_while(|c| *c != '}').collect();
                            word.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or("not a character")?);
                        }
                        _ => return Err("a backslash before something else than \" \\ u".into()),
                    },
                    plain => word.push(plain),
                }
            },
            first => {
                word.push(first);
                while let Some(more) = c.next_if(|c| !c.is_whitespace()) {
                    word.push(more);
                }
            }
        }
        words.push((word, first != '"'));
    }
    Ok(words)
}

// --- the message of the asker ----------------------------------------------------------------

/// One message: its length in four bytes, then its parts, each ended by a NUL.
pub fn send(to: &mut dyn Write, parts: &[&str]) -> io::Result<()> {
    let body: String = parts.iter().flat_map(|p| [*p, "\0"]).collect();
    to.write_all(&[&(body.len() as u32).to_be_bytes(), body.as_bytes()].concat())
}

pub fn receive(from: &mut dyn Read) -> Result<Vec<String>, String> {
    // The daemon's own question to `privtty` is longer than a request, never this long.
    let body = String::from_utf8(bytes(from, 8 * MESSAGE)?).map_err(|_| "the message is not UTF-8")?;
    Ok(body.strip_suffix('\0').ok_or("the message is cut off")?.split('\0').map(str::to_string).collect())
}

/// What is told when a question is put.
pub const ON_CONSOLE: &str = "waiting for the person at the machine: the question is on console 12";

/// How many bytes can come after a request; `None`: nothing comes.
fn most_data(verb: &str) -> Option<usize> {
    if verb.starts_with("vault-") { Some(vaultd::ENTRY) } else { (verb == "clip-write").then_some(deskd::CLIP) }
}

/// Bytes, after their length; for a request with `most_data` they follow the message.
fn bytes(from: &mut dyn Read, most: usize) -> Result<Vec<u8>, String> {
    let mut len = [0u8; 4];
    from.read_exact(&mut len).map_err(|e| e.to_string())?;
    let len = u32::from_be_bytes(len) as usize;
    if len > most {
        return Err("the message has no length that can be".into());
    }
    let mut body = vec![0; len];
    from.read_exact(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub verb: String,
    pub reason: String,
    pub args: Vec<String>,
    /// An entry of the vault, a copy of its key, or a text for the clipboard.
    data: Vec<u8>,
}

impl Request {
    pub fn parse(parts: Vec<String>) -> Result<Request, String> {
        let long = parts.iter().map(|p| p.len() + 1).sum::<usize>() > MESSAGE;
        let mut parts = parts.into_iter();
        let (Some(verb), Some(reason)) = (parts.next(), parts.next()) else { return Err("the message is not a request".into()) };
        if long || reason.chars().count() > REASON {
            return Err(format!("too long: a request has at most {MESSAGE} bytes, its reason {REASON} characters"));
        }
        Ok(Request { verb, reason, args: parts.collect(), data: Vec::new() })
    }
}

// --- the rules -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Say {
    Allow,
    Ask,
    Deny,
}

const SAYS: &[(&str, Say)] = &[("allow", Say::Allow), ("ask", Say::Ask), ("deny", Say::Deny)];

/// `allow|ask|deny <verb> <words>`. A bare `*` as the last word is any words, or none.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub say: Say,
    words: Vec<String>,
    any: bool,
}

impl Rule {
    fn of(mut words: Vec<(String, bool)>) -> Result<Rule, String> {
        let say = SAYS.iter().find(|s| words.first().is_some_and(|w| w.0 == s.0)).ok_or("a rule starts with allow, ask or deny")?.1;
        words.remove(0);
        let any = words.last().is_some_and(|w| w.0 == "*" && w.1);
        if any {
            words.pop();
        }
        if words.iter().any(|w| w.1 && w.0.contains('*')) {
            return Err("a * stands for all the rest, as the last word; in quotes it is itself".into());
        }
        let words: Vec<String> = words.into_iter().map(|w| w.0).collect();
        let verb = words.first().map_or("", String::as_str);
        if !(verb.is_empty() && any || vaultd::VERBS.contains(&verb) || deskd::VERBS.contains(&verb) || ["pkg-add", "pkg-del", "service", "exec", "etc-commit", "forget"].contains(&verb) || NOT_BUILT.iter().any(|n| n.0 == verb)) {
            return Err(format!("{} is no verb", quote(verb)));
        }
        if say == Say::Allow && (!may_be_allowed(verb) || any && verb == "exec") {
            return Err(format!("{} cannot be let through without a question{}", if any && verb.is_empty() { "everything" } else { verb }, if verb == "exec" { " by a pattern" } else { "" }));
        }
        Ok(Rule { say, words, any })
    }

    fn exact(say: Say, verb: &str, args: &[String]) -> Rule {
        Rule { say, words: std::iter::once(verb.to_string()).chain(args.iter().cloned()).collect(), any: false }
    }

    fn fits(&self, verb: &str, args: &[String]) -> bool {
        let mut asked = std::iter::once(verb).chain(args.iter().map(String::as_str));
        self.words.iter().all(|w| asked.next() == Some(w)) && (self.any || asked.next().is_none())
    }
}

impl std::fmt::Display for Rule {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let say = SAYS.iter().find(|s| s.1 == self.say).map_or("", |s| s.0);
        write!(f, "{say} {}{}", quoted(&self.words), if self.any { " *" } else { "" })
    }
}

/// Compiled in, whatever a file says: only these can pass without a question.
fn may_be_allowed(verb: &str) -> bool {
    matches!(verb, "pkg-add" | "pkg-del" | "service" | "exec") || deskd::FREE.contains(&verb)
}

#[derive(Debug, PartialEq)]
pub struct Policy {
    pub rules: Vec<Rule>,
    pub timeout: u64,
}

impl Policy {
    /// `priv.policy`: rules, and `timeout <seconds>`. A line that is neither makes the whole file
    /// unusable: a `deny` that was mistyped must not turn into a question.
    pub fn parse(text: &str) -> Result<Policy, String> {
        let mut policy = Policy { rules: Vec::new(), timeout: TIMEOUT };
        for (n, line) in text.lines().enumerate() {
            let at = |e: String| format!("line {}: {e}", n + 1);
            let words = split(line).map_err(at)?;
            match words.first() {
                None => {}
                Some((w, _)) if w == "timeout" => {
                    let seconds = words.get(1).and_then(|w| w.0.parse().ok()).filter(|s| (1..=TIMEOUT).contains(s) && words.len() == 2);
                    policy.timeout = seconds.ok_or_else(|| at(format!("timeout takes a number of seconds, 1 to {TIMEOUT}")))?;
                }
                _ => policy.rules.push(Rule::of(words).map_err(at)?),
            }
        }
        Ok(policy)
    }
}

/// A rule the person made by an answer: `<id> <day it was made> <day of its last use> <rule>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub id: u64,
    pub made: u64,
    pub used: u64,
    pub rule: Rule,
}

pub fn parse_list(text: &str) -> Result<Vec<Kept>, String> {
    text.lines().enumerate().map(|(n, line)| {
        let mut words = split(line).map_err(|e| format!("line {}: {e}", n + 1))?;
        let numbers: Vec<u64> = words.iter().take(3).filter_map(|w| w.0.parse().ok()).collect();
        let [id, made, used] = numbers[..] else { return Err(format!("line {}: no numbers", n + 1)) };
        Rule::of(words.split_off(3)).map(|rule| Kept { id, made, used, rule }).map_err(|e| format!("line {}: {e}", n + 1))
    }).collect()
}

pub fn write_list(list: &[Kept]) -> String {
    list.iter().map(|k| format!("{} {} {} {}\n", k.id, k.made, k.used, k.rule)).collect()
}

/// What happens to a request, and the rule that says so (none: the default, to ask). `deny`
/// anywhere comes first, then the person's own answers, then the policy from its first line.
pub fn decide<'a>(policy: &'a Policy, list: &'a [Kept], act: &Act, today: u64) -> (Say, Option<&'a Rule>, Option<u64>) {
    let fits = |r: &&Rule| r.fits(&act.verb, &act.args);
    if let Some(rule) = policy.rules.iter().chain(list.iter().map(|k| &k.rule)).filter(fits).find(|r| r.say == Say::Deny) {
        return (Say::Deny, Some(rule), None);
    }
    if act.once.is_some() {
        return (Say::Ask, None, None);
    }
    if let Some(k) = list.iter().find(|k| k.rule.say == Say::Allow && k.used + UNUSED >= today && fits(&&k.rule)) {
        return (Say::Allow, Some(&k.rule), Some(k.id));
    }
    policy.rules.iter().find(fits).map_or((Say::Ask, None, None), |r| (r.say, Some(r), None))
}

// --- whose turn it is ------------------------------------------------------------------------

/// Requests that wait, one asking included.
const WAITING: usize = 4;
/// Requests of one account in a minute, whatever becomes of them.
const A_MINUTE: usize = 20;

#[derive(Default)]
struct Account {
    asked: VecDeque<Instant>,
    /// Refusals since the last approval, until when nothing is asked, and who had the last one.
    refused: u32,
    until: Option<Instant>,
    by: String,
}

#[derive(Default)]
pub struct Queue {
    waiting: VecDeque<u64>,
    last: u64,
    accounts: HashMap<u32, Account>,
}

impl Queue {
    /// A place at the end, or why there is none.
    pub fn enter(&mut self, uid: u32, now: Instant) -> Result<u64, String> {
        let a = self.accounts.entry(uid).or_default();
        if let Some(left) = a.until.and_then(|u| u.checked_duration_since(now)) {
            return Err(format!("this account waits {} s more before anything is asked for it again ({} refused in a row, the last asked by {})", left.as_secs() + 1, a.refused, a.by));
        }
        a.asked.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if a.asked.len() >= A_MINUTE {
            return Err(format!("more than {A_MINUTE} requests in a minute"));
        }
        if self.waiting.len() >= WAITING {
            return Err(format!("{WAITING} requests wait already"));
        }
        a.asked.push_back(now);
        self.last += 1;
        self.waiting.push_back(self.last);
        Ok(self.last)
    }

    pub fn first(&self, place: u64) -> bool {
        self.waiting.front() == Some(&place)
    }

    pub fn leave(&mut self, place: u64) {
        self.waiting.retain(|p| *p != place);
    }

    /// After a no the account waits: 5 s, twice as long each time, 10 minutes at most.
    pub fn refused(&mut self, uid: u32, now: Instant, by: &str) {
        let a = self.accounts.entry(uid).or_default();
        a.refused += 1;
        a.until = Some(now + Duration::from_secs((5u64 << (a.refused - 1).min(7)).min(600)));
        a.by = by.to_string();
    }

    pub fn approved(&mut self, uid: u32) {
        let a = self.accounts.entry(uid).or_default();
        (a.refused, a.until) = (0, None);
    }
}

// --- the log ---------------------------------------------------------------------------------

const NO_LINE: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Text in the log: a JSON string of ASCII alone.
fn js(s: &str) -> String {
    let mut units = [0; 2];
    json_string(s).chars().map(|c| match c {
        ' '..='~' => c.to_string(),
        c => c.encode_utf16(&mut units).iter().map(|u| format!("\\u{u:04x}")).collect(),
    }).collect()
}

/// `/var/log/priv.log`: one JSON object a line, each with the SHA-256 of the line before. `head`
/// has how many lines there are, the hash of the last one, and below that the line that is being
/// written, if one is. So lines missing at the end are noticed, and a line that a power cut or a
/// full disk stopped is known in every byte: it is finished later, and no other is ever adopted.
pub struct Log {
    pub file: PathBuf,
    pub head: PathBuf,
}

impl Log {
    /// The number of lines, the hash of the last, the line being written.
    fn read_head(&self) -> (usize, String, String) {
        let text = std::fs::read_to_string(&self.head).unwrap_or_default();
        let (head, line) = text.split_once('\n').unwrap_or_default();
        head.split_once(' ').and_then(|(n, h)| Some((n.parse().ok()?, h.into(), line.trim_end().into()))).unwrap_or((0, NO_LINE.into(), String::new()))
    }

    fn write_head(&self, n: usize, hash: &str, line: &str) -> io::Result<()> {
        replace(&self.head, &format!("{n} {hash}\n{line}\n"))
    }

    /// Writes what is not yet there of `line`, the one after the first `n`, then the head that has
    /// it, with the line to write after it. Anything else that stands there is left as it is, the
    /// file can only grow: `audit` finds it, now and later.
    fn finish(&self, n: usize, line: &str, next: &str) -> io::Result<()> {
        let mut f = OpenOptions::new().read(true).append(true).create(true).mode(0o600).open(&self.file)?;
        let (mut text, line_end) = (Vec::new(), format!("{line}\n"));
        f.read_to_end(&mut text)?;
        let there: usize = text.split_inclusive(|b| *b == b'\n').take(n).map(<[u8]>::len).sum();
        match line_end.as_bytes().strip_prefix(&text[there..]) {
            Some(rest) if text[..there].last().is_none_or(|b| *b == b'\n') => f.write_all(rest)?,
            _ => f.write_all(format!("{}{line_end}", if text.ends_with(b"\n") { "" } else { "\n" }).as_bytes())?,
        }
        f.sync_data()?;
        self.write_head(n + 1, &sha256::hex(line.as_bytes()), next)
    }

    fn line(prev: &str, fields: &str) -> String {
        let secs = now();
        format!("{{\"prev\":\"{prev}\",\"ts\":\"{}T{:02}:{:02}:{:02}Z\",{fields}}}", cnf::date(secs), secs / 3600 % 24, secs / 60 % 60, secs % 60)
    }

    /// Appends one line (`fields`: what follows `prev` and the time) and returns its hash. It is on
    /// the disk when this returns.
    pub fn add(&self, fields: &str) -> io::Result<String> {
        self.mend()?;
        let (n, prev, _) = self.read_head();
        let line = Self::line(&prev, fields);
        self.write_head(n, &prev, &line)?;
        self.finish(n, &line, "")?;
        Ok(sha256::hex(line.as_bytes()))
    }

    /// After an `add` that did not come to its end: finishes its line, and says so in another one.
    /// Nothing was done on such a line: `add` had not returned.
    pub fn mend(&self) -> io::Result<()> {
        let (n, _, line) = self.read_head();
        if line.is_empty() {
            return Ok(());
        }
        let of = sha256::hex(line.as_bytes());
        let said = Self::line(&of, &format!("\"event\":\"mended\",\"of\":\"{of}\""));
        self.finish(n, &line, &said)?;
        self.finish(n + 1, &said, "")
    }

    /// How many lines the log has, or the first thing that is wrong with it.
    pub fn audit(&self) -> Result<usize, String> {
        self.mend().map_err(|e| format!("its last line is not finished, and cannot be: {e}"))?;
        let text = match std::fs::read(&self.file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.to_string()),
            text => text.unwrap_or_default(),
        };
        let (n, head, _) = self.read_head();
        let mut prev = NO_LINE.to_string();
        let mut lines = 0;
        for line in text.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            lines += 1;
            if !line.starts_with(format!("{{\"prev\":\"{prev}\",").as_bytes()) {
                return Err(format!("line {lines} does not follow the line before it: that one was changed, or lines between them are missing"));
            }
            prev = sha256::hex(line);
        }
        match lines {
            l if l < n => Err(format!("{} line(s) are missing at the end", n - l)),
            l if l > n => Err(format!("{} line(s) at the end are not from {NAME}", l - n)),
            _ if prev != head => Err(format!("line {lines}, the last one, was changed")),
            _ => Ok(lines),
        }
    }
}

/// A new file in the place of `path`, 0600, on the disk when this returns.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let new = path.with_extension("new");
    let _ = std::fs::remove_file(&new);
    let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(text.as_bytes())?;
    f.sync_data()?;
    std::fs::rename(new, path)?;
    path.parent().map_or(Ok(()), |dir| File::open(dir)?.sync_all())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

// --- what would be run -----------------------------------------------------------------------

/// A request that can be asked about: exactly what is run, and what to tell the person of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Act {
    pub verb: String,
    pub args: Vec<String>,
    /// The program and its arguments; none for `forget`, which the daemon does itself.
    pub run: Vec<String>,
    pub effect: Vec<String>,
    /// Why the answer cannot be for always, if it cannot.
    pub once: Option<String>,
    /// A passphrase that the question shows after the yes, to be typed back; empty: it reads one.
    pub pass: Option<String>,
    /// What came with a request of the vault, for an entry decrypted; for one of the desktop, what
    /// is handed out after a yes, or the text for the clipboard.
    pub data: Vec<u8>,
    /// The files that a `vault-wifi-load` is about, and what was in them.
    pub wifi: vaultwifi::Plan,
    pub desk: deskd::Plan,
}

/// A program of the system with the environment every act gets, and nothing of the asker's.
pub fn tool(program: &str) -> Command {
    let mut c = Command::new(program_path(program).unwrap_or_else(|| program.into()));
    c.env_clear().envs([("PATH", PATH), ("HOME", "/root"), ("USER", "root"), ("LOGNAME", "root"), ("SHELL", "/bin/sh"), ("LANG", "C.UTF-8"), ("TERM", "dumb")]);
    c.current_dir("/").stdin(Stdio::null());
    c
}

pub fn program_path(name: &str) -> Option<String> {
    PATH.split(':').map(|dir| format!("{dir}/{name}")).find(|p| Path::new(p).is_file())
}

/// Whether only root can change what `path` leads to: every directory and every link on the way,
/// and what stands at its end, is root's and nobody else's to write. `None`: there is nothing.
pub fn only_roots(path: &Path) -> Option<bool> {
    let mut left: VecDeque<PathBuf> = path.components().map(|c| PathBuf::from(c.as_os_str())).collect();
    let mut at = PathBuf::from("/");
    let mut links = 0;
    while let Some(part) = left.pop_front() {
        match part.components().next()? {
            Component::RootDir => at = PathBuf::from("/"),
            Component::ParentDir => drop(at.pop()),
            _ => at.push(&part),
        }
        let m = std::fs::symlink_metadata(&at).ok()?;
        if m.uid() != 0 || !m.is_symlink() && m.mode() & 0o022 != 0 {
            return Some(false);
        }
        if m.is_symlink() {
            links += 1;
            let to = std::fs::read_link(&at).ok().filter(|_| links < 40)?;
            at.pop();
            for c in to.components().rev() {
                left.push_front(PathBuf::from(c.as_os_str()));
            }
        }
    }
    Some(true)
}

/// Whether nothing `word` can lead a program to is the account's to change, seen from `/`, where
/// it runs. Only a plain word can be certain: what a shell, or who undoes a `%2F`, makes of another
/// is not for this to know. The word and each piece of it is a file that is root's alone, or it is
/// no path and names nothing in `/`. A directory never is: what is in it may be the account's.
fn certain(word: &str) -> bool {
    let at = |p: &str| only_roots(&Path::new("/").join(p));
    let sound = |p: &str| at(p) == Some(true) && Path::new("/").join(p).is_file();
    let fine = |p: &str| p.is_empty() || sound(p) || !p.contains('/') && at(p).is_none();
    quote(word) == word && !word.contains('%')
        && (sound(word) || at(word).is_none())
        // `-xhome`: the value of a short option can begin at any place in it.
        && word.split([':', '=', ',', '@', '+']).all(|p| fine(p) && (!p.starts_with('-') || p.starts_with("--") || (1..p.len()).all(|n| fine(&p[n..]))))
}

/// What is found in `word` that the account can change. A hint for the person, never a proof.
fn changeable(word: &str) -> Vec<&str> {
    let pieces = word.split(|c: char| c.is_ascii() && !c.is_ascii_alphanumeric() && !"_./-".contains(c));
    let mut found: Vec<&str> = std::iter::once(word).chain(pieces.flat_map(|p| [p, &p[p.find('/').unwrap_or(0)..]])).collect();
    found.retain(|p| only_roots(&Path::new("/").join(p)) == Some(false));
    found.dedup();
    found
}

/// Turns a request into what is run for it, or says why it cannot be: the exit status and a line.
fn plan(r: &Request, list: &[Kept], uid: u32, pid: i32) -> Result<Act, (u8, String)> {
    let usage = |s: &str| Err((2, format!("usage: rang priv {} {s}", r.verb)));
    let no = |s: String| Err((1, s));
    let ao = |word: &str| -> Vec<String> { [pkg::HELPER, word, "--"].iter().map(|s| s.to_string()).chain(r.args.iter().cloned()).collect() };
    let mut act = Act { verb: r.verb.clone(), args: r.args.clone(), run: Vec::new(), effect: Vec::new(), once: (!may_be_allowed(&r.verb)).then(|| format!("{} is asked each time", r.verb)), pass: None, data: r.data.clone(), wifi: vaultwifi::Plan::default(), desk: deskd::Plan::default() };
    match r.verb.as_str() {
        "pkg-add" | "pkg-del" => {
            let add = r.verb == "pkg-add";
            if r.args.is_empty() || !r.args.iter().all(|a| pkg::valid_name(a)) {
                return usage("<package>...");
            }
            if add && mise::word(&r.args, false) == mise::Word::NotAPackage {
                return no("mise is no package here: `ao mise` installs it for the account, without root".into());
            }
            if let Some(p) = pkg::first_protected(&r.args).filter(|_| !add) {
                return no(format!("{p} is protected: the system needs it"));
            }
            act.run = ao(if add { "add" } else { "rm" });
            let vendors = if add { vendor::of_packages(&r.args) } else { Vec::new() };
            act.once = (!vendors.is_empty()).then(|| "the system will trust one more signing key".into());
            act.effect = match vendors.as_slice() {
                [] => simulate(add, &r.args).map_err(|e| (1, e))?,
                vendors => vendors.iter().map(|v| format!("{} comes from {}, whose signing key ({}, sha256 {}) the system will trust", v.package, v.repository, v.key_name, v.key_sha256())).collect(),
            };
        }
        "service" => {
            let [word, name] = r.args.as_slice() else { return usage("start|stop|restart <service>") };
            if !["start", "stop", "restart"].contains(&word.as_str()) {
                return usage("start|stop|restart <service>");
            }
            let plain = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !name.starts_with(['.', '-']);
            if !plain || only_roots(&Path::new("/etc/init.d").join(name)) != Some(true) {
                return no(format!("there is no service {}", quote(name)));
            }
            if name == NAME {
                return no(format!("{NAME} is who would do it: use doas rc-service {NAME} {word}"));
            }
            act.run = vec![program_path("rc-service").unwrap_or_default(), name.clone(), word.clone()];
            act.effect = vec![format!("the service {name} is asked to {word}")];
        }
        "etc-commit" => {
            let [message] = r.args.as_slice() else { return usage("<message>") };
            if message.trim().is_empty() || message.chars().any(char::is_control) {
                return usage("<message>, one line");
            }
            act.run = ao("etc-commit");
            let paths = pkg::to_commit().map_err(|e| (1, e))?;
            act.effect = vec![format!("a commit of what differs in /etc from the last one: {}", some(&paths))];
        }
        "exec" => {
            let Some(program) = r.args.first() else { return usage("-- <program> [<argument>...]") };
            let path = if program.contains('/') { Some(program.clone()) } else { program_path(program) };
            let path = path.filter(|p| p.starts_with('/') && Path::new(p).is_file()).ok_or_else(|| (1, format!("there is no program {}: give its whole path", quote(program))))?;
            if only_roots(Path::new(&path)) != Some(true) {
                return no(format!("{} can be changed by somebody else than root: what is approved might not be what is run", quote(&path)));
            }
            act.args[0] = path;
            act.run = act.args.clone();
            act.effect = vec!["whatever this program does with these arguments, as root".into()];
            for found in act.args[1..].iter().flat_map(|w| changeable(w)) {
                act.effect.push(format!("CAREFUL: {} can still be changed by who asks, after your answer; there may be more", quote(found)));
            }
            // A yes for always would be one to whatever is there then.
            act.once = act.args[1..].iter().find(|w| !certain(w)).map(|w| format!("{} may lead to something the account can change, named above or not", quote(w)));
        }
        "forget" => {
            let kept = r.args.first().and_then(|a| a.parse().ok()).and_then(|id: u64| list.iter().find(|k| k.id == id));
            let Some(kept) = kept.filter(|_| r.args.len() == 1) else { return no("there is no such rule: rang priv rules lists them".into()) };
            act.effect = vec![format!("this rule is gone, and the request it is about is asked again: {}", kept.rule)];
        }
        verb if vaultd::VERBS.contains(&verb) => vaultd::plan(Path::new("/"), &mut act)?,
        verb if deskd::VERBS.contains(&verb) => deskd::plan(&mut act, uid, pid)?,
        verb => {
            return no(match NOT_BUILT.iter().find(|n| n.0 == verb) {
                Some((_, "")) => format!("{verb} is not built yet"),
                Some((_, task)) => format!("{verb} is not built yet ({task})"),
                None => return Err((2, format!("no such verb: {}; rang priv --help lists them", quote(verb)))),
            })
        }
    }
    Ok(act)
}

/// The first of `names`, and how many more there are.
fn some(names: &[String]) -> String {
    let more = if names.len() > 12 { format!(" and {} more", names.len() - 12) } else { String::new() };
    format!("{}{more}", quoted(&names[..names.len().min(12)]))
}

/// What apk says it would do, asked as an account that may change nothing.
fn simulate(add: bool, names: &[String]) -> Result<Vec<String>, String> {
    let nobody = vendor::nobody_in(&std::fs::read_to_string("/etc/passwd").unwrap_or_default()).ok_or("there is no account nobody to ask apk as")?;
    let mut c = tool("apk");
    c.args(["--no-cache", if add { "add" } else { "del" }, "--simulate"]).args(names).uid(nobody.0).gid(nobody.1).stderr(Stdio::null());
    let Some((true, out)) = sub::capture(&mut c, 1 << 16, Duration::from_secs(60)) else {
        return Err(format!("apk cannot {} {}: no network, or no such package", if add { "install" } else { "remove" }, quoted(names)));
    };
    let steps: Vec<String> = String::from_utf8_lossy(&out).lines().filter(|l| l.starts_with('(')).filter_map(|l| Some(l.split_once(") ")?.1.to_string())).collect();
    Ok(vec![if steps.is_empty() { "no package is installed or removed".into() } else { format!("{} step(s): {}", steps.len(), some(&steps)) }])
}

// --- who asks --------------------------------------------------------------------------------

/// uid and pid of the other end when it connected, from the kernel.
pub fn peer(conn: &UnixStream) -> Option<(u32, i32)> {
    extern "C" {
        fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32) -> c_int;
    }
    let (mut cred, mut len) = ([0i32; 3], 12u32); // struct ucred: pid, uid, gid
    // SAFETY: SO_PEERCRED (17) of SOL_SOCKET (1) writes the 12 bytes it is given room for.
    let got = unsafe { getsockopt(conn.as_raw_fd(), 1, 17, cred.as_mut_ptr().cast(), &mut len) };
    (got == 0 && len == 12).then_some((cred[1] as u32, cred[0]))
}

/// The name of the account, if it may ask: in `wheel`, and in no group that has the console.
fn account(uid: u32, passwd: &str, group: &str) -> Result<String, String> {
    let fields = |l: &str| l.split(':').map(str::to_string).collect::<Vec<_>>();
    let of = passwd.lines().map(fields).find(|f| f.len() > 3 && f[2] == uid.to_string()).ok_or("there is no account with this uid")?;
    let is_in = |g: &str| group.lines().map(fields).any(|f| f.len() > 3 && f[0] == g && (f[2] == of[3] || f[3].split(',').any(|m| m == of[0])));
    if uid == 0 || !is_in("wheel") {
        return Err("only an account of the group wheel can ask".into());
    }
    match NOT_IN.iter().find(|g| is_in(g)) {
        Some(g) => Err(format!("the account is in the group {g}: its programs could draw over the question or type into it")),
        None => Ok(of[0].clone()),
    }
}

/// The process that started `pid`, or that has it now; 0 when there is none.
pub fn parent(pid: i32) -> i32 {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    pkg::stat_field(&stat, 4).and_then(|p| p.parse().ok()).unwrap_or(0)
}

/// The program that asks and those that started it, from /proc: the file each runs, and its pid.
/// The names a program can give itself are not used.
pub fn chain(pid: i32) -> String {
    let mut found = Vec::new();
    let mut at = pid;
    while at > 0 && found.len() < 8 {
        let exe = std::fs::read_link(format!("/proc/{at}/exe")).map_or("?".to_string(), |p| quote(&p.to_string_lossy()));
        found.push(format!("{exe} ({at})"));
        at = parent(at);
    }
    found.join(" < ")
}

// --- the daemon ------------------------------------------------------------------------------

/// The kinds of what goes back to the client: a byte, a length, the bytes.
pub const TOLD: u8 = b'm';
pub const OUT: u8 = b'o';
pub const ERR: u8 = b'e';
pub const EXIT: u8 = b'x';
/// It runs now: the exit status that comes is that of the program. Without this it was not run.
pub const RUNS: u8 = b'r';
/// The exit status of what was refused (D03.14).
pub const DENIED: u8 = 3;

struct Daemon {
    policy: PathBuf,
    dir: PathBuf,
    log: Log,
    /// Held for the list and the log together.
    files: Mutex<()>,
    queue: Mutex<Queue>,
    /// What was answered for a session of the desktop: the account, and what `deskd` calls it. In
    /// memory only: this daemon, started anew, asks again.
    session: Mutex<HashSet<(u32, String)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connection, until a moment: one message has its time as a whole. A limit for each read would
/// let who sends a byte now and then hold one of the few places for hours.
pub struct Until<'a>(pub &'a UnixStream, pub Instant);

impl Until<'_> {
    fn left(&self) -> io::Result<Option<Duration>> {
        self.1.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).map(Some).ok_or_else(|| io::ErrorKind::TimedOut.into())
    }
}
impl Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.set_read_timeout(self.left()?)?;
        self.0.read(buf)
    }
}
impl Write for Until<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.set_write_timeout(self.left()?)?;
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What was decided on a request: what the log says of it, the hash of the text that was shown,
/// and the rule that is to be made of the answer.
#[derive(Default)]
struct Verdict {
    yes: bool,
    decision: String,
    prompt: String,
    rule: Option<Rule>,
    /// It is a yes for the session of the desktop.
    session: bool,
    /// The passphrase that was typed, where one is.
    typed: String,
}

struct Client(UnixStream);

impl Client {
    fn until(&self) -> Until<'_> {
        Until(&self.0, Instant::now() + Duration::from_secs(5))
    }
    fn tell(&mut self, kind: u8, bytes: &[u8]) -> bool {
        let told = self.until().write_all(&[&[kind], &(bytes.len() as u32).to_be_bytes()[..], bytes].concat()).is_ok();
        if !told {
            // Never a word after one that is missing: without RUNS an exit status is a refusal.
            let _ = self.0.shutdown(std::net::Shutdown::Both);
        }
        told
    }
    /// It has said all it may say: anything but silence is the end of it.
    fn there(&mut self) -> bool {
        let _ = self.0.set_nonblocking(true);
        let got = self.0.read(&mut [0]);
        let _ = self.0.set_nonblocking(false);
        matches!(got, Err(e) if e.kind() == io::ErrorKind::WouldBlock)
    }
}

impl Daemon {
    fn list(&self) -> Result<Vec<Kept>, String> {
        match std::fs::read_to_string(self.dir.join("allow.list")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            text => text.map_err(|e| e.to_string()).and_then(|t| parse_list(&t)).map_err(|e| format!("the list of rules cannot be used: {e}")),
        }
    }

    /// Changes the list under the lock.
    fn change(&self, how: impl FnOnce(&mut Vec<Kept>)) -> Result<(), String> {
        let _files = lock(&self.files);
        let mut list = self.list()?;
        list.retain(|k| k.rule.say == Say::Deny || k.used + UNUSED >= now() / 86400);
        how(&mut list);
        replace(&self.dir.join("allow.list"), &write_list(&list)).map_err(|e| format!("the list of rules cannot be written: {e}"))
    }

    fn write(&self, fields: &str) -> Result<String, String> {
        let _files = lock(&self.files);
        let hash = self.log.add(fields).map_err(|e| format!("the log cannot be written: {e}"))?;
        // The same in the system log: a second place that knows the line.
        let _ = tool("logger").args(["-t", NAME, "-p", "authpriv.notice", "--"]).arg(format!("{hash} {fields}")).status();
        Ok(hash)
    }

    /// The line of a request, then the rule its answer asks for, if it does, and what became of
    /// that: there is no rule whose line is not on the disk.
    fn record(&self, line: &str, rule: Option<Rule>) -> (Result<String, String>, Result<(), String>) {
        let written = self.write(line);
        let Some(rule) = rule else { return (written, Ok(())) };
        let kept = written.clone().and_then(|hash| {
            let words = js(&rule.to_string());
            let kept = self.change(|list| {
                let (id, day) = (list.iter().map(|k| k.id).max().unwrap_or(0) + 1, now() / 86400);
                list.push(Kept { id, made: day, used: day, rule });
            });
            let said = kept.as_ref().map_or_else(|e| e.as_str(), |()| "yes");
            let _ = self.write(&format!("\"event\":\"rule\",\"of\":\"{hash}\",\"rule\":{words},\"kept\":{}", js(said)));
            kept
        });
        (written, kept)
    }

    /// The question on console 12, for a request that no rule answers.
    fn ask(&self, who: &str, by: &str, r: &Request, act: &Act, timeout: u64, client: &mut Client) -> Result<Verdict, String> {
        let always = Rule::exact(Say::Allow, &act.verb, &act.args);
        // The number of a window is another window's the next time: this no is one to all of them.
        let desk = deskd::VERBS.contains(&act.verb.as_str());
        let never = if desk { Rule { any: true, ..Rule::exact(Say::Deny, &act.verb, &[]) } } else { Rule::exact(Say::Deny, &act.verb, &act.args) };
        let runs = if act.run.is_empty() { NAME.to_string() } else { quoted(&act.run) };
        let (root, runs) = if desk { ("", String::new()) } else { (", as root", format!("It runs:  {runs}\n")) };
        let mut text = format!("A program of the account {who} asks for this{root}:\n\n  {} {}\n\n{runs}Effect:   {}\n", act.verb, quoted(&act.args), act.effect.join("\n          "));
        text += &format!("Asked by: {by}\n          (from the kernel; a program can hide who started it)\n");
        if !r.reason.is_empty() {
            text += &format!("It says, and nobody has checked it:\n  | {}\n", quote(&r.reason));
        }
        text += "\n  a  yes, this once\n";
        text += &match &act.once {
            None => format!("  A  yes, and from now on without a question:  {always}\n"),
            Some(_) if !act.desk.until.is_empty() => format!("  A  yes, and without a question {}\n", act.desk.until),
            Some(why) => format!("     (no yes for always: {why})\n"),
        };
        text += &format!("  d  no (Escape too, and no answer in {timeout} s)\n  D  no, and never ask again:  {never}\n");
        let prompt = sha256::hex(text.as_bytes());

        let words = std::fs::read_to_string(self.dir.join("words")).unwrap_or_default();
        let mut child = tool(PROMPT).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| format!("refused: {PROMPT}: {e}"))?;
        let mut from = child.stdout.take().ok_or("refused: the question has no way to answer")?;
        let mut hold = child.stdin.take();
        let sent = hold.as_mut().is_some_and(|to| send(to, &[who, &timeout.to_string(), words.trim(), if act.once.is_none() || !act.desk.until.is_empty() { "yes" } else { "no" }, &text, act.pass.as_ref().map_or("", |p| if p.is_empty() { privtty::READ } else { p })]).is_ok());
        let end = Instant::now() + Duration::from_secs(timeout + 20 + if act.pass.is_some() { privtty::WRITING } else { 0 });
        let mut gone = false;
        let mut kill = None;
        while !privtty::ready(&from, Duration::from_millis(100)) {
            gone = gone || !client.there();
            if gone || !sent || Instant::now() > end {
                // It sees the end of its stdin and answers, once a password is checked.
                hold = None;
                if Instant::now() > *kill.get_or_insert(Instant::now() + Duration::from_secs(10)) {
                    let _ = child.kill();
                }
            }
        }
        drop(hold);
        let answer = receive(&mut from).unwrap_or_default().concat();
        // It has answered, or it is dead. It may keep the console for a while (`privtty::over`): that
        // is not waited for here, and the next question waits for the console (`request`).
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = child.wait();
            privtty::release();
        });
        // Only the answer goes on to the log: what was typed is on a line of its own.
        let (answer, typed) = answer.split_once('\n').unwrap_or((&answer, ""));
        let said = |yes, decision: &str, rule| Ok(Verdict { yes, decision: decision.into(), prompt, rule, session: false, typed: typed.trim_end().into() });
        match answer {
            _ if gone || !client.there() => Err("refused: who asked is gone".into()),
            "once" => said(true, "approved", None),
            "always" if act.once.is_none() => said(true, "approved, the answer was: always", Some(always)),
            "always" if !act.desk.until.is_empty() => said(true, "approved, the answer was: for the session", None).map(|v| Verdict { session: true, ..v }),
            "never" => said(false, "denied, the answer was: never", Some(never)),
            "timeout" => Err(format!("no answer in {timeout} s")),
            "" => Err("refused: the question ended without an answer".into()),
            other => Err(other.into()),
        }
    }

    fn policy(&self) -> Result<Policy, String> {
        let policy = std::fs::read_to_string(&self.policy).map_err(|e| e.to_string()).and_then(|t| Policy::parse(&t));
        policy.map_err(|e| format!("refused: {}: {e}", self.policy.display()))
    }

    /// The rule that denies a request of the desktop: looked for before `plan` takes a picture.
    fn denied(&self, r: &Request, list: &[Kept]) -> Result<(), String> {
        let bare = Act { verb: r.verb.clone(), args: r.args.clone(), ..Act::default() };
        match decide(&self.policy()?, list, &bare, now() / 86400) {
            (Say::Deny, Some(rule), _) if deskd::VERBS.contains(&r.verb.as_str()) => Err(format!("denied by a rule: {rule}")),
            _ => Ok(()),
        }
    }

    /// What the rules or the person say; an error is a no as well.
    fn verdict(&self, uid: u32, who: &str, by: &str, r: &Request, act: &Act, list: &[Kept], client: &mut Client) -> Result<Verdict, String> {
        let policy = self.policy()?;
        match decide(&policy, list, act, now() / 86400) {
            (Say::Deny, Some(rule), _) => Err(format!("denied by a rule: {rule}")),
            (Say::Allow, Some(rule), id) => {
                self.change(|list| list.iter_mut().filter(|k| Some(k.id) == id).for_each(|k| k.used = now() / 86400))?;
                Ok(Verdict { yes: true, decision: format!("allowed by a rule: {rule}"), ..Verdict::default() })
            }
            _ if act.desk.keys.iter().any(|k| lock(&self.session).contains(&(uid, k.clone()))) => Ok(Verdict { yes: true, decision: "allowed for this session".into(), ..Verdict::default() }),
            _ => {
                client.tell(TOLD, ON_CONSOLE.as_bytes());
                self.ask(who, by, r, act, policy.timeout, client)
            }
        }
    }

    /// One request, from its turn to its end. Returns the exit status and what to say.
    fn request(&self, uid: u32, pid: i32, who: &str, by: &str, r: &Request, client: &mut Client) -> (u8, String) {
        let place = match lock(&self.queue).enter(uid, Instant::now()) {
            Ok(place) => place,
            Err(why) => return (DENIED, format!("refused: {why}")),
        };
        while !(lock(&self.queue).first(place) && privtty::free()) {
            if !client.there() {
                lock(&self.queue).leave(place);
                return (DENIED, String::new());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let planned = self.list().map_err(|e| (DENIED, e)).and_then(|list| {
            self.denied(r, &list).map_err(|e| (DENIED, e))?;
            Ok((plan(r, &list, uid, pid)?, list))
        });
        let (verdict, act, mut code) = match planned {
            Ok((act, list)) => (self.verdict(uid, who, by, r, &act, &list, client), Some(act), DENIED),
            Err((code, why)) => (Err(why), None, code),
        };
        let Verdict { yes, decision, prompt, rule, session, typed } = verdict.unwrap_or_else(|why| Verdict { decision: why, ..Verdict::default() });
        let args: Vec<String> = act.as_ref().map_or(&r.args, |a| &a.args).iter().map(|a| js(a)).collect();
        let (written, kept) = self.record(&format!("\"event\":\"request\",\"uid\":{uid},\"by\":{},\"verb\":{},\"argv\":[{}],\"reason\":{},\"decision\":{},\"prompt\":\"{prompt}\"", js(by), js(&r.verb), args.join(","), js(&r.reason), js(&decision)), rule);
        if let Err(e) = kept {
            client.tell(TOLD, format!("the answer is not kept as a rule, this will be asked again: {e}").as_bytes());
        }
        {
            let mut queue = lock(&self.queue);
            queue.leave(place);
            match act {
                Some(_) if yes => queue.approved(uid),
                Some(_) => queue.refused(uid, Instant::now(), by),
                // A no at the desktop, where a part of the screen is drawn.
                None if code == DENIED => queue.refused(uid, Instant::now(), by),
                None => {}
            }
        }
        if !yes {
            return (code, decision);
        }
        let hash = match written {
            Ok(hash) => hash,
            Err(why) => return (DENIED, format!("refused: {why}")),
        };
        if let Some(mut act) = act {
            if act.pass.as_ref().is_some_and(String::is_empty) {
                act.pass = Some(typed);
            }
            if session {
                lock(&self.session).extend(act.desk.keys.first().map(|k| (uid, k.clone())));
            }
            code = self.act(&act, client).unwrap_or_else(|e| {
                client.tell(TOLD, format!("it could not be started: {e}").as_bytes());
                1
            });
            if code == 0 && prompt.is_empty() && !act.desk.notice.is_empty() {
                deskd::notify(uid, act.desk.notice);
            }
        }
        let _ = self.write(&format!("\"event\":\"end\",\"of\":\"{hash}\",\"exit\":{code}"));
        (code, String::new())
    }

    /// Runs it to its end, whatever becomes of the client or of this daemon: its output goes to
    /// files that have no name any more, not to a pipe that could be full or closed.
    fn act(&self, act: &Act, client: &mut Client) -> Result<u8, String> {
        if act.verb == "forget" {
            return self.change(|list| list.retain(|k| Some(k.id.to_string()) != act.args.first().cloned())).map(|()| 0);
        }
        if vaultd::VERBS.contains(&act.verb.as_str()) {
            // From here to the socket: a secret is in no file on the way.
            return Ok(match vaultd::act(Path::new("/"), act) {
                Ok(bytes) => u8::from(!client.tell(OUT, &bytes)),
                Err(e) => {
                    client.tell(TOLD, e.as_bytes());
                    1
                }
            });
        }
        if deskd::VERBS.contains(&act.verb.as_str()) {
            if let Err(e) = deskd::act(act) {
                client.tell(TOLD, e.as_bytes());
                return Ok(1);
            }
            return Ok(u8::from(act.verb != "clip-write" && !client.tell(OUT, &act.data)));
        }
        let text = |e: io::Error| e.to_string();
        let mut outputs = Vec::new();
        let files = lock(&self.files); // two acts at once use the same two names, for a moment
        for kind in [OUT, ERR] {
            let path = self.dir.join(format!("output.{}", char::from(kind)));
            let _ = std::fs::remove_file(&path);
            let f = OpenOptions::new().read(true).append(true).create_new(true).mode(0o600).open(&path).map_err(text)?;
            std::fs::remove_file(&path).map_err(text)?;
            outputs.push((kind, f, 0u64));
        }
        drop(files);
        let to = |n: usize| outputs[n].1.try_clone().map(|f: File| Stdio::from(f)).map_err(text);
        let mut child = tool(PRIV_RUN).arg("--").args(&act.run).stdout(to(0)?).stderr(to(1)?).spawn().map_err(text)?;
        let mut listening = client.tell(RUNS, b"");
        loop {
            let ended = child.try_wait().map_err(text)?;
            let mut buf = [0u8; 8192];
            for (kind, f, at) in &mut outputs {
                while let Ok(n @ 1..) = f.read_at(&mut buf, *at) {
                    *at += n as u64;
                    listening = listening && client.tell(*kind, &buf[..n]);
                }
            }
            if let Some(status) = ended {
                return Ok(status.code().unwrap_or(128 + status.signal().unwrap_or(0)) as u8);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `rules` and `audit`: only read, by every account that may connect, and by root.
    fn look(&self, verb: &str) -> (u8, String) {
        if verb == "audit" {
            let _files = lock(&self.files);
            return match self.log.audit() {
                Ok(n) => (0, format!("{n} line(s), each one follows the one before\n")),
                Err(e) => (1, format!("{}: {e}\n", self.log.file.display())),
            };
        }
        let list = match self.list() {
            Ok(list) => list,
            Err(e) => return (1, format!("{e}\n")),
        };
        let mut s: String = list.iter().map(|k| format!("{:<4} {}   (made {}, used {})\n", k.id, k.rule, cnf::date(k.made * 86400), cnf::date(k.used * 86400))).collect();
        for (uid, a) in &lock(&self.queue).accounts {
            if let Some(left) = a.until.and_then(|u| u.checked_duration_since(Instant::now())) {
                s += &format!("uid {uid}: nothing is asked for {} s more; {} refused in a row, the last asked by {}\n", left.as_secs() + 1, a.refused, a.by);
            }
        }
        (0, s)
    }

    /// The end of `vault-init`, which was asked about: who has the bytes of the copy sends them
    /// back, and the key becomes the key of this machine. With no bytes, `rang vault` asks whether
    /// there is a key.
    fn keep(&self, uid: u32, by: &str, copy: &[u8]) -> (u8, String) {
        let root = Path::new("/");
        let done = vaultd::settle(root).and_then(|_| vaultd::waiting(root, copy)).and_then(|key| {
            self.write(&format!("\"event\":\"vault-keep\",\"uid\":{uid},\"by\":{}", js(by)))?;
            vaultd::keep(root, &key)
        });
        done.map_or_else(|e| (1, e), |()| (0, String::new()))
    }

    /// The Wi-Fi networks for the vault: encrypted, so nothing is asked. It is in the log.
    fn wifi(&self, uid: u32, by: &str, only: &[String], client: &mut Client) -> (u8, String) {
        let done = vaultd::wifi(Path::new("/"), only.first().map(String::as_str)).and_then(|(entries, names, said)| {
            self.write(&format!("\"event\":\"{}\",\"uid\":{uid},\"by\":{},\"entries\":[{}]", vaultd::WIFI_SAVE, js(by), names.iter().map(|n| js(n)).collect::<Vec<_>>().join(",")))?;
            client.tell(OUT, &entries);
            Ok((u8::from(!said.is_empty()), said.join("\n")))
        });
        done.unwrap_or_else(|e| (1, e))
    }

    fn serve(&self, conn: UnixStream) {
        let Some((uid, pid)) = peer(&conn) else { return };
        let by = chain(pid);
        let mut client = Client(conn);
        let mut from = client.until();
        let request = receive(&mut from).and_then(Request::parse).and_then(|mut r| {
            if let Some(most) = most_data(&r.verb) {
                r.data = bytes(&mut from, most).map_err(|_| "this is for rang vault or rang clip to ask, with what goes with it")?;
            }
            if deskd::VERBS.contains(&r.verb.as_str()) {
                // Each call, whatever becomes of it; never what is on the clipboard.
                let line = format!("desktop: uid {uid} asks {} {}; {} bytes with it; by {by}", quote(&r.verb), quoted(&r.args), r.data.len());
                let _ = tool("logger").args(["-t", NAME, "-p", "user.notice", "--", &line]).status();
            }
            Ok(r)
        });
        let (code, said) = match request {
            Err(e) => (2, format!("refused: {e}")),
            Ok(r) if matches!(r.verb.as_str(), "rules" | "audit") && r.args.is_empty() => {
                let (code, text) = self.look(&r.verb);
                client.tell(OUT, text.as_bytes());
                (code, String::new())
            }
            Ok(r) => {
                let file = |f| std::fs::read_to_string(f).unwrap_or_default();
                match account(uid, &file("/etc/passwd"), &file("/etc/group")) {
                    Ok(_) if r.verb == vaultd::KEEP => self.keep(uid, &by, &r.data),
                    Ok(_) if r.verb == vaultd::WIFI_SAVE => self.wifi(uid, &by, &r.args, &mut client),
                    Ok(who) => self.request(uid, pid, &who, &by, &r, &mut client),
                    Err(e) => (DENIED, format!("refused: {e}")),
                }
            }
        };
        if !said.is_empty() {
            client.tell(TOLD, said.as_bytes());
        }
        client.tell(EXIT, &[code]);
    }
}

/// Three words of this machine, made once. Every question shows them and only root can read them:
/// what a program draws to look like a question does not have them.
fn words(dir: &Path) -> io::Result<String> {
    const WORDS: &str = "amber anchor apple arrow basil beach birch bread brick cabin candle canyon cedar chalk cherry cloud clover comet copper coral cotton daisy delta desert ember falcon feather fern flint forest garnet ginger glacier hazel honey island ivory jacket kettle ladder lantern lemon maple marble meadow mint moss needle ocean olive orchard paper pebble pepper pine plum quartz raven river saddle silver tulip velvet walnut";
    let file = dir.join("words");
    if let Ok(words) = std::fs::read_to_string(&file) {
        return Ok(words);
    }
    let mut random = [0u8; 3];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    let all: Vec<&str> = WORDS.split(' ').collect();
    let words = random.map(|b| all[b as usize % all.len()]).join(" ");
    replace(&file, &words)?;
    Ok(words)
}

/// The most connections at once: those that wait, those whose act runs, and a few that ask to see
/// something. More are closed unheard.
const CONNECTIONS: usize = 16;

/// The daemon; with `release`, only gives console 12 back (its service, at its start and stop);
/// with `words <dir>`, makes the three words there if there are none, and prints them (the
/// installer, once).
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["release"] => {
            privtty::release();
            Ok(())
        }
        ["words", dir] => words(Path::new(dir)).and_then(|w| writeln!(out, "{w}")),
        [] => listen(),
        _ => {
            let _ = writeln!(err, "usage: {NAME} [release | words <directory>]");
            return 2;
        }
    };
    match done {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "{NAME}: {e}");
            1
        }
    }
}

fn listen() -> io::Result<()> {
    let id = pkg::product_id();
    let dir = PathBuf::from(format!("/var/lib/{id}/priv"));
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, PermissionsExt::from_mode(0o700))?;
    words(&dir)?;
    let log = Log { file: "/var/log/priv.log".into(), head: dir.join("log.head") };
    let _ = log.mend(); // if not now, before the next line
    let _ = vaultd::settle(Path::new("/")); // if not now, at the next request
    // Append-only, where the filesystem has that.
    let _ = OpenOptions::new().append(true).create(true).mode(0o600).open(&log.file).and_then(|_| tool("chattr").arg("+a").arg(&log.file).status());
    let daemon = Arc::new(Daemon { policy: format!("/etc/{id}/priv.policy").into(), dir, log, files: Mutex::default(), queue: Mutex::default(), session: Mutex::default() });
    // A daemon that was killed may have left the console locked. Then it is held open, from before
    // the first login: a console that is made later takes the font of the one on the screen.
    privtty::release();
    let _held = privtty::console();
    // Without it the daemon does all it is asked; what does not work is in the system log.
    let warn = |what: &str| drop(tool("logger").args(["-t", NAME, "-p", "daemon.warning", "--", what]).status());
    if let Err(e) = std::thread::Builder::new().spawn(move || privtty::wake_inputs(warn)) {
        warn(&format!("the input devices are not watched: {e}"));
    }
    std::fs::create_dir_all("/run/os")?;
    let _ = std::fs::remove_file(SOCKET);
    let listener = UnixListener::bind(SOCKET)?;
    let group = std::fs::read_to_string("/etc/group")?;
    let wheel = group.lines().find_map(|l| l.strip_prefix("wheel:")?.split(':').nth(1)?.parse().ok());
    chown(SOCKET, Some(0), Some(wheel.ok_or_else(|| io::Error::other("there is no group wheel"))?))?;
    std::fs::set_permissions(SOCKET, PermissionsExt::from_mode(0o660))?;
    for conn in listener.incoming().flatten() {
        // This Arc, and one in each connection that is served.
        if Arc::strong_count(&daemon) <= CONNECTIONS {
            let daemon = Arc::clone(&daemon);
            let _ = std::thread::Builder::new().spawn(move || daemon.serve(conn));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(words: &[&str]) -> Vec<String> {
        words.iter().map(|s| s.to_string()).collect()
    }
    fn act(verb: &str, args: &[&str]) -> Act {
        Act { verb: verb.into(), args: w(args), run: Vec::new(), effect: Vec::new(), once: (!may_be_allowed(verb)).then(String::new), pass: None, data: Vec::new(), wifi: vaultwifi::Plan::default(), desk: deskd::Plan::default() }
    }
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("privd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn every_word_has_one_writing_and_is_read_back() {
        for word in ["htop", "", "*", "a b", "a\"b\\c", "\x1b[2J", "\u{202e}gnp.exe", "caf\u{e9}", "#x", "'", "\u{10FFFF}", "a\nb", "allow"] {
            let q = quote(word);
            assert!(q.bytes().all(|b| (b' '..=b'~').contains(&b)), "{q}");
            assert_eq!(split(&q).unwrap(), [(word.to_string(), !q.starts_with('"'))], "{q}");
        }
        // Two words, and one with a blank in it, are not written alike.
        assert_ne!(quoted(&w(&["a", "b"])), quoted(&w(&["a b"])));
        assert_eq!(quote("\u{202e}x\x1b[1m"), "\"\\u{202e}x\\u{1b}[1m\"");
        assert_eq!(split("a # rest").unwrap().len(), 1);
        for bad in ["\"a", "\"\\x\"", "\"\\u{110000}\"", "\"\\u{}\""] {
            assert!(split(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_client_that_missed_a_word_gets_no_other() {
        let (to, mut from) = UnixStream::pair().unwrap();
        let mut client = Client(to);
        assert!(client.tell(TOLD, b"waiting"));
        assert!(!client.tell(OUT, &vec![0; 8 << 20])); // nobody reads: it is given up after its time
        // Now there is room again: an exit status here would be read as a refusal.
        let mut all = Vec::new();
        from.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let _ = from.read_to_end(&mut all);
        assert!(!client.tell(EXIT, &[0]));
        assert!(all.starts_with(b"m\0\0\0\x07waitingo") && from.read(&mut [0]).unwrap() == 0);
    }

    #[test]
    fn a_message_is_read_as_it_was_sent_or_not_at_all() {
        let mut m = Vec::new();
        send(&mut m, &["exec", "", "a b", "", "\u{e9}"]).unwrap();
        assert_eq!(receive(&mut m.as_slice()).unwrap(), w(&["exec", "", "a b", "", "\u{e9}"]));
        for cut in 0..m.len() {
            assert!(receive(&mut &m[..cut]).is_err(), "{cut}");
        }
        assert!(receive(&mut [0xff, 0xff, 0xff, 0xff, b'a'].as_slice()).is_err());
        assert!(receive(&mut [0, 0, 0, 0].as_slice()).is_err());
        assert!(receive(&mut [0, 0, 0, 2, 0xc3, 0].as_slice()).is_err());
        assert!(receive(&mut [0, 0, 0, 1, b'a'].as_slice()).is_err());
        assert!(Request::parse(w(&["exec"])).is_err());
        assert!(Request::parse(w(&["exec", &"r".repeat(REASON + 1)])).is_err());
        assert!(Request::parse(w(&["exec", "", &"a".repeat(MESSAGE)])).is_err());
        assert_eq!(Request::parse(w(&["exec", "why", "id"])).unwrap(), Request { verb: "exec".into(), reason: "why".into(), args: w(&["id"]), data: Vec::new() });
    }

    const POLICY: &str = "# all\nask * \nallow service restart os-llm\nallow pkg-add *  # after the first line, so without effect\ndeny pkg-del git\n";

    #[test]
    fn the_first_rule_that_fits_decides_and_a_deny_comes_before_all() {
        let policy = Policy::parse(POLICY).unwrap();
        assert_eq!(policy.timeout, TIMEOUT);
        let say = |policy: &Policy, list: &str, a: &Act| decide(policy, &parse_list(list).unwrap(), a, 1000).0;
        assert_eq!(say(&policy, "", &act("service", &["restart", "os-llm"])), Say::Ask);
        assert_eq!(say(&policy, "", &act("pkg-del", &["git"])), Say::Deny);
        assert_eq!(say(&policy, "1 9 1000 allow pkg-del git\n", &act("pkg-del", &["git"])), Say::Deny);
        let open = Policy::parse("allow pkg-add *\nallow service restart a").unwrap();
        assert_eq!(say(&open, "", &act("pkg-add", &["htop", "jq"])), Say::Allow);
        assert_eq!(say(&open, "", &act("service", &["restart", "a"])), Say::Allow);
        assert_eq!(say(&open, "", &act("service", &["restart", "a", "b"])), Say::Ask);
        assert_eq!(say(&open, "", &act("service", &["restart"])), Say::Ask);
        // No policy at all: everything is asked.
        assert_eq!(say(&Policy::parse("").unwrap(), "", &act("exec", &["/usr/bin/id"])), Say::Ask);
    }

    #[test]
    fn nothing_of_the_vault_is_let_through_without_a_question_and_a_never_holds() {
        for verb in vaultd::VERBS {
            for rule in ["allow", "deny"] {
                assert_eq!(Policy::parse(&format!("{rule} {verb} *")).is_err(), rule == "allow", "{verb}");
                assert_eq!(parse_list(&format!("1 900 900 {rule} {verb} bank\n")).is_err(), rule == "allow", "{verb}");
            }
            let never = Rule::exact(Say::Deny, verb, &w(&["bank"])).to_string();
            let policy = Policy::parse("ask *").unwrap();
            assert_eq!(decide(&policy, &parse_list(&format!("1 900 900 {never}\n")).unwrap(), &act(verb, &["bank"]), 901).0, Say::Deny);
            assert_eq!(decide(&policy, &[], &act(verb, &["bank"]), 901).0, Say::Ask);
        }
        // Its bytes come after the request, and no more of them than an entry has.
        let sent = |n: usize| [&(n as u32).to_be_bytes()[..], &vec![0; n]].concat();
        assert_eq!(bytes(&mut sent(vaultd::ENTRY).as_slice(), vaultd::ENTRY).unwrap().len(), vaultd::ENTRY);
        assert!(bytes(&mut sent(vaultd::ENTRY + 1).as_slice(), vaultd::ENTRY).is_err() && bytes(&mut &sent(9)[..8], 9).is_err());
    }

    #[test]
    fn a_kept_answer_is_for_that_request_alone_and_ends_when_unused() {
        let policy = Policy::parse("ask *").unwrap();
        let list = "1 900 900 allow exec /usr/bin/id \"*\"\n2 900 900 deny pkg-add nmap\n";
        assert_eq!(write_list(&parse_list(list).unwrap()), list);
        let say = |a: &Act, day| decide(&policy, &parse_list(list).unwrap(), a, day).0;
        assert_eq!(say(&act("exec", &["/usr/bin/id", "*"]), 901), Say::Allow);
        for other in [&["/usr/bin/id"][..], &["/usr/bin/id", "x"], &["/usr/bin/id", "*", "x"], &["/usr/bin/id *"]] {
            assert_eq!(say(&act("exec", other), 901), Say::Ask, "{other:?}");
        }
        assert_eq!(say(&act("exec", &["/usr/bin/id", "*"]), 900 + UNUSED), Say::Allow);
        assert_eq!(say(&act("exec", &["/usr/bin/id", "*"]), 901 + UNUSED), Say::Ask);
        assert_eq!(say(&act("pkg-add", &["nmap"]), 5000), Say::Deny);
        // What the shipped rules say of a package that brings a key: `once` is set, so it is asked.
        let vendor = Act { once: Some(String::new()), ..act("pkg-add", &["claude-code"]) };
        assert_eq!(decide(&Policy::parse("allow pkg-add *").unwrap(), &parse_list("1 1 1 allow pkg-add claude-code").unwrap(), &vendor, 1).0, Say::Ask);
        assert!(parse_list("1 900 allow exec x").is_err() && parse_list("garbage").is_err());
    }

    #[test]
    fn a_policy_with_a_line_that_is_none_is_no_policy() {
        for bad in [
            "allow *", "allow etc-commit *", "allow etc-commit x", "allow forget *", "allow key-use *", "allow repo-trust x", "allow exec *", "allow exec /usr/bin/id *",
            "dney pkg-add x", "deny pkg-ad x", "deny", "allow pkg-add h*", "allow service * x", "timeout 0", "timeout 121", "timeout", "timeout 5 6", "deny \"x",
        ] {
            assert!(Policy::parse(&format!("ask *\n{bad}\n")).is_err_and(|e| e.starts_with("line 2: ")), "{bad}");
        }
        assert_eq!(Policy::parse("timeout 5\ndeny key-use *\nallow exec /usr/bin/id").unwrap().timeout, 5);
    }

    #[test]
    fn one_at_a_time_in_order_and_a_flood_is_turned_away() {
        let mut q = Queue::default();
        let t = Instant::now();
        let places: Vec<u64> = (0..WAITING).map(|_| q.enter(1000, t).unwrap()).collect();
        assert!(q.first(places[0]) && !q.first(places[1]));
        assert!(q.enter(1000, t).is_err() && q.enter(1001, t).is_err());
        q.leave(places[1]); // one that was given up while it waited
        q.leave(places[0]);
        assert!(q.first(places[2]));
        q.leave(places[2]);
        q.leave(places[3]);
        for _ in WAITING..A_MINUTE {
            let p = q.enter(1000, t).unwrap();
            q.leave(p);
        }
        assert!(q.enter(1000, t).unwrap_err().contains("in a minute"));
        assert!(q.enter(1000, t + Duration::from_secs(61)).is_ok());
    }

    #[test]
    fn a_refusal_makes_the_account_wait_longer_each_time_and_a_yes_ends_it() {
        let mut q = Queue::default();
        let mut t = Instant::now();
        for wait in [5, 10, 20, 40, 80, 160, 320, 600, 600, 600] {
            q.refused(1000, t, "/usr/bin/bad (7)");
            let why = q.enter(1000, t + Duration::from_secs(wait - 1)).unwrap_err();
            assert!(why.contains("waits 2 s more") && why.contains("/usr/bin/bad (7)"), "{wait}: {why}");
            let other = q.enter(1001, t).unwrap(); // only that account
            q.leave(other);
            t += Duration::from_secs(wait + 1);
            let p = q.enter(1000, t).unwrap();
            q.leave(p);
        }
        q.approved(1000);
        q.refused(1000, t, "x");
        assert!(q.enter(1000, t + Duration::from_secs(6)).is_ok());
    }

    #[test]
    fn the_log_shows_what_was_changed_removed_or_cut_off() {
        let d = dir("log");
        let log = Log { file: d.join("priv.log"), head: d.join("head") };
        assert_eq!(log.audit(), Ok(0));
        for n in 0..5 {
            log.add(&format!("\"n\":{n},\"argv\":[{}]", js("a\n\u{202e}\u{1F600}\x7f"))).unwrap();
        }
        assert_eq!(log.audit(), Ok(5));
        let whole = std::fs::read_to_string(&log.file).unwrap();
        assert!(whole.bytes().all(|b| (b' '..=b'~').contains(&b) || b == b'\n') && whole.contains("\\u202e\\ud83d\\ude00\\u007f"), "{whole}");
        assert_eq!(std::fs::metadata(&log.file).unwrap().mode() & 0o777, 0o600);
        let lines: Vec<&str> = whole.lines().collect();
        let with = |l: &[&str]| {
            std::fs::write(&log.file, l.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
            log.audit()
        };
        for n in 0..5 {
            let changed = lines[n].replace("\"n\"", "\"m\"");
            let mut l = lines.clone();
            l[n] = &changed;
            assert!(with(&l).is_err(), "changed {n}");
            l.remove(n);
            assert!(with(&l).is_err(), "removed {n}");
        }
        assert!(with(&lines[..3]).unwrap_err().contains("2 line(s) are missing at the end"));
        assert!(with(&[]).is_err());
        // It stays visible when the log goes on.
        std::fs::write(&log.file, format!("{}\n", lines[..3].join("\n"))).unwrap();
        log.add("\"n\":9").unwrap();
        assert!(log.audit().unwrap_err().starts_with("line 4 does not follow"));
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A power cut or a full disk anywhere in `add` or in `mend`: the log goes on and is whole.
    #[test]
    fn a_line_that_was_stopped_is_finished_and_no_other_is_adopted() {
        let d = dir("mend");
        let log = Log { file: d.join("priv.log"), head: d.join("head") };
        for n in 0..2 {
            log.add(&format!("\"n\":{n}")).unwrap();
        }
        let (n, prev, none) = log.read_head();
        assert_eq!((n, none.as_str()), (2, ""));
        let whole = std::fs::read_to_string(&log.file).unwrap();
        let read = || std::fs::read_to_string(&log.file).unwrap();
        let line = Log::line(&prev, "\"n\":2");
        let of = sha256::hex(line.as_bytes());
        let said = Log::line(&of, &format!("\"event\":\"mended\",\"of\":\"{of}\""));
        // Before the line, at each byte of it, and after it, before the new head.
        for cut in 0..=line.len() + 1 {
            std::fs::write(&log.file, format!("{whole}{}", &format!("{line}\n")[..cut])).unwrap();
            log.write_head(n, &prev, &line).unwrap();
            assert_eq!(log.audit(), Ok(4), "{cut}");
            assert!(read().starts_with(&format!("{whole}{line}\n{{\"prev\":\"{of}\",")) && read().contains(&format!("\"event\":\"mended\",\"of\":\"{of}\"")), "{}", read());
            log.add("\"n\":3").unwrap();
            assert_eq!(log.audit(), Ok(5), "{cut}");
        }
        // The same while that is said.
        for cut in 0..=said.len() + 1 {
            std::fs::write(&log.file, format!("{whole}{line}\n{}", &format!("{said}\n")[..cut])).unwrap();
            log.write_head(n + 1, &of, &said).unwrap();
            log.add("\"n\":3").unwrap();
            assert_eq!(log.audit(), Ok(6), "{cut}");
        }
        // What this never wrote stays an error, with and without a line that waits, and after more lines.
        for foreign in ["{\"prev\":\"PREV\",\"n\":2}\n", "{\"prev\":\"PREV\", garbage\n", "{\"prev\":\"PREV\",\"n", "x", "\n\n{", "{\"prev\":\"PREV\",\"n\":2}\n{\"prev\""] {
            for waits in ["", &line] {
                std::fs::write(&log.file, format!("{whole}{}", foreign.replace("PREV", &prev))).unwrap();
                log.write_head(n, &prev, waits).unwrap();
                assert!(log.audit().is_err(), "{foreign:?} {waits}");
                log.add("\"n\":3").unwrap();
                assert!(log.audit().is_err(), "{foreign:?} {waits}");
                assert!(read().lines().any(|l| l.contains("\"n\":3}")), "{}", read());
            }
        }
        // A log that cannot be written says so, and goes on when it can be again.
        std::fs::write(&log.file, &whole).unwrap();
        log.write_head(n, &prev, "").unwrap();
        std::fs::rename(&log.file, d.join("away")).unwrap();
        std::fs::create_dir(&log.file).unwrap();
        assert!(log.add("\"n\":2").is_err());
        assert!(log.audit().unwrap_err().starts_with("its last line is not finished"));
        std::fs::remove_dir(&log.file).unwrap();
        std::fs::rename(d.join("away"), &log.file).unwrap();
        log.add("\"n\":3").unwrap();
        assert_eq!(log.audit(), Ok(5));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_rule_is_made_only_after_its_line_and_the_log_says_if_it_was_not() {
        let d = dir("record");
        let log = Log { file: d.join("priv.log"), head: d.join("head") };
        let daemon = Daemon { policy: d.join("priv.policy"), dir: d.clone(), log, files: Mutex::default(), queue: Mutex::default(), session: Mutex::default() };
        let id = act("exec", &["/usr/bin/id"]);
        let says = || decide(&Policy::parse("").unwrap(), &daemon.list().unwrap(), &id, now() / 86400).0;
        for say in [Say::Allow, Say::Deny] {
            let rule = || Some(Rule::exact(say, &id.verb, &id.args));
            // The log cannot be written: no rule, and it is asked again.
            std::fs::create_dir(&daemon.log.file).unwrap();
            let (written, kept) = daemon.record("\"event\":\"request\"", rule());
            assert!(written.is_err() && kept.is_err());
            assert!(daemon.list().unwrap().is_empty() && says() == Say::Ask);
            std::fs::remove_dir(&daemon.log.file).unwrap();
            // The list cannot: the log has the answer, and that no rule was made of it.
            std::fs::create_dir(d.join("allow.new")).unwrap();
            let (written, kept) = daemon.record("\"event\":\"request\"", rule());
            assert!(written.is_ok() && kept.is_err() && says() == Say::Ask);
            let last = |s: &str| std::fs::read_to_string(&daemon.log.file).unwrap().lines().last().unwrap().contains(s);
            assert!(last("\"event\":\"rule\"") && last("\"kept\":\"the list of rules cannot be written"));
            std::fs::remove_dir(d.join("allow.new")).unwrap();
            // Both can.
            let (written, kept) = daemon.record("\"event\":\"request\"", rule());
            assert!(written.is_ok() && kept.is_ok() && says() == say && last("\"kept\":\"yes\""));
            assert!(daemon.log.audit().is_ok());
            for f in ["allow.list", "priv.log", "head"] {
                std::fs::remove_file(d.join(f)).unwrap();
            }
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn what_of_the_desktop_is_asked_about() {
        let shipped = Policy::parse(include_str!("../data/priv/priv.policy")).unwrap();
        let says = |policy: &Policy, list: &[Kept], verb: &str| decide(policy, list, &act(verb, &["3"]), 1).0;
        for verb in deskd::VERBS {
            let free = deskd::FREE.contains(verb);
            assert_eq!(says(&shipped, &[], verb), if free { Say::Allow } else { Say::Ask }, "{verb}");
            // No file lets a picture or the clipboard through, and no answer that is kept in one.
            assert_eq!(Policy::parse(&format!("allow {verb} *")).is_ok(), free, "{verb}");
            // A `D` at the question: no more questions of this kind, for whatever window.
            let never = parse_list(&format!("1 1 1 deny {verb} *")).unwrap();
            assert_eq!(says(&shipped, &never, verb), Say::Deny, "{verb}");
        }
        assert_eq!(says(&shipped, &[], "exec"), Say::Ask);
        // What comes with a request is bounded, and only comes with those that take it.
        assert_eq!(["clip-write", "clip-read", "exec", "vault-put"].map(most_data), [Some(deskd::CLIP), None, None, Some(vaultd::ENTRY)]);
    }

    #[test]
    fn who_may_ask() {
        let passwd = "root:x:0:0::/root:/bin/sh\nann:x:1000:1000::/:\nbob:x:1001:1001::/:\neve:x:1002:1002::/:\nzoe:x:1003:27::/:\n";
        let group = "root:x:0:root\nwheel:x:10:root,ann,eve,zoe\nvideo:x:27:eve\nannex:x:9:bob\n";
        assert_eq!(account(1000, passwd, group).unwrap(), "ann");
        assert!(account(0, passwd, group).is_err());
        assert!(account(1001, passwd, group).is_err());
        assert!(account(1002, passwd, group).unwrap_err().contains("group video"));
        assert!(account(1003, passwd, group).unwrap_err().contains("group video"), "as its first group");
        assert!(account(4000, passwd, group).is_err());
    }

    fn planned(verb: &str, args: &[&str]) -> Result<Act, (u8, String)> {
        plan(&Request { verb: verb.into(), reason: String::new(), args: w(args), data: Vec::new() }, &parse_list("4 1 1 allow pkg-add htop").unwrap(), 1000, 1)
    }

    #[test]
    fn what_cannot_be_asked_is_said_by_name() {
        for (verb, args) in [("pkg-add", &["-x"][..]), ("pkg-add", &[]), ("pkg-del", &["a;b"]), ("service", &["reload", "x"]), ("service", &["stop"]), ("exec", &[]), ("etc-commit", &["a\nb"]), ("etc-commit", &[]), ("nonsense", &[])] {
            assert_eq!(planned(verb, args).unwrap_err().0, 2, "{verb} {args:?}");
        }
        assert!(planned("service", &["stop", "../passwd"]).unwrap_err().1.contains("no service"));
        assert!(planned("pkg-del", &["musl"]).unwrap_err().1.contains("protected"));
        assert!(planned("key-use", &[]).unwrap_err().1.contains("not built yet (T11.14)"));
        assert!(planned("mount", &["x"]).unwrap_err().1.ends_with("not built yet"));
        assert!(planned("forget", &["5"]).is_err());
        let f = planned("forget", &["4"]).unwrap();
        assert!(f.once.is_some() && f.effect[0].ends_with("allow pkg-add htop"));
        let v = planned("pkg-add", &["claude-code"]).unwrap();
        assert!(v.once.is_some() && v.effect[0].contains("signing key"));
        assert_eq!(v.run, w(&[pkg::HELPER, "add", "--", "claude-code"]));
    }

    #[test]
    fn exec_takes_only_what_root_alone_can_change() {
        let run = planned("exec", &["env", "-i", "id"]).unwrap();
        assert!(run.args[0].starts_with('/') && run.args[0].ends_with("/env") && run.run == run.args && run.once.is_none());
        assert!(planned("exec", &["./x"]).is_err() && planned("exec", &["/nonexistent"]).is_err());
        let d = dir("exec");
        let (tool, link) = (d.join("tool"), d.join("link"));
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        std::os::unix::fs::symlink("/usr/bin/env", &link).unwrap();
        // The temporary directory is everybody's to write: neither a file nor a link in it will do.
        assert_eq!(only_roots(&tool), Some(false));
        assert_eq!(only_roots(&link), Some(false));
        assert_eq!(only_roots(Path::new("/usr/bin/env")), Some(true));
        assert_eq!(only_roots(&d.join("nothing")), Some(false));
        assert_eq!(only_roots(Path::new("/nothing/here")), None);
        assert!(planned("exec", &[tool.to_str().unwrap()]).unwrap_err().1.contains("can be changed"));
        assert!(planned("exec", &[link.to_str().unwrap()]).is_err());
        let named = planned("exec", &["env", &format!("--file={}", tool.display()), &tool.to_str().unwrap()[1..], "/etc/passwd", "a b"]).unwrap();
        assert_eq!(named.effect.iter().filter(|e| e.starts_with("CAREFUL")).count(), 2, "{:?}", named.effect);
        assert!(named.once.is_some());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn always_is_offered_for_an_exec_only_when_nothing_in_it_can_be_the_accounts() {
        let d = dir("always");
        let x = d.join("x");
        std::fs::write(&x, "").unwrap();
        let (d, x) = (d.to_str().unwrap(), x.to_str().unwrap());
        let (rel, enc) = (&x[1..], x.replace('/', "%2F"));
        let f = |s: &str| s.replace("DIR", d).replace("REL", rel).replace("ENC", &enc).replace('X', x);
        // What stands in the arguments, and whether it is found for the hint as well.
        for (args, hint) in [
            (&["sh", "-c", "echo /etc/a; X"][..], true),
            (&["sh", "-c", "cd DIR; ./x"], true),
            (&["sh", "-c", "cd DIR && ./x"], true),
            (&["env", "PATH=/usr/bin:DIR", "x"], true),
            (&["sh", "X"], true),
            (&["sh", "REL"], true),
            (&["sh", "./REL"], true),
            (&["sh", "../REL"], true),
            (&["sh", "etc/../REL"], true),
            (&["cat", "@X"], true),
            (&["cat", "@REL"], true),
            (&["cat", "a,if=REL+b"], true),
            (&["cat", "-fX"], true),
            (&["cat", "-fREL"], false),
            (&["cat", "-xCtmp"], false),
            (&["cat", "-C."], false),
            (&["cat", "file:ENC"], false),
            (&["cat", "tmp"], true),
            (&["sh", "-c", "$HOME/x"], false),
            (&["sh", "-c", "cd ~ann && ./x"], false),
            (&["sh", "-c", "cd /; cd tm*; ./x"], false),
            (&["cat", ""], false),
            // Root's, but not what is in it, or not there yet.
            (&["ls", "/"], false),
            (&["ls", "/home"], false),
            (&["ls", "home"], false),
            (&["ls", ".."], false),
            (&["cat", "/etc/nothing/here"], false),
            (&["wget", "http://127.0.0.1:8000/x"], false),
        ] {
            let args: Vec<String> = args.iter().map(|a| f(a)).collect();
            let act = planned("exec", &args.iter().map(String::as_str).collect::<Vec<_>>()).unwrap();
            assert!(act.once.is_some(), "{args:?}");
            assert_eq!(act.effect.iter().any(|e| e.starts_with("CAREFUL")), hint, "{args:?}: {:?}", act.effect);
            // Nor does a rule let it through that was made when it was.
            let policy = Policy::parse(&format!("allow exec {}", quoted(&act.args))).unwrap();
            assert_eq!(decide(&policy, &[], &act, 1).0, Say::Ask, "{args:?}");
        }
        for args in [&["id"][..], &["id", "-u", "daemon"], &["cat", "/etc/passwd"], &["cat", "etc/passwd"], &["env", "A=/etc/passwd", "sh", "-c", "id"], &["sync", "--dry-run", "-f", "a:b"]] {
            assert_eq!(planned("exec", args).unwrap().once, None, "{args:?}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_message_has_its_time_as_a_whole() {
        let (mut from, to) = UnixStream::pair().unwrap();
        let start = Instant::now();
        let slow = std::thread::spawn(move || {
            for b in [0u8, 0, 0, 200].into_iter().chain([b'a'; 200]) {
                if from.write_all(&[b]).is_err() {
                    return; // turned away
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        assert!(receive(&mut Until(&to, start + Duration::from_millis(400))).is_err());
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        // The same for who does not take what it is sent.
        let start = Instant::now();
        assert!(Until(&to, start + Duration::from_millis(400)).write_all(&vec![0; 1 << 24]).is_err());
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        drop(to);
        slow.join().unwrap();
    }

    #[test]
    fn the_words_are_made_once() {
        let d = dir("words");
        let first = words(&d).unwrap();
        assert_eq!(first.split(' ').count(), 3);
        assert_eq!(words(&d).unwrap(), first);
        assert_eq!(std::fs::metadata(d.join("words")).unwrap().mode() & 0o777, 0o600);
        std::fs::remove_dir_all(d).unwrap();
    }
}
