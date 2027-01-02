//! `rang remote` (T09.17, D09.17): three git repositories, each with a remote of the person's own
//! or none: `system` (/etc), `config` (files of the home the person named) and `vault` (`vault`).
//!
//! This is a program of the account, and all that talks to a remote runs as the account, with the
//! git configuration and the login of the person. Root never does: its half (`bundle`) reads the
//! repository of /etc, looks through every commit of it, and writes one file for the account,
//! from which the account pushes. Nothing of a remote comes back to root.
//!
//! `config` has no working tree: git never sees the home. What is in its files is read and written
//! here (`Place::here`, `Place::write`), so no link is followed and no attribute, filter or
//! hook of a repository has a say about the files. A file is merged whole or not at all, and one
//! that differs here and there is only replaced when the person named it (`Place::pull_config`).
use crate::vault::{at, no, Fail, Vault};
use crate::{agent::json_string, diff, pkg, privd, sub, tokens};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::{DirBuilder, File, OpenOptions};
use std::io::{IsTerminal, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const HELP: &str = "\
usage: rang remote [--json] <command>
  set system|config|vault <address>   where it is kept: https, ssh or a directory;
                                      `none` instead of an address: nowhere
  status                              the three, as this machine last saw them
  push [system|config|vault]...       send what is new here; without a name, all
  pull [system|config|vault]...       fetch what is new there; without a name, all
  add <file>...                       keep these files of the home in config
  rm <file>...                        keep them no longer; the files stay
--theirs <file>, --mine <file>  (pull config) of a file that differs: which one stays
--yes                           (pull config) write the files without a question
system is /etc, and is only sent and shown, never written here. A push refuses
private keys and tokens in any commit, and asks before it sends to a remote
that can be read without a login.
Exit status: 0 done; 1 failed or refused; 2 usage error.
";
pub const MAN: &str = "\
.SH REMOTE
\\fBrang remote\\fR keeps three git repositories in places of your own: \\fBsystem\\fR (/etc with the list of the installed
packages), \\fBconfig\\fR (the files of your home that you name one by one) and \\fBvault\\fR (\\fBrang vault\\fR). None has a remote
until you give it one with \\fBset\\fR, and nothing is sent until you type \\fBpush\\fR. A push never forces anything.
.PP
An address is https://, ssh:// or user@host:path, or the path of a directory (a stick). One with a password or a token in it is
refused. The login is the one git finds by itself (a credential helper, a key of ssh) or asks for in the terminal.
.PP
Before a push every commit is looked through, not only the last one. \\fBsystem\\fR is refused while a commit has a file that
\\fBrang diff\\fR calls a secret, and it and \\fBconfig\\fR while one has a private key or a token of a known form; the file, the line and the
commit are named, never the secret. A password has no form: it is not found. A secret that was sent has to be changed where it is used.
.PP
Then the remote is asked for its contents without any login. If it answers, anyone can read what you send, and you are asked;
so you are when it cannot be told. For an ssh address, https:// with the same host and path is asked too. Where there is no
terminal the push is refused.
.PP
\\fBpush system\\fR needs the password of doas: only root can read the history of /etc. After it your account can read it, and so can who
reads the remote, files that only root can read in /etc included. Before such a file is sent for the first time you see its name and are
asked: look for a password in it. The remote is asked what it has: a new address, or a repository made anew, has nothing yet, and nor has
one that does not answer. You are asked too about files that came and went in the commits that are sent. Where there is no terminal the
push is refused. What is changed in /etc and not committed is not sent.
\\fBpull system\\fR shows what the remote has and changes nothing.
.PP
\\fBpull config\\fR names each file it would write and asks. A file that you changed here and that is another one there stays as it is, and
nothing is written before you said which one is right, with \\-\\-mine or \\-\\-theirs. What \\-\\-theirs replaces is kept, and its place named.
\\fBWho can write to that remote can run programs as you\\fR, with a .profile for one.
.PP
A new machine: \\fBrang vault import\\fR \\fIcopy\\fR; \\fBrang remote set\\fR for each address; \\fBrang remote pull\\fR.
";

const NAMES: [&str; 3] = ["system", "config", "vault"];
/// The branch, here and there.
const MAIN: &str = "refs/heads/main";
const THERE: &str = "refs/remotes/origin/main";
/// The first line of a file of `git bundle`; the names in it follow, with their ids.
const BUNDLE: &str = "# v2 git bundle\n";
/// A file of the home is a file somebody writes: more is a mistake.
const MOST: usize = 1 << 20;
const LOGIN_IN_IT: &str = "an address must not have a login in it: git keeps it in a file, and shows it to every program of the machine. Give the address alone; if this was a password or a token, change it: the shell has it in its history";

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (mut words, mut json, mut yes, mut which) = (Vec::new(), false, false, Vec::new());
    let mut args = args.iter().map(String::as_str);
    let mut usage = false;
    while let Some(a) = args.next() {
        match a {
            "--help" => {
                let _ = write!(out, "{HELP}");
                return 0;
            }
            "--json" => json = true,
            "--yes" => yes = true,
            "--theirs" | "--mine" => match args.next() {
                Some(file) => which.push((file, a == "--theirs")),
                None => usage = true,
            },
            _ => {
                usage |= a.starts_with("--");
                words.push(a);
            }
        }
    }
    let command = words.first().copied().unwrap_or("");
    let rest = words.get(1..).unwrap_or_default();
    usage |= match command {
        "set" => rest.len() != 2 || !NAMES.contains(&rest[0]),
        "status" => !rest.is_empty(),
        "push" | "pull" => rest.iter().any(|w| !NAMES.contains(w)),
        "add" | "rm" => rest.is_empty(),
        _ => true,
    };
    usage |= command != "pull" && (yes || !which.is_empty());
    if usage {
        let _ = write!(err, "{HELP}");
        return 2;
    }
    let mut said = Vec::new();
    let done = match std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        _ if pkg::is_root() => no("this is for the account of a person: root has no remote"),
        None => no("HOME is not set"),
        Some(home) => {
            let place = Place { home: home.into(), id: pkg::product_id() };
            match command {
                "status" if json => {
                    let rows: Vec<String> = place.status().iter().map(Row::json).collect();
                    let _ = writeln!(out, "[{}]", rows.join(","));
                    return 0;
                }
                "status" => {
                    said.extend(place.status().iter().map(Row::text));
                    Ok(())
                }
                "set" => place.set(rest[0], rest[1], &mut said),
                "add" => place.add(rest, &mut said),
                "rm" => place.rm(rest, &mut said),
                _ => place.each(command == "push", rest, &which, yes, &mut said),
            }
        }
    };
    let (code, why) = done.map_or_else(|e| e, |()| (0, String::new()));
    if json {
        said.extend((!why.is_empty()).then_some(why));
        let _ = writeln!(out, "{{\"verb\":{},\"exit\":{code},\"message\":{}}}", json_string(command), json_string(&said.join("\n")));
        return code;
    }
    for line in said {
        let _ = writeln!(out, "{line}");
    }
    if !why.is_empty() {
        let _ = writeln!(err, "rang remote: {why}");
    }
    code
}

// --- an address, and who can read what is there ----------------------------------------------

#[derive(Debug, PartialEq)]
pub(crate) enum Address {
    /// A directory of this machine, or of a stick: no server gives it to anybody.
    Path,
    Https,
    /// What ssh is given as the host, and the same repository as a web server would name it.
    Ssh { host: String, web: String },
}

/// What kind of address this is. The message of an error never has the address in it.
pub(crate) fn address(url: &str) -> Result<Address, String> {
    if tokens::find(url.as_bytes()).is_some() {
        return Err(LOGIN_IN_IT.into());
    }
    let odd = || Err("not an address: https://host/path, ssh://user@host/path, user@host:path, or a path that starts with /".to_string());
    if url.is_empty() || url.starts_with('-') || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return odd();
    }
    if url.starts_with('/') {
        return Ok(Address::Path);
    }
    if url.starts_with("http://") {
        return Err("http:// would carry the login and the files in clear: use https://".into());
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
        return if rest.contains(['@', '?', '#']) { Err(LOGIN_IN_IT.into()) } else if host.is_empty() || path.is_empty() { odd() } else { Ok(Address::Https) };
    }
    // `user@host:path` of git: a colon before the first slash.
    let (whole, path) = match url.strip_prefix("ssh://") {
        Some(rest) => rest.split_once('/').unwrap_or((rest, "")),
        None if url.contains("::") || url.contains("://") => return odd(),
        None => match url.split_once(':') {
            Some((host, path)) if !host.contains('/') => {
                if path.split('/').next().is_some_and(|p| p.contains('@')) {
                    return Err(LOGIN_IN_IT.into());
                }
                (host, path)
            }
            _ => return odd(),
        },
    };
    let (user, host) = whole.rsplit_once('@').unwrap_or(("", whole));
    if user.contains(':') {
        return Err(LOGIN_IN_IT.into());
    }
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() || host.starts_with('-') || user.starts_with('-') || path.is_empty() {
        return odd();
    }
    Ok(Address::Ssh { host: host.into(), web: path.trim_start_matches('/').into() })
}

#[derive(Debug, PartialEq)]
enum Readers {
    Anyone,
    /// The server wants to know who asks, or says that there is nothing.
    Login,
    /// It cannot be told, and why.
    Unknown(String),
}

/// What git said when it asked without a login. Only an answer of the server that is a no counts
/// as one: a network that is down, or a certificate that is not good, says nothing.
fn over_https(ok: bool, said: &str) -> Readers {
    let refused = ["could not read Username", "Authentication failed", "returned error: 401", "returned error: 403", "returned error: 404"];
    if ok {
        Readers::Anyone
    } else if refused.iter().any(|r| said.contains(r)) || said.lines().any(|l| l.starts_with("fatal: repository '") && l.ends_with("' not found")) {
        Readers::Login
    } else {
        Readers::Unknown(last_line(said))
    }
}

fn over_ssh(ok: bool, said: &str) -> Readers {
    if ok {
        Readers::Anyone
    } else if said.contains("Permission denied (") {
        Readers::Login
    } else {
        Readers::Unknown(last_line(said))
    }
}

/// The same repository by ssh and by https: open in one way is open.
fn both(ssh: Readers, https: Readers, said: &str) -> Readers {
    match (ssh, https) {
        (Readers::Anyone, _) | (_, Readers::Anyone) => Readers::Anyone,
        (Readers::Login, Readers::Unknown(_)) if said.contains("connect to server") => Readers::Login, // no web server
        (Readers::Login, https) => https,
        (ssh, _) => ssh,
    }
}

fn last_line(said: &str) -> String {
    said.lines().rfind(|l| !l.trim().is_empty()).map_or("git gave no answer in time".into(), shown)
}

/// `git ls-remote` as somebody who has no login: none of the person's configuration, no helper, no
/// .netrc, no key. Only how to get to the server is taken over: the proxy, and whom to trust.
fn as_a_stranger(url: &str, ssh: bool) -> (bool, String) {
    let mut c = Command::new("sh");
    // stderr is what is looked at.
    c.args(["-c", "exec git ls-remote -- \"$0\" 2>&1", url]).current_dir("/").env_clear();
    c.envs([("PATH", "/usr/sbin:/usr/bin:/sbin:/bin"), ("LC_ALL", "C"), ("HOME", "/nonexistent"), ("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_TERMINAL_PROMPT", "0")]);
    for name in ["https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH"] {
        c.envs(std::env::var_os(name).map(|v| (name, v)));
    }
    if ssh {
        // The configuration of ssh counts (a name for the host, a machine in between); a login does not.
        c.env("GIT_SSH_VARIANT", "ssh").env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes -o ControlPath=none -o PreferredAuthentications=none -o PubkeyAuthentication=no -o PasswordAuthentication=no -o KbdInteractiveAuthentication=no -o GSSAPIAuthentication=no -o HostbasedAuthentication=no");
        c.envs(std::env::var_os("SSH_AUTH_SOCK").map(|v| ("SSH_AUTH_SOCK", v))); // for the machine in between
    } else {
        let mut n = 0;
        for key in ["http.sslCAInfo", "http.sslCAPath", "http.proxy"] {
            let of = Command::new("git").args(["config", "--type=path", "--get-urlmatch", key, url]).current_dir("/").stderr(Stdio::null()).output();
            let Some(value) = of.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()) else { continue };
            // Not on the argv: the address of a proxy can have a password in it.
            c.env(format!("GIT_CONFIG_KEY_{n}"), key).env(format!("GIT_CONFIG_VALUE_{n}"), value);
            n += 1;
            c.env("GIT_CONFIG_COUNT", n.to_string());
        }
    }
    sub::capture(&mut c, 1 << 20, Duration::from_secs(60)).map_or((false, String::new()), |(ok, said)| (ok, String::from_utf8_lossy(&said).into_owned()))
}

fn readers(url: &str) -> Result<Readers, String> {
    Ok(match address(url)? {
        Address::Path => Readers::Login,
        Address::Https => {
            let (ok, said) = as_a_stranger(url, false);
            over_https(ok, &said)
        }
        Address::Ssh { host, web } => {
            // The name a server has for the network, where the configuration of ssh gives it another.
            let Some(config) = sub::capture(Command::new("ssh").args(["-G", "--", &host]).stderr(Stdio::null()), 1 << 20, Duration::from_secs(10)) else {
                return Err("there is no ssh on this system: ao add openssh-client-default".into());
            };
            let config = String::from_utf8_lossy(&config.1).into_owned();
            let host = config.lines().find_map(|l| l.strip_prefix("hostname ")).unwrap_or(&host);
            let (ok, said) = as_a_stranger(url, true);
            let ssh = over_ssh(ok, &said);
            let (ok, said) = as_a_stranger(&format!("https://{host}/{web}"), false);
            both(ssh, over_https(ok, &said), &said)
        }
    })
}

/// To be asked before every push, with the address git will use. Goes on when the remote wants a
/// login, or when the person says so at the terminal.
pub(crate) fn may_send(what: &str, url: &str) -> Result<(), Fail> {
    let why = match readers(url).map_err(|e| (1, format!("{what}: {e}; nothing was sent")))? {
        Readers::Login => return Ok(()),
        Readers::Anyone => format!("{what}: ANYONE CAN READ {} without a login, and so whatever is sent there", shown(url)),
        Readers::Unknown(e) => format!("{what}: it cannot be told whether {} can be read without a login ({e})", shown(url)),
    };
    agreed(what, &why, "send it all the same?")
}

/// Goes on when the person says so at the terminal, after `why`. No flag does it.
fn agreed(what: &str, why: &str, question: &str) -> Result<(), Fail> {
    if !std::io::stdin().is_terminal() {
        return no(format!("{why}. There is no terminal to ask on; nothing was sent"));
    }
    eprint!("rang remote: {why}.\nrang remote: {question} [y/N] ");
    if yes() { Ok(()) } else { no(format!("{what}: nothing was sent")) }
}

fn yes() -> bool {
    let mut answer = String::new();
    let _ = std::io::stdin().read_line(&mut answer);
    matches!(answer.trim(), "y" | "Y" | "yes")
}

/// A text of a repository, for the terminal: one that could steer it is written out.
fn shown(text: &str) -> String {
    if text.chars().any(char::is_control) { privd::quote(text) } else { text.into() }
}

/// An address for the terminal: somebody can have set one with git itself.
fn masked(url: &str) -> String {
    if address(url).is_err_and(|e| e == LOGIN_IN_IT) { "(an address with a login in it)".into() } else { shown(url) }
}

// --- the half of root --------------------------------------------------------------------------

/// `ao-priv etc-bundle`: the history of /etc as one file of git, on stdout, for the account of the
/// person. Nothing comes out while a commit has what no commit may hold (X22), or a private
/// key or a token. Reads only.
pub(crate) fn bundle(out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let done = (|| -> Result<(), String> {
        let _lock = pkg::lock(&mut pkg::Io { out: &mut *out, err: &mut *err, json: true })?;
        let changed = pkg::status_entries()?.len();
        if changed > 0 {
            let _ = writeln!(err, "rang remote: system: {changed} files of /etc differ from the last commit: that is not sent");
        }
        let secrets = |commit: &str| Ok(diff::ever_secret(commit)?.into_iter().map(|(path, kind)| format!("{}: {kind}", shown(&path))).collect());
        give(&pkg::git, &secrets, out)
    })();
    done.map_or_else(|e| { let _ = writeln!(err, "rang remote: {e}"); 1 }, |()| 0)
}

/// Writes the last commit of /etc and all before it to `out`, as a bundle, once they were looked
/// through. Git by hand knows nothing of our lock and can commit meanwhile. `git bundle` takes the
/// name of a branch and no id, so the bundle is made here, from the id that was looked at: a commit
/// that comes later is not in it.
fn give(git: &dyn Fn() -> Command, secrets: &dyn Fn(&str) -> Result<Vec<String>, String>, out: &mut dyn Write) -> Result<(), String> {
    let head = git().args(["rev-parse", "--verify", "HEAD^{commit}"]).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if !head.status.success() {
        return Err(format!("system: /etc has no commit: {}", String::from_utf8_lossy(&head.stderr).trim()));
    }
    let commit = String::from_utf8_lossy(&head.stdout).trim().to_string();
    let mut found = tokens::in_history(git, &commit)?;
    found.extend(secrets(&commit)?);
    if !found.is_empty() {
        return Err(format!("system: the history of /etc has secrets in it:\n  /etc/{}\nnothing was sent. rang(1), SECRETS IN THE HISTORY, says what to do", found.join("\n  /etc/")));
    }
    let failed = |e: std::io::Error| format!("system: the history of /etc cannot be written: {e}");
    let mut pack = git().args(["pack-objects", "--revs", "--stdout", "-q", "--delta-base-offset"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(failed)?;
    if let Some(mut to) = pack.stdin.take() {
        writeln!(to, "{commit}").map_err(failed)?;
    }
    write!(out, "{BUNDLE}{commit} HEAD\n\n").map_err(failed)?;
    if let Some(mut from) = pack.stdout.take() {
        std::io::copy(&mut from, out).map_err(failed)?;
    }
    out.flush().map_err(failed)?;
    if pack.wait().is_ok_and(|s| s.success()) { Ok(()) } else { Err("system: git cannot write the history of /etc (what it says is above)".into()) }
}

// --- the three ---------------------------------------------------------------------------------

struct Row {
    name: &'static str,
    url: Option<String>,
    /// Commits the remote does not have, and commits of the remote that are not here. `None`: not known.
    new: Option<(usize, usize)>,
    /// What else there is to say.
    more: String,
}

impl Row {
    fn text(&self) -> String {
        let of = match (&self.url, self.new) {
            (None, _) => "no remote".to_string(),
            (Some(url), None) => format!("{}  nothing was sent or fetched yet", masked(url)),
            (Some(url), Some((0, 0))) => format!("{}  the same, when it was last asked", masked(url)),
            (Some(url), Some((here, there))) => format!("{}  commits only here: {here}, only there: {there}, when it was last asked", masked(url)),
        };
        format!("{:<7} {of}{}{}", self.name, if self.more.is_empty() { "" } else { "; " }, self.more)
    }
    fn json(&self) -> String {
        let n = |of: Option<usize>| of.map_or("null".to_string(), |n| n.to_string());
        let url = self.url.as_ref().map_or("null".to_string(), |u| json_string(&masked(u)));
        format!("{{\"name\":\"{}\",\"address\":{url},\"only_here\":{},\"only_there\":{},\"message\":{}}}", self.name, n(self.new.map(|n| n.0)), n(self.new.map(|n| n.1)), json_string(&self.more))
    }
}

/// A file of `config` in git: whether it is a program, and its content.
type Entry = (bool, String);
type Files = BTreeMap<String, Entry>;

struct Place {
    home: PathBuf,
    /// The product's id, which names its directory in the home.
    id: String,
}

impl Place {
    fn dir(&self, name: &str) -> PathBuf {
        match name {
            "vault" => self.home.join(".passage/store/.git"),
            _ => self.home.join(".local/share").join(&self.id).join(format!("remote/{name}.git")),
        }
    }

    /// Git on one of the three, as the person: with the person's own configuration, so with the
    /// login it has. The credential helper of the vault (T09.16) is one line of that configuration,
    /// and nothing here has to know of it.
    fn command(&self, name: &str) -> Command {
        let mut c = Command::new("git");
        for (var, _) in std::env::vars_os().filter(|(v, _)| v.to_string_lossy().starts_with("GIT_") && !v.to_string_lossy().starts_with("GIT_SSL") && !v.to_string_lossy().starts_with("GIT_CONFIG") && v != "GIT_ASKPASS" && v != "GIT_SSH" && v != "GIT_SSH_COMMAND") {
            c.env_remove(var);
        }
        // What is sent is the object itself, not what `git replace` shows in its place.
        c.env("GIT_NO_REPLACE_OBJECTS", "1");
        c.env("LC_ALL", "C").current_dir(&self.home).arg("--git-dir").arg(self.dir(name));
        c.args(["-c", "user.name=rang remote", "-c", "user.email=remote@localhost", "-c", "transfer.fsckObjects=true"]);
        c
    }

    fn git(&self, name: &str, args: &[&str]) -> Result<Vec<u8>, Fail> {
        self.fed(name, args, Vec::new())
    }

    fn fed(&self, name: &str, args: &[&str], input: Vec<u8>) -> Result<Vec<u8>, Fail> {
        let failed = |e: std::io::Error| (1, format!("git: {e}"));
        let mut child = self.command(name).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(failed)?;
        if let Some(mut to) = child.stdin.take() {
            std::thread::spawn(move || to.write_all(&input));
        }
        let done = child.wait_with_output().map_err(failed)?;
        if done.status.success() { Ok(done.stdout) } else { no(format!("{name}: git {}: {}", args[0], String::from_utf8_lossy(&done.stderr).trim().replace(|c: char| c.is_control() && c != '\n', "?"))) }
    }

    fn word(&self, name: &str, args: &[&str]) -> Result<String, Fail> {
        self.git(name, args).map(|out| String::from_utf8_lossy(&out).trim().to_string())
    }

    /// The commit a name stands for, if there is one.
    fn commit_of(&self, name: &str, of: &str) -> Option<String> {
        self.word(name, &["rev-parse", "-q", "--verify", &format!("{of}^{{commit}}")]).ok()
    }

    /// The repository, made if it is not there, and closed to others while this runs.
    fn open(&self, name: &str) -> Result<File, Fail> {
        let dir = self.dir(name);
        if !dir.join("HEAD").exists() {
            DirBuilder::new().recursive(true).mode(0o700).create(&dir).map_err(at(&dir))?;
            self.git(name, &["init", "-q", "--bare", "-b", "main"])?;
        }
        let lock = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(dir.join("rang.lock")).map_err(at(&dir))?;
        for _ in 0..50 {
            if lock.try_lock().is_ok() {
                return Ok(lock);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        no(format!("{name}: another rang remote is at work"))
    }

    /// The address git uses, with what the person's configuration makes of it.
    fn url(&self, name: &str, push: bool) -> Option<String> {
        self.word(name, if push { &["remote", "get-url", "--push", "--all", "origin"] } else { &["remote", "get-url", "origin"] }).ok().filter(|u| !u.is_empty())
    }

    fn set(&self, name: &str, url: &str, said: &mut Vec<String>) -> Result<(), Fail> {
        if url != "none" {
            address(url).map_err(|e| (2, e))?;
        }
        let _lock;
        if name != "vault" {
            _lock = self.open(name)?;
        } else if !self.dir("vault").exists() {
            if url == "none" {
                return Ok(());
            }
            Vault::of(&self.home).for_the_key()?;
        }
        if self.git(name, &["remote", "get-url", "origin"]).is_ok() {
            // With what is known of the old one.
            self.git(name, &["remote", "remove", "origin"])?;
        }
        if url == "none" {
            said.push(format!("{name} has no remote any more"));
            return Ok(());
        }
        self.git(name, &["remote", "add", "origin", url])?;
        said.push(format!("{name} is kept at {url}; nothing was sent yet: rang remote push {name}, or pull"));
        Ok(())
    }

    fn status(&self) -> Vec<Row> {
        NAMES.iter().map(|name| {
            let url = self.url(name, false);
            let count = |range: String| self.word(name, &["rev-list", "--count", &range]).ok()?.parse::<usize>().ok();
            let new = self.commit_of(name, THERE).and_then(|_| {
                let here = if *name == "vault" { "HEAD" } else { MAIN };
                self.commit_of(name, here).map_or_else(|| Some((0, count(THERE.into())?)), |_| Some((count(format!("{THERE}..{here}"))?, count(format!("{here}..{THERE}"))?)))
            });
            let more = match *name {
                "system" => match self.word(name, &["log", "-1", "--format=%h of %cs", MAIN]) {
                    Ok(last) => format!("the last commit root gave out: {last}; only root can see whether there are newer ones"),
                    Err(_) => String::new(),
                },
                "config" => {
                    let files = self.files(MAIN).unwrap_or_default();
                    let is = |same: &dyn Fn(&Result<Option<(bool, Vec<u8>)>, Fail>, &Entry) -> bool| files.iter().filter(|(p, e)| same(&self.here(p), e)).map(|(p, _)| shown(p)).collect::<Vec<_>>();
                    let changed = is(&|here, e| here.as_ref().is_ok_and(|h| h.as_ref().is_some_and(|h| !self.is(h, e))));
                    let gone = is(&|here, _| !matches!(here, Ok(Some(_))));
                    let list = |what: &str, of: Vec<String>| if of.is_empty() { String::new() } else { format!("; {what}: {}", of.join(" ")) };
                    format!("{} files{}{}", files.len(), list("changed since", changed), list("not there", gone))
                }
                _ if self.dir(name).exists() => String::new(),
                _ => "there is no vault".into(),
            };
            Row { name, url, new, more }
        }).collect()
    }

    /// `push` and `pull`, for those that were named, or for all that have a remote.
    fn each(&self, push: bool, names: &[&str], which: &[(&str, bool)], yes: bool, said: &mut Vec<String>) -> Result<(), Fail> {
        let all: Vec<&str> = NAMES.iter().copied().filter(|n| if names.is_empty() { self.url(n, false).is_some() } else { names.contains(n) }).collect();
        if all.is_empty() {
            return no("none of the three has a remote: rang remote set system|config|vault <address>");
        }
        if !which.is_empty() && !all.contains(&"config") {
            return Err((2, "--theirs and --mine are for pull config".into()));
        }
        let mut failed = Vec::new();
        for name in all {
            let done = self.reach(name).and_then(|()| match (name, push) {
                ("vault", _) => Vault::of(&self.home).exchange(push).map(|s| said.extend(s.lines().map(|l| format!("vault: {l}")))),
                (_, true) => self.push(name, said),
                ("system", false) => self.show_system(said),
                (_, false) => self.pull_config(which, yes, said),
            });
            if let Err((_, e)) = done {
                failed.push(e);
            }
        }
        if failed.is_empty() { Ok(()) } else { no(failed.join("\nrang remote: ")) }
    }

    /// An error unless there is one address each way, of a kind that is taken.
    fn reach(&self, name: &str) -> Result<(), Fail> {
        for push in [false, true] {
            let Some(url) = self.url(name, push) else { return no(format!("{name} has no remote: rang remote set {name} <address>")) };
            address(&url).map_err(|e| (1, if url.contains('\n') { format!("{name}: git has more than one address to push to: rang remote set {name} <address>") } else { format!("{name}: {e}") }))?;
        }
        Ok(())
    }

    fn push(&self, name: &str, said: &mut Vec<String>) -> Result<(), Fail> {
        let _lock = self.open(name)?;
        // What was looked through is what is sent: by its id.
        let mut commit = if name == "config" {
            self.settle(said)?;
            let Some(commit) = self.commit_of(name, MAIN) else { return no("config: no file is kept: rang remote add <file>") };
            let found = tokens::in_history(&|| self.command(name), &commit).map_err(|e| (1, format!("config: {e}")))?;
            if !found.is_empty() {
                return no(format!("config: its history has secrets in it:\n  {}\nnothing was sent. Change them where they are used. To start again without them, move {} away and add the files anew", found.join("\n  "), self.dir(name).display()));
            }
            commit
        } else {
            String::new()
        };
        may_send(name, &self.url(name, true).unwrap_or_default())?;
        if name == "system" {
            commit = self.take_system()?;
            self.may_show(Path::new("/etc"), &commit)?;
        }
        if let Err((code, e)) = self.git(name, &["push", "-q", "--no-follow-tags", "origin", &format!("{commit}:{MAIN}")]) {
            let hint = match name {
                _ if !e.contains("[rejected]") => "",
                "system" => "\nthe remote has commits this /etc does not have: another machine's, or its history was written anew. Nothing is forced: give this machine a remote of its own",
                _ => "\nthe remote has something new: rang remote pull config, then again",
            };
            return Err((code, format!("{e}{hint}")));
        }
        said.push(format!("{name}: the remote has all of it"));
        Ok(())
    }

    /// Has root write the history of /etc into a file here, and takes it in: its last commit.
    fn take_system(&self) -> Result<String, Fail> {
        let path = self.dir("system").join("etc.bundle");
        let _ = std::fs::remove_file(&path);
        let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(at(&path))?;
        // doas asks for the password on the terminal, by itself.
        let done = Command::new("doas").arg(pkg::HELPER).arg("etc-bundle").current_dir("/").stdout(file).status();
        let taken = match done {
            Ok(s) if s.success() => self.take_in(&path),
            Ok(_) => no("system: root did not give the history of /etc (why is above); nothing was sent"),
            Err(e) => no(format!("system: doas: {e}; nothing was sent")),
        };
        let _ = std::fs::remove_file(&path);
        taken
    }

    /// The commit root looked at, which is the one its file names, once all of it is here.
    fn take_in(&self, bundle: &Path) -> Result<String, Fail> {
        let mut top = Vec::new();
        File::open(bundle).and_then(|f| f.take(200).read_to_end(&mut top)).map_err(at(bundle))?;
        let top = String::from_utf8_lossy(&top);
        let Some((commit, _)) = top.strip_prefix(BUNDLE).and_then(|t| t.split_once(" HEAD\n\n")) else { return no("system: what root gave is not the history of /etc; nothing was sent") };
        self.git("system", &["fetch", "-q", "--no-tags", &bundle.to_string_lossy(), &format!("+HEAD:{MAIN}")])?;
        Ok(commit.into())
    }

    /// The last known commit of the remote, if every address that is pushed to has just that one now.
    /// What was sent to another place, or to a repository that was made anew, was not sent there.
    fn still_there(&self) -> Option<String> {
        let there = self.commit_of("system", THERE)?;
        // Git goes to the addresses of a push, and says of each whether there is anything to do.
        let said = self.word("system", &["push", "--dry-run", "--no-verify", "--porcelain", "-v", "origin", &format!("{there}:{MAIN}")]).ok()?;
        let lines = |start: &str| said.lines().filter(|l| l.starts_with(start)).count();
        (lines("To ") > 0 && lines("To ") == lines("=\t")).then_some(there)
    }

    /// The question before a file goes out that is closed to this account in /etc: a password in it
    /// has no form `tokens` could know, and the mode of the file is the one sign of it.
    fn may_show(&self, etc: &Path, commit: &str) -> Result<(), Fail> {
        let there = self.still_there();
        let (closed, gone) = self.closed(etc, commit, there.as_deref())?;
        let mut what: Vec<String> = Vec::new();
        if !closed.is_empty() {
            what.push(format!("these files are sent for the first time, and your account cannot read them in /etc:\n  {}", closed.join("\n  ")));
        }
        if !gone.is_empty() {
            // After the first push it is one or two, and a name says more than a number.
            let which = if gone.len() <= 10 { format!("\n  {}\n", gone.join("\n  ")) } else { format!(" {}. ", gone.len()) };
            let range = if there.is_some() { "origin/main..main" } else { "main" };
            what.push(format!("files that were removed since are in the commits that are sent:{which}Nobody can tell any more who could read them; git --git-dir {} log --name-only {range} shows them", self.dir("system").display()));
        }
        if what.is_empty() {
            return Ok(());
        }
        agreed("system", &format!("system: {}\nWhoever reads the remote can read them, with every password in them, and what was sent cannot be taken back", what.join("\nand ")), "send them?")
    }

    /// The files of `commit` that this account cannot read below `etc`, or that are not there, and that
    /// `there`, the commit the remote has, does not have. And the files that only the commits before it
    /// have, of those that are still to be sent: they came and went.
    fn closed(&self, etc: &Path, commit: &str, there: Option<&str>) -> Result<(Vec<String>, Vec<String>), Fail> {
        let paths = |args: &[&str]| self.git("system", args).map(|out| out.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect::<BTreeSet<_>>());
        let sent = there.map_or(Ok(BTreeSet::new()), |there| paths(&["ls-tree", "-r", "-z", "--name-only", there]))?;
        let now = paths(&["ls-tree", "-r", "-z", "--name-only", commit])?;
        // Of a link git has where it goes, and that is all there is to read.
        let links = paths(&["ls-tree", "-r", "-z", commit])?;
        let links: BTreeSet<&[u8]> = links.iter().filter(|l| l.starts_with(b"120000 ")).filter_map(|l| l.splitn(2, |b| *b == b'\t').nth(1)).collect();
        let open = |name: &[u8]| {
            let path = etc.join(OsStr::from_bytes(name));
            path.symlink_metadata().is_ok_and(|m| if links.contains(name) { m.is_symlink() } else { m.is_file() && File::open(&path).is_ok() })
        };
        let range = there.map_or(commit.to_string(), |there| format!("{there}..{commit}"));
        let passed = paths(&["log", "--root", "-m", "--no-renames", "--format=", "--name-only", "-z", &range])?;
        let name = |p: &Vec<u8>| shown(&etc.join(OsStr::from_bytes(p)).to_string_lossy());
        Ok((now.difference(&sent).filter(|p| !open(p)).map(name).collect(), passed.iter().filter(|p| !now.contains(*p) && !sent.contains(*p)).map(name).collect()))
    }

    fn fetch(&self, name: &str) -> Result<Option<String>, Fail> {
        self.git(name, &["fetch", "-q", "--no-tags", "--prune", "origin", &format!("+refs/heads/*:{}*", THERE.trim_end_matches("main"))])?;
        Ok(self.commit_of(name, THERE))
    }

    /// Only shows: a system is made from it by an installation (T11.19), nothing of it goes into this /etc.
    fn show_system(&self, said: &mut Vec<String>) -> Result<(), Fail> {
        let _lock = self.open("system")?;
        if self.fetch("system")?.is_none() {
            said.push("system: the remote is empty".into());
            return Ok(());
        }
        let not_here = if self.commit_of("system", MAIN).is_some() { format!("{MAIN}..{THERE}") } else { THERE.into() };
        let log = self.word("system", &["log", "--format=%h %cs %s", &not_here])?;
        let lines: Vec<String> = log.lines().map(shown).collect();
        said.push(format!("system: the remote is fetched; commits that were not sent from here: {}. Nothing in /etc was changed", lines.len()));
        said.extend(lines.iter().take(10).map(|l| format!("  {l}")));
        said.extend((lines.len() > 10).then(|| format!("  and {} older ones", lines.len() - 10)));
        Ok(())
    }

    // --- config: files of the home -------------------------------------------------------------

    /// A file the person named, as `config` names it: from the home on.
    fn named(&self, file: &str) -> Result<String, Fail> {
        let path = std::path::absolute(file).map_err(at(Path::new(file)))?;
        let Some(name) = path.strip_prefix(&self.home).ok().and_then(Path::to_str) else { return no(format!("{} is not in the home", shown(file))) };
        self.fine(name)?;
        Ok(name.into())
    }

    /// An error if a file of this name has no place in `config`, whoever named it.
    fn fine(&self, name: &str) -> Result<(), Fail> {
        let part = |p: &str| !p.is_empty() && p != "." && p != ".." && !p.eq_ignore_ascii_case(".git");
        if !name.split('/').all(part) || name.chars().any(char::is_control) {
            return no(format!("{} cannot be kept: not a plain name of a file in the home, or part of a git repository", shown(name)));
        }
        if [".passage/", &format!(".local/share/{}/", self.id)].iter().any(|own| name.starts_with(own)) {
            return no(format!("{} belongs to the vault or to rang itself", shown(name)));
        }
        Ok(())
    }

    /// A file of the home as it is now: whether it is a program, and its content. Never through a link.
    fn here(&self, name: &str) -> Result<Option<(bool, Vec<u8>)>, Fail> {
        let mut path = self.home.clone();
        for part in name.split('/') {
            path.push(part);
            match path.symlink_metadata() {
                Ok(m) if m.is_symlink() => return no(format!("{} is a link: only files are kept, and no link is followed", shown(&path.to_string_lossy()))),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(at(&path)(e)),
            }
        }
        if !path.is_file() {
            return no(format!("{} is not a file: name the files one by one", shown(&path.to_string_lossy())));
        }
        let mut bytes = Vec::new();
        let f = File::open(&path).map_err(at(&path))?;
        let mode = f.metadata().map_err(at(&path))?.permissions().mode();
        f.take(MOST as u64 + 1).read_to_end(&mut bytes).map_err(at(&path))?;
        if bytes.len() > MOST { no(format!("{} has more than {} KiB", shown(&path.to_string_lossy()), MOST >> 10)) } else { Ok(Some((mode & 0o100 != 0, bytes))) }
    }

    /// Whether the file is that entry. Git names a content by its hash.
    fn is(&self, here: &(bool, Vec<u8>), entry: &Entry) -> bool {
        here.0 == entry.0 && self.fed("config", &["hash-object", "--stdin"], here.1.clone()).is_ok_and(|id| String::from_utf8_lossy(&id).trim() == entry.1)
    }

    /// Puts the file into git, unless there is a secret in it.
    fn keep(&self, name: &str, here: (bool, Vec<u8>)) -> Result<Entry, Fail> {
        if let Some((line, what)) = tokens::find(&here.1) {
            return no(format!("config: {} has {what} in line {line}: it is not kept. Secrets are for rang vault", shown(name)));
        }
        let id = self.fed("config", &["hash-object", "-w", "--stdin"], here.1)?;
        Ok((here.0, String::from_utf8_lossy(&id).trim().into()))
    }

    /// The files of a commit; none if there is no such commit. Whatever is no plain file is an error.
    fn files(&self, commit: &str) -> Result<Files, Fail> {
        if self.commit_of("config", commit).is_none() {
            return Ok(Files::new());
        }
        let out = self.git("config", &["ls-tree", "-r", "-l", "-z", commit])?;
        let out = String::from_utf8(out).map_err(|_| (1, "config: a name in the repository is not UTF-8".to_string()))?;
        out.split_terminator('\0').map(|l| {
            let (what, name) = l.split_once('\t').unwrap_or((l, ""));
            self.fine(name)?;
            match what.split_whitespace().collect::<Vec<_>>()[..] {
                [_, "blob", _, size] if size.parse::<usize>().map_or(true, |n| n > MOST) => no(format!("config: {} in the repository has more than {} KiB: nothing is taken from it", shown(name), MOST >> 10)),
                [mode @ ("100644" | "100755"), "blob", id, _] => Ok((name.to_string(), (mode == "100755", id.to_string()))),
                _ => no(format!("config: {} in the repository is a link or no file: nothing is taken from it", shown(name))),
            }
        }).collect()
    }

    /// Makes `files` the last commit, after those of `parents`.
    fn commit(&self, files: &Files, parents: &[String], message: &str) -> Result<(), Fail> {
        let list: String = files.iter().map(|(name, (exec, id))| format!("{} {id}\t{name}\0", if *exec { "100755" } else { "100644" })).collect();
        self.git("config", &["read-tree", "--empty"])?;
        self.fed("config", &["update-index", "-z", "--index-info"], list.into_bytes())?;
        let tree = self.word("config", &["write-tree"])?;
        let of: Vec<&str> = parents.iter().flat_map(|p| ["-p", p]).collect();
        let new = self.word("config", &[&["commit-tree", "-m", message][..], &of, &[&tree]].concat())?;
        self.git("config", &["update-ref", MAIN, &new]).map(drop)
    }

    /// Commits what was changed in the files that are kept. One that is not there stays in git.
    fn settle(&self, said: &mut Vec<String>) -> Result<Files, Fail> {
        let was = self.files(MAIN)?;
        let mut now = was.clone();
        for (name, entry) in &was {
            let or_not = |(code, e): Fail| (code, format!("{e}. To keep it no longer: rang remote rm"));
            match self.here(name).map_err(or_not)? {
                Some(here) if !self.is(&here, entry) => drop(now.insert(name.clone(), self.keep(name, here).map_err(or_not)?)),
                Some(_) => {}
                None => said.push(format!("config: {} is not there any more. It is still kept: rang remote rm, or pull to have it back", shown(name))),
            }
        }
        if now != was {
            self.commit(&now, &self.commit_of("config", MAIN).into_iter().collect::<Vec<_>>(), "changed")?;
        }
        Ok(now)
    }

    fn add(&self, names: &[&str], said: &mut Vec<String>) -> Result<(), Fail> {
        let _lock = self.open("config")?;
        let was = self.files(MAIN)?;
        let mut now = was.clone();
        for file in names {
            let name = self.named(file)?;
            let Some(here) = self.here(&name)? else { return no(format!("there is no file {}", shown(file))) };
            now.insert(name.clone(), self.keep(&name, here)?);
            said.push(format!("config: {} is kept", shown(&name)));
        }
        if now != was {
            self.commit(&now, &self.commit_of("config", MAIN).into_iter().collect::<Vec<_>>(), "add")?;
        }
        Ok(())
    }

    fn rm(&self, names: &[&str], said: &mut Vec<String>) -> Result<(), Fail> {
        let _lock = self.open("config")?;
        let mut now = self.files(MAIN)?;
        for file in names {
            let name = self.named(file)?;
            if now.remove(&name).is_none() {
                return no(format!("{} is not kept", shown(file)));
            }
            said.push(format!("config: {} is not kept any more; the file stays, and git has what it was", shown(&name)));
        }
        self.commit(&now, &self.commit_of("config", MAIN).into_iter().collect::<Vec<_>>(), "remove")
    }

    /// Brings in what the remote has. A file is taken whole: from the side that changed it. One that
    /// was changed on both, or that is here and was never kept, is a question for the person, and
    /// as long as one is open nothing is written at all.
    fn pull_config(&self, which: &[(&str, bool)], yes_: bool, said: &mut Vec<String>) -> Result<(), Fail> {
        let _lock = self.open("config")?;
        let which: BTreeMap<String, bool> = which.iter().map(|(f, theirs)| Ok((self.named(f)?, *theirs))).collect::<Result<_, Fail>>()?;
        let ours = self.settle(&mut Vec::new())?;
        let Some(there) = self.fetch("config")? else {
            said.push("config: the remote is empty".into());
            return Ok(());
        };
        let head = self.commit_of("config", MAIN);
        let theirs = self.files(THERE)?;
        let base = match &head {
            Some(head) => self.word("config", &["merge-base", head, &there]).map_or(Ok(Files::new()), |b| self.files(&b))?,
            None => Files::new(),
        };
        let (mut want, mut write, mut open) = (ours.clone(), BTreeMap::new(), Vec::new());
        let names: BTreeSet<&String> = ours.keys().chain(theirs.keys()).collect();
        for name in names {
            let (our, their, old) = (ours.get(name), theirs.get(name), base.get(name));
            let here = self.here(name)?;
            // Not kept here, but there is one.
            let stray = here.as_ref().filter(|h| our.is_none() && their.is_some_and(|t| !self.is(h, t)));
            let new = if our == their || their == old {
                our
            } else if our == old && stray.is_none() {
                their
            } else {
                match which.get(name) {
                    Some(true) => their,
                    Some(false) => {
                        if let Some(stray) = stray {
                            want.insert(name.clone(), self.keep(name, stray.clone())?);
                        }
                        continue;
                    }
                    None => {
                        open.push(match (our, their) {
                            (_, None) => format!("~/{}: changed here, and not kept any more there", shown(name)),
                            (None, _) if stray.is_none() => format!("~/{}: not kept any more here, and changed there", shown(name)),
                            _ => format!("~/{}: another one here than there", shown(name)),
                        });
                        continue;
                    }
                }
            };
            match new {
                Some(entry) => {
                    want.insert(name.clone(), entry.clone());
                    if !here.as_ref().is_some_and(|h| self.is(h, entry)) {
                        write.insert(name.clone(), (entry.clone(), here));
                    }
                }
                None => {
                    if want.remove(name).is_some() {
                        said.push(format!("config: ~/{} is not kept any more there; the file stays here", shown(name)));
                    }
                }
            }
        }
        if !open.is_empty() {
            return no(format!("config: which one is right?\n  {}\nnothing was written. Again with --mine <file> or --theirs <file> for each; the other one stays in git, or is put aside", open.join("\n  ")));
        }
        if !write.is_empty() {
            let list: Vec<String> = write.iter().map(|(name, (_, here))| format!("  ~/{}{}", shown(name), if here.is_some() { " (in place of the one here)" } else { "" })).collect();
            if !yes_ {
                if !std::io::stdin().is_terminal() {
                    return no(format!("config: these files would be written:\n{}\nThere is no terminal to ask on: --yes", list.join("\n")));
                }
                eprint!("rang remote: config: these files are written:\n{}\nrang remote: proceed? [y/N] ", list.join("\n"));
                if !yes() {
                    return no("config: nothing was written");
                }
            }
            // The files first: stopped here, the next pull finds them as they are there, and goes on.
            for (name, (entry, here)) in &write {
                self.write(name, entry, here.as_ref(), ours.contains_key(name), said)?;
            }
            said.push(format!("config: {} written:\n{}", write.len(), list.join("\n")));
        }
        if want == theirs && head.as_ref().is_none_or(|h| self.git("config", &["merge-base", "--is-ancestor", h, &there]).is_ok()) {
            self.git("config", &["update-ref", MAIN, &there])?;
        } else if head.as_ref().is_none_or(|h| self.git("config", &["merge-base", "--is-ancestor", &there, h]).is_err()) {
            self.commit(&want, &head.into_iter().chain([there]).collect::<Vec<_>>(), "pull")?;
        }
        said.push("config: all of the remote is here".into());
        Ok(())
    }

    /// Writes a file of the home: `was` is what is there, and still has to be. If git does not have
    /// that (`kept`), it is put aside first.
    fn write(&self, name: &str, entry: &Entry, was: Option<&(bool, Vec<u8>)>, kept: bool, said: &mut Vec<String>) -> Result<(), Fail> {
        let bytes = self.git("config", &["cat-file", "blob", &entry.1])?;
        if self.here(name)?.as_ref() != was {
            return no(format!("config: ~/{} was changed meanwhile; it and those after it were not written", shown(name)));
        }
        if let Some((_, old)) = was.filter(|_| !kept) {
            let id = self.fed("config", &["hash-object", "--stdin"], old.clone())?;
            let aside = self.dir("config").with_file_name("replaced").join(String::from_utf8_lossy(&id).trim()).join(name);
            put(&aside, old, 0o600)?;
            said.push(format!("config: the ~/{} that was here is now {}", shown(name), aside.display()));
        }
        let path = self.home.join(name);
        // Git knows whether it is a program, and no more: a new file is the person's alone.
        let mode = path.metadata().map_or(0o600, |m| m.permissions().mode() & 0o666);
        put(&path, &bytes, if entry.0 { mode | (mode & 0o444) >> 2 } else { mode })
    }
}

/// Puts a file in its place, whole, and on the disk when this returns.
fn put(path: &Path, bytes: &[u8], mode: u32) -> Result<(), Fail> {
    let dir = path.parent().unwrap_or(Path::new("/"));
    let new = dir.join(format!(".rang-remote.{}", std::process::id()));
    let write = || {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        let _ = std::fs::remove_file(&new);
        let mut f = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
        f.write_all(bytes)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        f.sync_all()?;
        std::fs::rename(&new, path)?;
        File::open(dir)?.sync_all()
    };
    write().map_err(at(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::tests::made;

    /// The build container has no git: these tests say there that they were skipped, and
    /// test/remote.sh does the same on an installed disk.
    fn no_git(test: &str) -> bool {
        let none = Command::new("git").arg("--version").output().is_err();
        let _ = writeln!(std::io::stderr(), "remote test {test}: {}", if none { "SKIPPED, no git" } else { "ran, with git" });
        none
    }
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("remote-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    /// A home whose `config` has its remote in `<dir>/remote`.
    fn home(dir: &Path, name: &str) -> Place {
        let place = Place { home: dir.join(name), id: "os".into() };
        std::fs::create_dir_all(&place.home).unwrap();
        if !dir.join("remote").exists() {
            assert!(Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(dir.join("remote")).status().unwrap().success());
        }
        place.set("config", dir.join("remote").to_str().unwrap(), &mut Vec::new()).unwrap();
        place
    }
    impl Place {
        fn has(&self, name: &str, text: &str) {
            let path = self.home.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.home.join(name)).unwrap_or_default()
        }
        fn kept(&self, name: &str, text: &str) {
            self.has(name, text);
            self.add(&[self.home.join(name).to_str().unwrap()], &mut Vec::new()).unwrap();
        }
        fn does(&self, push: bool, which: &[(&str, bool)]) -> Result<String, Fail> {
            let which: Vec<(String, bool)> = which.iter().map(|(f, t)| (self.home.join(f).to_string_lossy().into_owned(), *t)).collect();
            let which: Vec<(&str, bool)> = which.iter().map(|(f, t)| (f.as_str(), *t)).collect();
            let mut said = Vec::new();
            self.each(push, &["config"], &which, true, &mut said).map(|()| said.join("\n"))
        }
    }

    #[test]
    fn an_address_is_of_a_known_kind_and_has_no_login_in_it() {
        assert_eq!(address("/run/media/stick/config.git"), Ok(Address::Path));
        assert_eq!(address("https://example.org/me/config.git"), Ok(Address::Https));
        for (url, host, web) in [
            ("git@example.org:me/x.git", "example.org", "me/x.git"),
            ("nas:/srv/x", "nas", "srv/x"),
            ("ssh://me@example.org:2222/srv/x", "example.org", "srv/x"),
            ("ssh://example.org/x", "example.org", "x"),
        ] {
            assert_eq!(address(url), Ok(Address::Ssh { host: host.into(), web: web.into() }), "{url}");
        }
        let token = made("ghp_", 36);
        for url in ["https://me:pw@example.org/x", "https://pw@example.org/x", "https://example.org/x?private_token=pw", "ssh://me:pw@example.org/x", "me:pw@example.org:x", &format!("https://example.org/{token}/x"), &format!("{token}@example.org:x")] {
            assert_eq!(address(url), Err(LOGIN_IN_IT.into()), "{url}");
            assert!(!masked(url).contains("pw") && !masked(url).contains(&token));
        }
        for url in ["", "x", "x/y", "../x", "http://example.org/x", "git://example.org/x", "file:///x", "ext::sh -c id", "ext::id", "-oProxyCommand=id:x", "ssh://-oProxyCommand=id/x", "a@-oProxyCommand=id:x", "https://example.org", "https:///x", "https://example.org/a b", "https://example.org/a\nhttps://example.org/b", "example.org:"] {
            assert!(address(url).is_err(), "{url}");
        }
    }

    #[test]
    fn only_a_no_of_the_server_counts_as_a_no() {
        let login = "fatal: could not read Username for 'https://example.org': terminal prompts disabled\n";
        assert_eq!(over_https(true, ""), Readers::Anyone);
        for said in [login, "fatal: repository 'https://example.org/x/' not found\n", "fatal: unable to access 'https://example.org/x/': The requested URL returned error: 403\n"] {
            assert_eq!(over_https(false, said), Readers::Login, "{said}");
        }
        let down = "fatal: unable to access 'https://example.org/x/': Could not connect to server\n";
        for said in [down, "", "fatal: unable to access 'https://example.org/x/': SSL certificate problem: self-signed certificate\n", "fatal: unable to access 'https://example.org/x/': The requested URL returned error: 500\n", "fatal: https://example.org/x/info/refs not valid: is this a git repository?\n"] {
            assert!(matches!(over_https(false, said), Readers::Unknown(_)), "{said}");
        }
        let denied = "git@example.org: Permission denied (publickey).\nfatal: Could not read from remote repository.\n";
        assert_eq!(over_ssh(true, ""), Readers::Anyone);
        assert_eq!(over_ssh(false, denied), Readers::Login);
        assert!(matches!(over_ssh(false, "Host key verification failed.\n"), Readers::Unknown(_)));
        // With both: open in one way is open, and no web server at all is no way.
        let unknown = || Readers::Unknown("x".into());
        assert_eq!(both(Readers::Login, Readers::Anyone, ""), Readers::Anyone);
        assert_eq!(both(unknown(), Readers::Anyone, ""), Readers::Anyone);
        assert_eq!(both(Readers::Login, Readers::Login, login), Readers::Login);
        assert_eq!(both(Readers::Login, unknown(), down), Readers::Login);
        assert_eq!(both(Readers::Login, unknown(), "timed out"), unknown());
        assert_eq!(both(unknown(), Readers::Login, login), unknown());
    }

    #[test]
    fn only_a_plain_file_of_the_home_is_kept_and_none_with_a_secret() {
        if no_git("only_a_plain_file") {
            return;
        }
        let d = dir("add");
        let a = home(&d, "a");
        a.kept(".config/x", "one\n");
        assert_eq!(a.files(MAIN).unwrap().keys().collect::<Vec<_>>(), [".config/x"]);
        let token = made("glpat-", 20);
        a.has("token", &format!("a\nkey={token}\n"));
        a.has("dir/.git/config", "x");
        a.has(".passage/store/x.age", "x");
        a.has(".local/share/os/x", "x");
        a.has("a\nb", "x");
        a.has("big", &"x".repeat(MOST + 1));
        std::fs::write(d.join("outside"), "x").unwrap();
        std::os::unix::fs::symlink(d.join("outside"), a.home.join("link")).unwrap();
        std::os::unix::fs::symlink(a.home.join(".config"), a.home.join("way")).unwrap();
        for (file, why) in [("token", "token has a GitLab token in line 2"), ("dir", "one by one"), ("dir/.git/config", "git repository"), (".passage/store/x.age", "the vault"), (".local/share/os/x", "rang itself"), ("a\nb", "plain name"), ("big", "1024 KiB"), ("link", "is a link"), ("way/x", "is a link"), ("none", "no file"), ("../outside", "plain name")] {
            let e = a.add(&[a.home.join(file).to_str().unwrap()], &mut Vec::new()).unwrap_err().1;
            assert!(e.contains(why) && !e.contains(&token), "{file}: {e}");
        }
        assert!(a.add(&[d.join("outside").to_str().unwrap()], &mut Vec::new()).unwrap_err().1.contains("not in the home"));
        // One that gets a secret later stops the push, and so does one that only an old commit has.
        a.has(".config/x", &token);
        let e = a.does(true, &[]).unwrap_err().1;
        assert!(e.contains(".config/x has a GitLab token in line 1") && !e.contains(&token), "{e}");
        a.has(".config/x", "one\n");
        let id = String::from_utf8(a.fed("config", &["hash-object", "-w", "--stdin"], format!("\n{token}").into_bytes()).unwrap()).unwrap();
        let mut files = a.files(MAIN).unwrap();
        let head = |a: &Place| vec![a.commit_of("config", MAIN).unwrap()];
        files.insert("old".into(), (false, id.trim().into()));
        a.commit(&files, &head(&a), "in").unwrap();
        files.remove("old");
        a.commit(&files, &head(&a), "out").unwrap();
        let e = a.does(true, &[]).unwrap_err().1;
        assert!(e.contains("old has a GitLab token in line 2 (commit ") && !e.contains(&token), "{e}");
        assert!(a.commit_of("config", THERE).is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_file_that_differs_here_and_there_is_never_replaced_unasked() {
        if no_git("a_file_that_differs") {
            return;
        }
        let d = dir("pull");
        let (a, b) = (home(&d, "a"), home(&d, "b"));
        let same = |p: &Place| p.commit_of("config", MAIN) == p.commit_of("config", THERE);
        for f in ["here", "there", "both", "stray", "gone"] {
            a.kept(f, "1\n");
        }
        std::fs::set_permissions(a.home.join("there"), std::fs::Permissions::from_mode(0o755)).unwrap();
        a.does(true, &[]).unwrap();
        assert!(same(&a));
        // A machine with another file of that name: nothing at all is written.
        b.has("stray", "mine\n");
        let e = b.does(false, &[]).unwrap_err().1;
        assert!(e.contains("~/stray: another one here than there") && b.read("both").is_empty() && b.read("stray") == "mine\n", "{e}");
        let said = b.does(false, &[("stray", true)]).unwrap();
        let aside = said.lines().find_map(|l| l.strip_prefix("config: the ~/stray that was here is now ")).unwrap();
        assert_eq!((std::fs::read_to_string(aside).unwrap(), b.read("stray"), b.read("there")), ("mine\n".into(), "1\n".into(), "1\n".into()));
        let mode = |f: &str| b.home.join(f).metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode("there"), mode("here"), same(&b)), (0o700, 0o600, true));
        // Each side changes something of its own: both are kept.
        a.has("there", "2\n");
        a.has("both", "a\n");
        a.rm(&[a.home.join("gone").to_str().unwrap()], &mut Vec::new()).unwrap();
        a.does(true, &[]).unwrap();
        b.has("here", "2\n");
        b.has("both", "b\n");
        assert!(b.does(true, &[]).unwrap_err().1.contains("rang remote pull config"));
        let e = b.does(false, &[]).unwrap_err().1;
        assert!(e.contains("~/both") && !e.contains("~/here") && !e.contains("~/there") && b.read("there") == "1\n", "{e}");
        let said = b.does(false, &[("both", false)]).unwrap();
        assert!(said.contains("~/gone is not kept any more there; the file stays here"), "{said}");
        assert_eq!((b.read("here"), b.read("there"), b.read("both"), b.read("gone")), ("2\n".into(), "2\n".into(), "b\n".into(), "1\n".into()));
        b.does(true, &[]).unwrap();
        a.does(false, &[]).unwrap();
        assert_eq!((a.read("here"), a.read("both"), a.read("gone"), same(&a)), ("2\n".into(), "b\n".into(), "1\n".into(), true));
        assert!(!a.files(MAIN).unwrap().contains_key("gone"));
        // A file that is not there any more comes back.
        std::fs::remove_file(a.home.join("here")).unwrap();
        a.does(false, &[]).unwrap();
        assert_eq!(a.read("here"), "2\n");
        let rows = a.status();
        assert_eq!((rows[1].new, rows[1].more.as_str(), rows[0].url.is_none()), (Some((0, 0)), "4 files", true));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_secret_that_git_replace_hides_is_found() {
        if no_git("a_secret_that_git_replace_hides") {
            return;
        }
        let d = dir("replace");
        let a = home(&d, "a");
        a.kept("x", "x\n");
        let token = made("glpat-", 20);
        let blob = |text: &str| String::from_utf8(a.fed("config", &["hash-object", "-w", "--stdin"], text.into()).unwrap()).unwrap().trim().to_string();
        let (bad, good) = (blob(&token), blob("nothing\n"));
        a.commit(&[("x".to_string(), (false, bad.clone()))].into(), &[], "x").unwrap();
        a.git("config", &["replace", &bad, &good]).unwrap();
        let plain = Command::new("git").arg("--git-dir").arg(a.dir("config")).args(["cat-file", "blob", &bad]).output().unwrap();
        assert_eq!(plain.stdout, b"nothing\n");
        let found = tokens::in_history(&|| a.command("config"), MAIN).unwrap();
        assert!(found.len() == 1 && found[0].starts_with("x has a GitLab token in line 1"), "{found:?}");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_commit_that_comes_after_the_look_is_not_given_out() {
        if no_git("a_commit_that_comes_after") {
            return;
        }
        let d = dir("after");
        let (a, etc) = (home(&d, "a"), home(&d, "etc"));
        let git = || etc.command("config");
        etc.kept("x", "x\n");
        let looked_at = etc.commit_of("config", MAIN).unwrap();
        let token = made("glpat-", 20);
        // Git by hand, at the last moment before the history is written.
        let by_hand = |commit: &str| {
            assert_eq!(commit, looked_at);
            let id = String::from_utf8(etc.fed("config", &["hash-object", "-w", "--stdin"], token.clone().into()).unwrap()).unwrap();
            etc.commit(&[("secret".to_string(), (false, id.trim().to_string()))].into(), &[looked_at.clone()], "by hand").unwrap();
            Ok(vec![])
        };
        let mut out = Vec::new();
        give(&git, &by_hand, &mut out).unwrap();
        let later = etc.commit_of("config", MAIN).unwrap();
        assert_ne!(later, looked_at);
        let bundle = d.join("bundle");
        std::fs::write(&bundle, &out).unwrap();
        a.set("system", d.join("remote").to_str().unwrap(), &mut Vec::new()).unwrap();
        assert_eq!(a.take_in(&bundle).unwrap(), looked_at);
        assert_eq!((a.commit_of("system", MAIN), a.commit_of("system", &later)), (Some(looked_at), None));
        assert!(a.word("system", &["cat-file", "--batch-all-objects", "--batch-check"]).unwrap().lines().count() == 3);
        // The next look finds it, and then not a byte comes out; nor is half a file taken in.
        let mut out = Vec::new();
        let e = give(&git, &|_| Ok(vec![]), &mut out).unwrap_err();
        assert!(e.contains("/etc/secret has a GitLab token in line 1") && out.is_empty(), "{e}");
        assert!(give(&git, &|_| Ok(vec!["shadow: x".into()]), &mut out).is_err() && out.is_empty());
        std::fs::write(&bundle, "x").unwrap();
        assert!(a.take_in(&bundle).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Who runs the tests can be root, who reads everything: here a file is closed because it is not
    /// there, or is something else; test/remote.sh has the modes.
    #[test]
    fn a_file_of_etc_the_account_cannot_read_is_named_until_it_was_sent() {
        if no_git("a_file_of_etc") {
            return;
        }
        let d = dir("closed");
        let a = home(&d, "a");
        a.set("system", d.join("remote").to_str().unwrap(), &mut Vec::new()).unwrap();
        let etc = d.join("etc");
        std::fs::create_dir_all(etc.join("sub")).unwrap();
        std::fs::write(etc.join("open"), "x").unwrap();
        std::fs::create_dir(etc.join("a dir now")).unwrap();
        std::os::unix::fs::symlink("nowhere", etc.join("link")).unwrap();
        let mut last: Option<String> = None;
        let mut commit = |names: &[&str]| {
            let id = String::from_utf8(a.fed("system", &["hash-object", "-w", "--stdin"], b"x".to_vec()).unwrap()).unwrap();
            let list: String = names.iter().map(|n| format!("{} {}\t{n}\0", if *n == "link" { "120000" } else { "100644" }, id.trim())).collect();
            a.git("system", &["read-tree", "--empty"]).unwrap();
            a.fed("system", &["update-index", "-z", "--index-info"], list.into_bytes()).unwrap();
            let tree = a.word("system", &["write-tree"]).unwrap();
            let parent: Vec<&str> = last.iter().flat_map(|p| ["-p", p]).collect();
            let new = a.word("system", &[&["commit-tree", "-m", "x"][..], &parent, &[&tree]].concat()).unwrap();
            last = Some(new.clone());
            new
        };
        commit(&["open", "old", "sub/older"]);
        std::os::unix::fs::symlink("open", etc.join("a link now")).unwrap();
        let one = commit(&["open", "link", "sub/x", "a dir now", "a link now", "e\x1b[2J"]);
        let asked = |commit: &str| a.closed(&etc, commit, a.still_there().as_deref()).unwrap();
        let first = asked(&one);
        let (closed, gone) = first.clone();
        let named = |names: &[&str]| names.iter().map(|n| etc.join(n).to_string_lossy().into_owned()).collect::<Vec<_>>();
        assert_eq!((closed.len(), gone), (4, named(&["old", "sub/older"])), "{closed:?}");
        assert!(named(&["a dir now", "a link now", "sub/x"]).iter().all(|n| closed.contains(n)) && !closed.concat().contains('\x1b'), "{closed:?}");
        a.git("system", &["push", "-q", "origin", &format!("{one}:{MAIN}")]).unwrap();
        assert_eq!(asked(&one), (vec![], vec![]));
        a.may_show(&etc, &one).unwrap();
        let two = commit(&["open", "sub/x", "new"]);
        assert_eq!(asked(&two), (named(&["new"]), vec![]));
        // One that came and went since; `link`, which the remote has, went too and is no news.
        commit(&["open", "sub/x", "secret"]);
        let three = commit(&["open", "sub/x"]);
        assert_eq!(asked(&three), (vec![], named(&["new", "secret"])));
        // Another address, by hand, or one more: that place has nothing yet. Then the first one alone.
        let bare = |name: &str| assert!(Command::new("git").args(["init", "-q", "--bare", "-b", "main"]).arg(d.join(name)).status().unwrap().success());
        let to = |how: &[&str], name: &str| drop(a.git("system", &[&["remote", "set-url", "--push"][..], how, &["origin", d.join(name).to_str().unwrap()]].concat()).unwrap());
        bare("other");
        to(&[], "other");
        assert_eq!(asked(&one), first);
        to(&["--add"], "remote");
        assert_eq!(asked(&one), first);
        a.git("system", &["config", "--unset-all", "remote.origin.pushurl"]).unwrap();
        assert_eq!(asked(&one), (vec![], vec![]));
        // A repository that is gone, and one that was made anew in its place.
        std::fs::remove_dir_all(d.join("remote")).unwrap();
        assert_eq!(asked(&one), first);
        bare("remote");
        assert_eq!(asked(&one), first);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_bad_remote_writes_nothing() {
        if no_git("a_bad_remote") {
            return;
        }
        let d = dir("bad");
        let (a, b) = (home(&d, "a"), home(&d, "b"));
        a.kept("x", "x\n");
        let good = a.files(MAIN).unwrap();
        let id = good["x"].1.clone();
        // A link, a file on the way of a link here, and names out of the home or into the vault.
        let tree = |line: String| {
            a.git("config", &["read-tree", "--empty"]).unwrap();
            a.fed("config", &["update-index", "-z", "--index-info"], line.into_bytes()).unwrap();
            let tree = a.word("config", &["write-tree"]).unwrap();
            let commit = a.word("config", &["commit-tree", "-m", "x", &tree]).unwrap();
            a.git("config", &["push", "-q", "-f", "origin", &format!("{commit}:{MAIN}")]).unwrap();
        };
        std::fs::create_dir(d.join("out")).unwrap();
        std::os::unix::fs::symlink(d.join("out"), b.home.join("way")).unwrap();
        let own = ".local/share/os/remote/config.git/config";
        let big = String::from_utf8(a.fed("config", &["hash-object", "-w", "--stdin"], vec![b'x'; MOST + 1]).unwrap()).unwrap();
        for (line, why) in [(format!("100644 {}\tbig\0", big.trim()), "big in the repository has more than 1024 KiB"), (format!("120000 {id}\tl\0"), "a link or no file"), (format!("100644 {id}\tway/x\0"), "is a link"), (format!("100644 {id}\t.passage/store/x\0"), "the vault"), (format!("100644 {id}\t{own}\0"), "rang itself"), (format!("100644 {id}\ta\x1b[2Jb\0"), "plain name")] {
            tree(format!("{line}100644 {id}\tx\0"));
            let (code, e) = b.does(false, &[]).unwrap_err();
            assert_eq!((code, b.home.join("big").exists()), (1, false));
            assert!(e.contains(why) && !e.contains('\x1b') && b.read("x").is_empty(), "{e}");
        }
        assert!(std::fs::read_dir(d.join("out")).unwrap().next().is_none());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn the_words_of_a_command() {
        for words in [&["set", "home", "/x"][..], &["set", "config"], &["push", "etc"], &["add"], &["status", "x"], &["push", "--yes"], &["pull", "--mine"], &["pull", "--force"], &[]] {
            let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
            assert_eq!(run(&words, &mut Vec::new(), &mut Vec::new()), 2, "{words:?}");
        }
    }
}
