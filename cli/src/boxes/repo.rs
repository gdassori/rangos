//! `rang repo` (T05.8; D05.7 of plan/design/05-software.md): apt repositories a person adds to
//! the box `deb`, and to nothing else. Nothing here runs as root on the system.
//!
//! What was approved is in the account's own configuration, so a backup has it and a box that is
//! made anew gets it again: `~/.config/PRODUCT_ID/deb-repos/<name>.repo` (`Repo::text`) and
//! beside it `<name>.gpg`, the key. In the box each is a `.sources` file that names its own copy
//! of the key (`Signed-By`), so a key is trusted for its repository alone; `box_script` writes
//! all of them, always together. One whose key file has not the approved fingerprint is not in
//! order: `ao --deb` and a reset refuse then (`repos`), and `apt update` in the box fails, until
//! a key was approved again. Each can be mended or removed whatever the state of the others.
//!
//! Approving is the person's part: there is no `--yes` for a key, only the answer on a terminal
//! or the fingerprint itself on the command line (`approve`).
use super::{end, open_dir, printable, sync_dir, write, Boxes, Failed, BOX, OUTPUT, SHORT};
use crate::agent::json_string;
use crate::pgp;
use crate::pkg::{self, Io};
use crate::{cnf, sub};
use std::io::{IsTerminal, Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const USAGE: &str = "\
usage: rang repo add <name> <url> <suite> [<component>...] --key <file|https-url>
                     [--arch <arch>] [--fingerprint <fingerprint>]... [--json]
       rang repo add <name> --key <file|https-url>    another key for one that is there
       rang repo rm <name> [--yes] [--json]
       rang repo list [--json]
";

/// The section of rang(1).
pub fn man() -> String {
    let mut s = String::from(".SH REPOSITORIES\n");
    s += "\\fBrang repo add\\fR \\fIname url suite\\fR [\\fIcomponent\\fR...] \\-\\-key \\fIfile\\fR|\\fIhttps\\-url\\fR adds a vendor's apt repository to the box of \\fBao \\-\\-deb\\fR, and to nothing else: the name is yours, the other words are those of the \\(lqdeb\\(rq line the vendor publishes (a suite that ends with / has no component). \\-\\-arch names another architecture than the machine's. \\(lqao \\-\\-deb \\fIpackage\\fR\\(rq then finds its packages. If there is no box yet, it gets the repository when it is made; so does each new one.\n";
    s += ".PP\n";
    s += "Before anything changes the command shows the fingerprint of every key in the file, calculated from the bytes it will keep, and asks. Compare it with the one the vendor publishes: the name in a key is what the key says of itself. A repository can install and replace every package of the box, and what is installed there can read and change every file in your home. There is no \\-\\-yes here: without a terminal, only \\-\\-fingerprint with the fingerprint itself, once for each key of the file, approves it.\n";
    s += ".PP\n";
    s += "When a vendor signs with a new key, \\(lqapt update\\(rq in the box fails, and names the key it misses. \\(lqrang repo add \\fIname\\fR \\-\\-key \\fIfile\\fR|\\fIhttps\\-url\\fR\\(rq shows the new key beside the old one and asks again. The same command is needed when the key file in ~/.config/\\fIproduct id\\fR/deb\\-repos is not the approved one any more, and when \\fBrang repo add\\fR was interrupted: until then \\(lqapt update\\(rq in the box fails, and with a wrong key file \\fBao \\-\\-deb\\fR and \\fBrang box reset\\fR refuse. Other repositories can be added, mended and removed meanwhile.\n";
    s += ".PP\n";
    s += "\\fBrang repo rm\\fR \\fIname\\fR takes the repository and its key out of the box. What was installed from it stays, without updates, and is named before the question; \\(lqrang box reset deb\\(rq cannot put it back then. \\fBrang repo list\\fR prints the repositories and their keys. What was added, given another key or removed is one line each in ~/.local/state/\\fIproduct id\\fR/software.log.\n";
    s
}

/// The name of a repository: it becomes the name of files.
fn valid_name(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty() && b.len() <= 64 && b[0] != b'-' && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

fn not_a_name(s: &str) -> String {
    format!("not a name for a repository (small letters, digits and -): {}", printable(s))
}

/// A suite, a component or an architecture: one word of a line that apt reads. No blank, no line
/// end, nothing apt or a shell replaces.
fn valid_word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.starts_with('-') && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"._~+/-".contains(&c))
}

/// An address on the web of one word, with no account in it: it is shown, recorded and logged.
fn valid_url(s: &str) -> bool {
    let rest = s.strip_prefix("https://").or(s.strip_prefix("http://")).unwrap_or("");
    s.len() <= 1024 && rest.starts_with(|c: char| c.is_ascii_alphanumeric()) && rest.bytes().all(|c| c.is_ascii_alphanumeric() || b"._~+/-:%=&?,".contains(&c))
}

/// One repository as it was approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Repo {
    name: String,
    url: String,
    suite: String,
    components: Vec<String>,
    arch: Option<String>,
    /// The approved fingerprints, in the order of the key file.
    keys: Vec<String>,
}

impl Repo {
    /// Every word that apt will read is looked at, whoever wrote it: a person, or the file.
    fn check(self) -> Result<Repo, String> {
        let bad = |what: &str, word: &str| Err(format!("not {what}: {}", printable(word)));
        if !valid_name(&self.name) {
            return Err(not_a_name(&self.name));
        }
        if !valid_url(&self.url) {
            return bad("an http or https address without an account in it", &self.url);
        }
        if let Some(w) = [&self.suite].into_iter().chain(&self.components).find(|w| !valid_word(w)) {
            return bad("a suite or a component", w);
        }
        if let Some(a) = self.arch.as_ref().filter(|a| !valid_word(a) || a.contains('/')) {
            return bad("an architecture", a);
        }
        match (self.suite.ends_with('/'), self.components.is_empty()) {
            (true, false) => Err(format!("the suite {} is a directory (it ends with /) and has no component", self.suite)),
            (false, true) => Err(format!("a component is missing after the suite {} (main, for example)", self.suite)),
            _ => Ok(self),
        }
    }

    /// The file `<name>.repo`: a word and its value per line.
    fn text(&self) -> String {
        let mut s = format!("# A repository of the box {BOX}, approved with `rang repo add`; its key is {}.gpg.\nurl {}\nsuite {}\n", self.name, self.url, self.suite);
        for (word, values) in [("component", &self.components), ("arch", &self.arch.iter().cloned().collect()), ("key", &self.keys)] {
            values.iter().for_each(|v| s += &format!("{word} {v}\n"));
        }
        s
    }

    fn parse(name: &str, text: &str) -> Result<Repo, String> {
        let mut r = Repo { name: name.to_string(), url: String::new(), suite: String::new(), components: Vec::new(), arch: None, keys: Vec::new() };
        for l in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let (word, value) = l.split_once(' ').unwrap_or((l, ""));
            let value = value.to_string();
            match word {
                "url" => r.url = value,
                "suite" => r.suite = value,
                "component" => r.components.push(value),
                "arch" => r.arch = Some(value),
                "key" => r.keys.push(value),
                _ => return Err(format!("not a line of such a file: {}", printable(l))),
            }
        }
        r.check()
    }

    /// As the vendor's `deb` line has it.
    fn line(&self) -> String {
        let arch = self.arch.as_ref().map(|a| format!("[arch={a}] ")).unwrap_or_default();
        format!("deb {arch}{} {}{}", self.url, self.suite, self.components.iter().map(|c| format!(" {c}")).collect::<String>())
    }

    fn json(&self) -> String {
        format!(
            "\"name\":{},\"url\":{},\"suite\":{},\"components\":{},\"arch\":{},\"keys\":{}",
            json_string(&self.name),
            json_string(&self.url),
            json_string(&self.suite),
            pkg::json_names(&self.components),
            self.arch.as_ref().map_or("null".to_string(), |a| json_string(a)),
            pkg::json_names(&self.keys)
        )
    }
}

/// A fingerprint as vendors print it: groups of four digits.
fn grouped(fingerprint: &str) -> String {
    fingerprint.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
}

/// What to do about a key: the end of every message on one.
fn again(name: &str) -> String {
    format!("rang repo add {name} --key <file|https-url> shows a key and asks")
}

/// The script that root of the box runs: it makes the box have these repositories and no other of
/// ours. It is read whole before any of it is done. `dir`: where the account has its files.
/// `broken`: those that are not in order. The box keeps what it has of them, and updates fail.
fn box_script(repos: &[(Repo, Vec<u8>)], broken: &[String], dir: &Path) -> String {
    let dir = dir.to_string_lossy().replace('\'', "'\\''");
    let names: Vec<&str> = repos.iter().map(|(r, _)| r.name.as_str()).chain(broken.iter().map(String::as_str)).collect();
    let mut s = String::from("main() {\nset -e\numask 022\ncd /etc/apt\nmkdir -p keyrings\nrm -f apt.conf.d/90rang-repo rang-repo.sh\n");
    s += &format!("for f in keyrings/rang-repo-* sources.list.d/rang-repo-*; do\n\tn=${{f#*/rang-repo-}}\n\tcase ' {} ' in *\" ${{n%.*}} \"*) ;; *) rm -f \"$f\" ;; esac\ndone\n", broken.join(" "));
    for (r, key) in repos {
        let (name, octal) = (&r.name, key.iter().map(|b| format!("\\{b:03o}")).collect::<String>());
        s += &format!("printf '{octal}' > keyrings/rang-repo-{name}.gpg\ncat > sources.list.d/rang-repo-{name}.sources <<'END'\n");
        s += &format!("# Written by rang repo. For another key: {}.\n", again(name));
        s += &format!("Types: deb\nURIs: {}\nSuites: {}\n", r.url, r.suite);
        if !r.components.is_empty() {
            s += &format!("Components: {}\n", r.components.join(" "));
        }
        if let Some(a) = &r.arch {
            s += &format!("Architectures: {a}\n");
        }
        s += &format!("Signed-By: /etc/apt/keyrings/rang-repo-{name}.gpg\nEND\n");
        // What the box has is compared with the account's file later on: a change that did not come
        // to its end is noticed.
        s += &format!("cp '{dir}/{name}.repo' keyrings/rang-repo-{name}.repo\n");
    }
    if !names.is_empty() {
        let same: String = names
            .iter()
            .map(|n| format!("\t{{ cmp -s keyrings/rang-repo-{n}.gpg '{dir}/{n}.gpg' && cmp -s keyrings/rang-repo-{n}.repo '{dir}/{n}.repo'; }} || {{ bad=1; echo 'rang repo: {n} is not in the box as {dir} has it: {}' >&2; }}\n", again(n)))
            .collect();
        // Without the first line `apt update` ends well when a signature is not good and there are
        // older lists. A list that could not be verified is left in `partial`.
        s += "cat > apt.conf.d/90rang-repo <<'END'\nAPT::Update::Error-Mode \"any\";\nAPT::Update::Pre-Invoke { \"sh /etc/apt/rang-repo.sh before\"; };\nAPT::Update::Post-Invoke { \"sh /etc/apt/rang-repo.sh after\"; };\nEND\n";
        s += &format!(
            "cat > rang-repo.sh <<'END'\n# Written by rang repo; apt runs it around every update of its lists.\ncd /etc/apt\ncase $1 in\nbefore)\n\t[ -z \"$RANG_REPO_ADD\" ] || exit 0\n\tbad=0\n{same}\texit $bad ;;\nafter)\n\tset -- /var/lib/apt/lists/partial/*Release\n\t[ ! -e \"$1\" ] || echo 'rang repo: apt cannot verify a repository (above). If it misses a key, the vendor has a new one, or somebody else signs in its place. Look the fingerprint up at the vendor, then: {} (repositories: {})' >&2 ;;\nesac\nEND\n",
            again("<name>"),
            names.join(" ")
        );
    }
    s + "}\nmain\n"
}

/// The packages in the answer of `apt-cache policy` whose installed version is in the repository
/// at `url`.
fn from_url(policy: &str, url: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let (mut name, mut installed) = ("", false);
    for l in policy.lines() {
        if !l.starts_with(' ') {
            name = l.strip_suffix(':').unwrap_or(l);
        } else if !l.starts_with("        ") {
            // A version, or one of the lines before them.
            installed = l.starts_with(" *** ");
        } else if installed && l.split_whitespace().nth(1).is_some_and(|u| u.trim_end_matches('/') == url.trim_end_matches('/')) && found.last().is_none_or(|f| f != name) {
            found.push(name.to_string());
        }
    }
    found
}

/// Whether what `wget -S` said has a step over plain http in it.
fn left_https(said: &str) -> bool {
    said.lines().any(|l| l.trim().to_ascii_lowercase().strip_prefix("location:").is_some_and(|to| to.trim().starts_with("http:")))
}

/// The bytes at `from`, a file or an https address.
fn read_key(from: &str) -> Result<Vec<u8>, String> {
    let shown = printable(from);
    let large = || format!("{shown} is too large for a key file");
    if !from.contains("://") {
        let mut bytes = Vec::new();
        let file = std::fs::metadata(from).and_then(|m| if m.is_file() { std::fs::File::open(from) } else { Err(std::io::Error::other("not a file")) });
        file.and_then(|f| f.take(pgp::MAX as u64 + 1).read_to_end(&mut bytes)).map_err(|e| format!("{shown}: {e}"))?;
        return if bytes.len() > pgp::MAX { Err(large()) } else { Ok(bytes) };
    }
    if !from.starts_with("https://") || !valid_url(from) {
        return Err(format!("a key comes from a file or an https address: {shown}"));
    }
    // wget says on stderr where it was sent, and why it failed: a file that has no name any more.
    let log = std::env::temp_dir().join(format!(".rang-repo-{}", std::process::id()));
    let mut said = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&log).map_err(|e| format!("cannot write {}: {e}", log.display()))?;
    let _ = std::fs::remove_file(&log);
    let to = said.try_clone().map_err(|e| e.to_string())?;
    let got = sub::capture(Command::new("wget").args(["-S", "-q", "-T", "20", "-O", "-", from]).stderr(to), pgp::MAX, Duration::from_secs(120));
    let mut text = Vec::new();
    let _ = said.rewind().and_then(|_| said.take(1 << 16).read_to_end(&mut text));
    let text = String::from_utf8_lossy(&text);
    match got {
        _ if left_https(&text) => Err(format!("{shown} leads to an address without https: download the key file yourself, and give the file")),
        Some((true, bytes)) if bytes.len() > pgp::MAX => Err(large()),
        Some((true, bytes)) => Ok(bytes),
        Some(_) => Err(format!("{shown} cannot be downloaded ({})", printable(text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("wget failed")))),
        None => Err(format!("{shown} cannot be downloaded (wget is not there, or took too long)")),
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Add {
    name: String,
    /// Address, suite and components; empty: those of the repository that is there.
    words: Vec<String>,
    key: String,
    arch: Option<String>,
    fingerprints: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Request {
    Help,
    Add(Add),
    Rm { name: String, yes: bool },
    List,
}

/// The words after `rang repo`, and whether `--json` is among them.
pub(super) fn parse(args: &[String]) -> Result<(Request, bool), String> {
    let (mut words, mut a, mut yes, mut json) = (Vec::new(), Add::default(), false, false);
    let mut args = args.iter();
    while let Some(w) = args.next() {
        let mut value = || args.next().cloned().ok_or(format!("{w} needs a value"));
        match w.as_str() {
            "--help" => return Ok((Request::Help, false)),
            "--json" => json = true,
            "--yes" | "-y" => yes = true,
            "--key" => a.key = value()?,
            "--arch" => a.arch = Some(value()?),
            "--fingerprint" => a.fingerprints.push(value()?.split_whitespace().collect::<String>().to_ascii_uppercase()),
            _ if w.starts_with('-') => return Err(format!("unknown flag: {}", printable(w))),
            _ => words.push(w.clone()),
        }
    }
    let only_add = !a.key.is_empty() || a.arch.is_some() || !a.fingerprints.is_empty();
    let mut words = words.into_iter();
    let request = match (words.next().as_deref(), words.next()) {
        (Some("add"), Some(_)) if yes => return Err("--yes approves no key: --fingerprint <fingerprint> does, with the one the vendor publishes".to_string()),
        (Some("add"), Some(_)) if a.key.is_empty() => return Err("the key is missing: --key <file|https-url>".to_string()),
        (Some("add"), Some(name)) => Request::Add(Add { name, words: words.by_ref().collect(), ..a }),
        (Some("rm"), Some(name)) if !only_add => Request::Rm { name, yes },
        (Some("list"), None) if !only_add && !yes => Request::List,
        _ => return Err(String::new()),
    };
    if words.next().is_some() || matches!(&request, Request::Add(a) if a.words.len() == 1 || a.words.is_empty() && a.arch.is_some()) {
        return Err(String::new());
    }
    Ok((request, json))
}

/// The answer of a person to the keys that were shown. An agent that puts `--yes` behind
/// every command approves nothing with it: only the fingerprint does.
fn approve(a: &Add, keys: &[String], io: &mut Io) -> Result<(), Failed> {
    if !a.fingerprints.is_empty() {
        let sorted = |v: &[String]| v.iter().cloned().collect::<std::collections::BTreeSet<_>>();
        if sorted(&a.fingerprints) == sorted(keys) {
            return Ok(());
        }
        return Err("--fingerprint does not name the keys of this file, all of them and no other; nothing was changed".to_string().into());
    }
    if io.json || !std::io::stdin().is_terminal() {
        io.fail("rang repo: not confirmed: there is no terminal to ask on. Who has compared the key with the vendor's own page can say so: --fingerprint <fingerprint>, once for each key; nothing was changed");
        return Err(Failed::Said(2));
    }
    io.confirm_as("rang repo", false).map_err(Failed::Said)
}

impl Boxes {
    fn repo_file(&self, name: &str) -> PathBuf {
        self.repos.join(format!("{name}.repo"))
    }
    fn key_file(&self, name: &str) -> PathBuf {
        self.repos.join(format!("{name}.gpg"))
    }

    pub(super) fn repo_names(&self) -> Result<Vec<String>, String> {
        // One entry that cannot be read is an error too: a repository left out here goes from the box.
        let files = match std::fs::read_dir(&self.repos).and_then(|files| files.collect::<Result<Vec<_>, _>>()) {
            Ok(files) => files,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("cannot read {}: {e}", self.repos.display())),
        };
        let mut names: Vec<String> = files.iter().filter_map(|f| f.file_name().to_str()?.strip_suffix(".repo").filter(|n| valid_name(n)).map(str::to_string)).collect();
        names.sort();
        Ok(names)
    }

    /// The record of a repository; `None`: there is none.
    fn record_of(&self, name: &str) -> Result<Option<Repo>, String> {
        let file = self.repo_file(name);
        match std::fs::read_to_string(&file) {
            Ok(t) => Repo::parse(name, &t).map(Some).map_err(|e| format!("{}: {e}", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read {}: {e}", file.display())),
        }
    }

    /// A repository and its key, if the key file is the approved one.
    fn approved(&self, name: &str) -> Result<(Repo, Vec<u8>), String> {
        let repo = self.record_of(name).map_err(|e| format!("{e}; rang repo rm {name} removes it, rang repo add {name} with its address, its suite and its key writes it anew"))?.ok_or(format!("there is no repository {name}"))?;
        let file = self.key_file(name);
        let key = std::fs::read(&file).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("{} is missing: {}", file.display(), again(name)),
            _ => format!("cannot read {}: {e}", file.display()),
        })?;
        match pgp::keys(&key) {
            Ok(k) if k.iter().map(|k| &k.fingerprint).eq(&repo.keys) => Ok((repo, key)),
            _ => Err(format!("{} is not the key that was approved for the repository {name}: {}", file.display(), again(name))),
        }
    }

    /// All repositories. One that is not in order is an error.
    pub(super) fn repos(&self) -> Result<Vec<(Repo, Vec<u8>)>, String> {
        self.repo_names()?.iter().map(|n| self.approved(n)).collect()
    }

    /// Makes the running box have the repositories, but `without`.
    pub(super) fn put_repos(&self, without: Option<&str>) -> Result<(), String> {
        let (mut repos, mut broken) = (Vec::new(), Vec::new());
        for n in self.repo_names()?.into_iter().filter(|n| Some(n.as_str()) != without) {
            match self.approved(&n) {
                Ok(r) => repos.push(r),
                Err(_) => broken.push(n),
            }
        }
        let mut c = Command::new(&self.podman);
        c.args(["exec", "-i", "--user", "root", BOX, "sh"]).current_dir(&self.home);
        match sub::capture_fed(&mut c, Some(box_script(&repos, &broken, &self.repos).into_bytes()), OUTPUT, SHORT) {
            Some((true, _)) => Ok(()),
            _ => Err("the repositories cannot be written in the box (what it says is above)".to_string()),
        }
    }

    /// Names the repositories that are not in order, but `name`, which the request is about. They
    /// do not stop it: with two of them neither could be mended.
    fn say_broken(&self, name: &str, io: &mut Io) -> Result<(), String> {
        for why in self.repo_names()?.iter().filter(|n| *n != name).filter_map(|n| self.approved(n).err()) {
            io.say(&format!("rang repo: another one is not in order, and is left as it is: {why}"));
        }
        Ok(())
    }

    /// One line per action: when, what, and the repository as it is approved.
    fn log(&self, action: &str, repo: &str) -> Result<(), String> {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let line = format!("{{\"ts\":\"{}T{:02}:{:02}:{:02}Z\",\"action\":\"{action}\",{repo}}}\n", cnf::date(secs), secs / 3600 % 24, secs / 60 % 60, secs % 60);
        open_dir(self.log.parent().unwrap_or(&self.home))?;
        let file = std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(&self.log);
        file.and_then(|mut f| f.write_all(line.as_bytes())).map_err(|e| format!("done, but not logged: {}: {e}", self.log.display()))
    }

    pub(super) fn repo_add(&self, a: &Add, io: &mut Io) -> Result<(), Failed> {
        let unchanged = |e: String| format!("{e}; nothing was changed");
        if !valid_name(&a.name) {
            return Err(unchanged(not_a_name(&a.name)).into());
        }
        let asked = match &a.words[..] {
            [url, suite, components @ ..] => Some(Repo { name: a.name.clone(), url: url.clone(), suite: suite.clone(), components: components.to_vec(), arch: a.arch.clone(), keys: Vec::new() }.check().map_err(unchanged)?),
            _ => None,
        };
        let key = read_key(&a.key).and_then(|b| pgp::binary(&b).map_err(|e| format!("{}: {e}", printable(&a.key)))).map_err(unchanged)?;
        let shown = pgp::keys(&key).map_err(|e| unchanged(format!("{}: {e}", printable(&a.key))))?;
        let keys: Vec<String> = shown.iter().map(|k| k.fingerprint.clone()).collect();
        let _lock = self.lock("rang repo", io)?;
        let found = self.look()?;
        let there = found.good().is_some();
        self.say_broken(&a.name, io).map_err(unchanged)?;
        // What an add that fails puts back. A file that is there and cannot be read would be lost.
        let files = [self.key_file(&a.name), self.repo_file(&a.name)];
        let old = |f: &PathBuf| match std::fs::read(f) {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(unchanged(format!("cannot read {}: {e}", f.display()))),
        };
        let before = [old(&files[0])?, old(&files[1])?];
        let was = self.record_of(&a.name);
        let repo = match asked {
            Some(r) => r,
            None => was.clone().map_err(unchanged)?.ok_or(unchanged(format!("there is no repository {}: its address and its suite are missing", a.name)))?,
        };
        let repo = Repo { keys, ..repo };
        let was = was.ok().flatten();

        io.say(&format!("rang repo: {} for the box {BOX}: {}", repo.name, repo.line()));
        if let Some(w) = was.as_ref().filter(|w| w.line() != repo.line()) {
            io.say(&format!("rang repo: in place of: {}", w.line()));
        }
        if let Some((plan, _)) = found.left().filter(|_| there) {
            io.say(&format!("rang repo: {plan}"));
        }
        io.say("rang repo: it can install and replace every package of that box, and what is installed there can read and change every file in your home. The system itself does not get it");
        for k in &shown {
            io.say(&format!("rang repo: key: {}", grouped(&k.fingerprint)));
            for n in &k.names {
                io.say(&format!("rang repo:      it calls itself: {}", printable(n)));
            }
        }
        match &was {
            Some(w) if w.keys == repo.keys => io.say("rang repo: that is the key that was approved before"),
            Some(w) => io.say(&format!("rang repo: THE KEY CHANGES; approved until now: {}", w.keys.iter().map(|k| grouped(k)).collect::<Vec<_>>().join(", "))),
            None => {}
        }
        io.say("rang repo: compare it with the fingerprint the vendor publishes; packages it signs are trusted from now on");
        approve(a, &repo.keys, io)?;

        if there {
            self.settle(&found)?;
            self.start()?;
        }
        // The key first: a record without its key is refused until the key is approved again.
        let done = (|| {
            let synced = write(&files[0], &key, 0o644)?.and(write(&files[1], repo.text().as_bytes(), 0o644)?);
            if there {
                self.put_repos(None)?;
                let only = format!("Dir::Etc::sourcelist=/etc/apt/sources.list.d/rang-repo-{}.sources", repo.name);
                // Another one that is not in order is no reason against this one.
                if !self.podman(&["exec", "--user", "root", "--env", "RANG_REPO_ADD=1", BOX, "apt-get", "-o", &only, "-o", "Dir::Etc::sourceparts=-", "-o", "APT::Get::List-Cleanup=0", "update"]) {
                    return Err("the box cannot use the repository (apt says why above)".to_string());
                }
            }
            Ok(synced)
        })();
        let synced = done.map_err(|e: String| {
            let undone = files.iter().zip(&before).try_for_each(|(f, b)| match b {
                Some(b) => write(f, b, 0o644).map(|_| ()),
                None => std::fs::remove_file(f).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| format!("cannot remove {}: {e}", f.display())),
            });
            match undone.and_then(|_| if there { self.put_repos(None) } else { Ok(()) }).and_then(|_| if before[1].is_some() { self.approved(&repo.name).map(|_| ()) } else { Ok(()) }) {
                Ok(()) => format!("{e}; everything is as it was"),
                Err(e2) => format!("{e}; and what was there before is not in order: {e2}"),
            }
        })?;
        self.log(match &was { Some(w) if w.keys != repo.keys => "repo-key", _ => "repo-add" }, &repo.json())?;
        synced.map_err(|e| format!("the repository is there, but not known to be safely on the disk ({e})"))?;
        io.say(&format!("rang repo: {} is there{}", repo.name, if there { "; its packages: ao --deb <package>" } else { ", and is tried when ao --deb makes the box" }));
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"add\",{},\"in_box\":{there}}}", repo.json());
        }
        Ok(())
    }

    pub(super) fn repo_rm(&self, name: &str, yes: bool, io: &mut Io) -> Result<(), Failed> {
        let _lock = self.lock("rang repo", io)?;
        let found = self.look()?;
        let none = || format!("there is no repository {}: rang repo list; nothing was changed", printable(name));
        if !valid_name(name) {
            return Err(none().into());
        }
        // The file itself, not what a link names: what `repo_names` lists can be removed.
        std::fs::symlink_metadata(self.repo_file(name)).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => none(),
            _ => format!("cannot read {}: {e}; nothing was changed", self.repo_file(name).display()),
        })?;
        self.say_broken(name, io)?;
        let there = found.good().is_some();
        // One that cannot be read can still go.
        let repo = self.record_of(name).ok().flatten();
        let line = repo.as_ref().map(|r| format!(" ({})", r.line())).unwrap_or_default();
        io.say(&format!("rang repo: goes: the repository {name}{line} and its key, from the box {BOX}"));
        let mut from = None;
        if let Some((plan, _)) = found.left().filter(|_| there) {
            io.say(&format!("rang repo: {plan}"));
        } else if let Some(r) = repo.as_ref().filter(|_| there) {
            self.start()?;
            from = self.ask(&["exec", BOX, "sh", "-c", "dpkg-query -W -f '${Package}\\n' | LC_ALL=C xargs apt-cache policy"]).map(|p| from_url(&p, &r.url));
        }
        let list = self.read_list()?;
        match &from {
            Some(p) if p.is_empty() => io.say("rang repo: no package in the box is from it"),
            Some(p) => {
                io.say(&format!("rang repo: stays: what was installed from it, without updates from now on: {}", p.join(" ")));
                let listed: Vec<&str> = p.iter().map(String::as_str).filter(|p| list.get(*p) == Some(&false)).collect();
                if !listed.is_empty() {
                    io.say(&format!("rang repo: rang box reset {BOX} will not find {} any more, and will fail, until you delete the line in {} or add the repository again", listed.join(" "), self.list.display()));
                }
            }
            None => io.say(&format!("rang repo: what was installed from it stays, without updates; a package of {} that only it has cannot be put in a new box", self.list.display())),
        }
        io.confirm_as("rang repo", yes).map_err(Failed::Said)?;
        if there {
            self.settle(&found)?;
            self.start()?;
            self.put_repos(Some(name))?;
        }
        let dir = open_dir(&self.repos)?;
        for f in [self.repo_file(name), self.key_file(name)] {
            std::fs::remove_file(&f).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }).map_err(|e| format!("cannot remove {}: {e}", f.display()))?;
        }
        self.log("repo-rm", &repo.map_or(format!("\"name\":{}", json_string(name)), |r| r.json()))?;
        sync_dir(&dir, &self.repos)?;
        io.say(&format!("rang repo: {name} is gone"));
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"rm\",\"name\":{},\"packages\":{}}}", json_string(name), from.map_or("null".to_string(), |p| pkg::json_names(&p)));
        }
        Ok(())
    }

    pub(super) fn repo_list(&self, io: &mut Io) -> Result<(), Failed> {
        let mut objects = Vec::new();
        for name in self.repo_names()? {
            let (repo, why) = (self.record_of(&name).ok().flatten(), self.approved(&name).err());
            let fields = repo.as_ref().map_or(format!("\"name\":{}", json_string(&name)), Repo::json);
            objects.push(format!("{{{fields},\"error\":{}}}", why.as_ref().map_or("null".to_string(), |w| json_string(w))));
            if !io.json {
                io.say(&format!("{name}  {}", repo.as_ref().map(Repo::line).unwrap_or_default()));
                repo.iter().flat_map(|r| &r.keys).for_each(|k| io.say(&format!("  key {}", grouped(k))));
                why.iter().for_each(|w| io.say(&format!("  refused: {w}")));
            }
        }
        if io.json {
            let _ = writeln!(io.out, "[{}]", objects.join(","));
        } else if objects.is_empty() {
            io.say("no repository; rang repo add adds one to the box");
        }
        Ok(())
    }
}

/// `rang repo` as typed by the user. Exit codes: D03.14.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (request, json) = match parse(args) {
        Ok(r) => r,
        Err(e) => {
            let _ = if e.is_empty() { write!(err, "{USAGE}") } else { writeln!(err, "rang repo: {e}") };
            return 2;
        }
    };
    if request == Request::Help {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    let mut io = Io { out, err, json };
    let done = Boxes::of_account().map_err(Failed::Why).and_then(|b| match &request {
        Request::Add(a) => b.repo_add(a, &mut io),
        Request::Rm { name, yes } => b.repo_rm(name, *yes, &mut io),
        _ => b.repo_list(&mut io),
    });
    end("rang repo", done, &mut io)
}

#[cfg(test)]
mod tests {
    use super::super::tests::{args, Fake};
    use super::*;
    use crate::pgp::tests::{ONE, ONE_IS, TWO, TWO_IS};

    fn add(words: &[&str]) -> Result<Add, String> {
        match parse(&args(&[&["add"], words].concat()))?.0 {
            Request::Add(a) => Ok(a),
            other => panic!("{other:?}"),
        }
    }

    const URL: &str = "https://repo.example/apt";

    fn vscode() -> Repo {
        Repo { name: "vscode".into(), url: URL.into(), suite: "stable".into(), components: args(&["main", "extra"]), arch: Some("amd64".into()), keys: args(&[ONE_IS]) }
    }

    #[test]
    fn the_words_of_a_request() {
        let a = add(&["vscode", URL, "stable", "main", "--key", "k.asc", "--fingerprint", "682c 0c02", "--arch", "amd64"]).unwrap();
        assert_eq!(a, Add { name: "vscode".into(), words: args(&[URL, "stable", "main"]), key: "k.asc".into(), arch: Some("amd64".into()), fingerprints: args(&["682C0C02"]) });
        assert!(add(&["vscode", "--key", "k.asc"]).unwrap().words.is_empty());
        // The flag every other verb takes approves no key.
        assert!(add(&["vscode", "--key", "k", "--yes"]).unwrap_err().starts_with("--yes approves no key"));
        assert!(add(&["vscode", URL, "stable", "main"]).unwrap_err().starts_with("the key is missing"));
        assert_eq!(add(&["vscode", URL, "--key"]).unwrap_err(), "--key needs a value");
        for bad in [&["add"][..], &["add", "x", URL, "--key", "k"], &["add", "x", "--key", "k", "--arch", "amd64"], &["rm"], &["rm", "x", "y"], &["rm", "x", "--key", "k"], &["list", "x"], &["list", "--yes"], &["x"], &[]] {
            assert_eq!(parse(&args(bad)), Err(String::new()), "{bad:?}");
        }
        assert_eq!(parse(&args(&["rm", "x", "--yes", "--json"])), Ok((Request::Rm { name: "x".into(), yes: true }, true)));
        assert_eq!(parse(&args(&["list"])), Ok((Request::List, false)));
    }

    #[test]
    fn a_word_that_could_say_more_to_apt_is_refused() {
        assert_eq!(vscode().check(), Ok(vscode()));
        assert_eq!(Repo::parse("vscode", &vscode().text()), Ok(vscode()));
        assert_eq!(vscode().line(), format!("deb [arch=amd64] {URL} stable main extra"));
        let flat = Repo { suite: "./".into(), components: Vec::new(), arch: None, url: "http://repo.example:80/a:/b%20c/".into(), ..vscode() };
        assert_eq!(flat.clone().check(), Ok(flat));
        for bad in ["stable\nTrusted: yes", "stable main", "[trusted=yes]", "$(ARCH)", "a#b", "-x", "", "a\tb", "a\rb", "é", "a,b", "'", "\\"] {
            for r in [
                Repo { suite: bad.into(), ..vscode() },
                Repo { components: args(&["main", bad]), ..vscode() },
                Repo { arch: Some(bad.into()), ..vscode() },
                Repo { url: format!("{URL}{bad} "), ..vscode() },
                Repo { name: bad.into(), ..vscode() },
            ] {
                assert!(r.check().is_err(), "{bad:?}");
            }
        }
        for url in ["file:/srv", "ftp://a/b", "https://", "https:///x", "https://me:pw@a/b", "https://-x/", "cdrom:[x]/", "HTTPS://a/", "a.example"] {
            assert!(Repo { url: url.into(), ..vscode() }.check().is_err(), "{url}");
        }
        for name in ["../x", "a.b", "A", "a/b"] {
            assert!(Repo { name: name.into(), ..vscode() }.check().is_err(), "{name}");
        }
        assert!(Repo { components: Vec::new(), ..vscode() }.check().unwrap_err().contains("a component is missing"));
        assert!(Repo { suite: "stable/".into(), ..vscode() }.check().unwrap_err().contains("has no component"));
        // The record is read with the same eyes, whoever wrote it.
        assert!(Repo::parse("x", "url https://a.example/b\nsuite s\ncomponent main contrib\n").is_err());
        assert!(Repo::parse("x", "url https://a.example/b\nsuite s\ncomponent main\ntrusted yes\n").unwrap_err().contains("trusted yes"));
    }

    #[test]
    fn packages_are_from_the_repository_their_installed_version_is_in() {
        let policy = "code:\n  Installed: 2.0\n  Candidate: 2.0\n  Version table:\n *** 2.0 500\n        500 https://repo.example/apt stable/main amd64 Packages\n        500 https://repo.example/apt stable/extra amd64 Packages\n        100 /var/lib/dpkg/status\n     1.0 500\n        500 http://deb.example/debian trixie/main amd64 Packages\n\
                      dash:\n  Installed: 0.5\n  Candidate: 0.6\n  Version table:\n     0.6 500\n        500 https://repo.example/apt stable/main amd64 Packages\n *** 0.5 500\n        500 http://deb.example/debian trixie/main amd64 Packages\n        100 /var/lib/dpkg/status\n";
        assert_eq!(from_url(policy, "https://repo.example/apt/"), ["code"]);
        assert_eq!(from_url(policy, "http://deb.example/debian"), ["dash"]);
        assert!(from_url(policy, "https://repo.example").is_empty() && from_url("", URL).is_empty());
    }

    #[test]
    fn a_key_comes_from_a_file_or_over_https() {
        assert!(left_https("  HTTP/1.1 302 Found\r\n  Location: http://repo.example/k\r\n") && left_https("  location:HTTP://x/k\n"));
        assert!(!left_https("  Location: https://repo.example/k\n  Location: /http:/k\n"));
        for (from, says) in [("http://repo.example/k", "an https address"), ("file:///etc/passwd", "an https address"), ("https://a b/", "an https address"), ("/nonexistent", "No such file"), ("/", "not a file"), ("/dev/zero", "not a file")] {
            let e = read_key(from).unwrap_err();
            assert!(e.contains(says), "{from}: {e}");
        }
        let big = std::env::temp_dir().join(format!("repo-big-{}", std::process::id()));
        std::fs::write(&big, vec![b'a'; pgp::MAX + 1]).unwrap();
        assert!(read_key(big.to_str().unwrap()).unwrap_err().contains("too large"));
        std::fs::remove_file(&big).unwrap();
    }

    /// The script, run by a shell in a directory in place of /etc/apt.
    #[test]
    fn the_box_gets_every_repository_with_its_own_key_and_loses_the_others() {
        let f = Fake::new("repo-script");
        let (apt, keys) = (f.dir.join("apt"), f.dir.join("it's here"));
        for d in [&apt, &apt.join("sources.list.d"), &apt.join("apt.conf.d"), &keys] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(apt.join("sources.list.d/debian.sources"), "own").unwrap();
        let sh = |script: &str, args: &[&str]| {
            let c = Command::new("sh").arg("-c").arg(script.replace("/etc/apt", apt.to_str().unwrap()).replace("/var/lib/apt/lists", apt.to_str().unwrap())).arg("sh").args(args).output().unwrap();
            (c.status.success(), String::from_utf8(c.stderr).unwrap())
        };
        let all: Vec<u8> = (0..=255).collect();
        let flat = Repo { name: "flat".into(), suite: "./".into(), components: Vec::new(), arch: None, ..vscode() };
        for (n, key) in [("vscode", &all[..]), ("flat", b"%s"), ("lost", b"l")] {
            std::fs::write(keys.join(format!("{n}.gpg")), key).unwrap();
            std::fs::write(keys.join(format!("{n}.repo")), n).unwrap();
        }
        let script = box_script(&[(vscode(), all.clone()), (flat.clone(), b"%s".to_vec())], &[], &keys);
        // Cut off anywhere, it does nothing.
        sh(&script[..script.len() / 2], &[]);
        assert!(!apt.join("keyrings").exists());
        assert_eq!(sh(&script, &[]), (true, String::new()));
        assert_eq!(std::fs::read(apt.join("keyrings/rang-repo-vscode.gpg")).unwrap(), all);
        assert_eq!(std::fs::read(apt.join("keyrings/rang-repo-flat.gpg")).unwrap(), b"%s");
        let source = |n: &str| std::fs::read_to_string(apt.join(format!("sources.list.d/rang-repo-{n}.sources"))).unwrap().replace(apt.to_str().unwrap(), "/etc/apt");
        assert!(source("vscode").ends_with(&format!("\nTypes: deb\nURIs: {URL}\nSuites: stable\nComponents: main extra\nArchitectures: amd64\nSigned-By: /etc/apt/keyrings/rang-repo-vscode.gpg\n")));
        assert!(source("flat").ends_with("\nSuites: ./\nSigned-By: /etc/apt/keyrings/rang-repo-flat.gpg\n"));

        // What apt runs before an update: silent while the key files are the same.
        let hook = std::fs::read_to_string(apt.join("rang-repo.sh")).unwrap();
        assert_eq!(sh(&hook, &["before"]), (true, String::new()));
        let not_same = |n: &str| format!("rang repo: {n} is not in the box as {} has it: rang repo add {n} --key <file|https-url> shows a key and asks\n", keys.display());
        // An address that did not get to the box, and then a key that is not the box's.
        std::fs::write(keys.join("flat.repo"), "newer").unwrap();
        assert_eq!(sh(&hook, &["before"]), (false, not_same("flat")));
        std::fs::write(keys.join("flat.repo"), "flat").unwrap();
        std::fs::write(keys.join("vscode.gpg"), "other").unwrap();
        assert_eq!(sh(&hook, &["before"]), (false, not_same("vscode")));
        // And after it: only where apt left a list it could not verify.
        assert_eq!(sh(&hook, &["after"]), (true, String::new()));
        std::fs::create_dir(apt.join("partial")).unwrap();
        std::fs::write(apt.join("partial/repo.example_InRelease"), "").unwrap();
        let (ok, said) = sh(&hook, &["after"]);
        assert!(ok && said.contains("the vendor has a new one") && said.contains("rang repo add <name> --key") && said.contains("(repositories: vscode flat)"), "{said}");

        // Those that are not in order: the box keeps what it has, and no update is quiet about them.
        assert_eq!(sh(&box_script(&[(flat, b"%s".to_vec())], &args(&["vscode", "lost"]), &keys), &[]), (true, String::new()));
        assert_eq!(std::fs::read(apt.join("keyrings/rang-repo-vscode.gpg")).unwrap(), all);
        assert!(source("vscode").contains(URL));
        let hook = std::fs::read_to_string(apt.join("rang-repo.sh")).unwrap();
        assert_eq!(sh(&hook, &["before"]), (false, not_same("vscode") + &not_same("lost")));

        assert_eq!(sh(&box_script(&[], &[], &keys), &[]), (true, String::new()));
        for (d, left) in [("keyrings", &[][..]), ("sources.list.d", &["debian.sources"]), ("apt.conf.d", &[])] {
            let there: Vec<_> = std::fs::read_dir(apt.join(d)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            assert_eq!(there, left, "{d}");
        }
        assert!(!apt.join("rang-repo.sh").exists());
    }

    impl Fake {
        /// `rang repo add` or `rm`: exit status, stdout, stderr.
        fn repo(&self, words: &[&str]) -> (u8, String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let (request, json) = parse(&args(words)).unwrap();
            let mut io = Io { out: &mut out, err: &mut err, json };
            let done = match &request {
                Request::Add(a) => self.b.repo_add(a, &mut io),
                Request::Rm { name, yes } => self.b.repo_rm(name, *yes, &mut io),
                _ => self.b.repo_list(&mut io),
            };
            let code = end("rang repo", done, &mut io);
            let err = String::from_utf8(err).unwrap().lines().filter(|l| !l.ends_with(": waiting for it")).map(|l| format!("{l}\n")).collect();
            (code, String::from_utf8(out).unwrap(), err)
        }
        fn key(&self, text: &str) -> String {
            let p = self.dir.join("k.asc");
            std::fs::write(&p, text).unwrap();
            p.to_str().unwrap().to_string()
        }
        fn software(&self) -> Vec<String> {
            std::fs::read_to_string(&self.b.log).unwrap_or_default().lines().map(str::to_string).collect()
        }
        /// What the box was told to have.
        fn script(&self) -> String {
            std::fs::read_to_string(self.dir.join("script")).unwrap_or_default()
        }
    }

    #[test]
    fn without_a_person_no_key_is_approved() {
        let f = Fake::new("repo-ask");
        let k = f.key(&format!("{ONE}{TWO}"));
        let words = ["add", "vscode", URL, "stable", "main", "--key", &k];
        let (code, out, err) = f.repo(&words);
        assert_eq!(code, 2);
        assert!(out.contains("key: 682C 0C02 5C26 ECF0 6037 E286 7BB1 495D 1DB8 8A29\n") && out.contains("key: F595 ") && out.contains("it calls itself: Vendor 1\n") && out.contains("repo.example"), "{out}");
        assert!(err.contains("there is no terminal to ask on") && err.ends_with("nothing was changed\n"), "{err}");
        // One of the two, another one, and one that is not there.
        for given in [&[ONE_IS][..], &[ONE_IS, &"0".repeat(40)], &[ONE_IS, TWO_IS, &"0".repeat(40)], &[&ONE_IS[24..]]] {
            let mut w = words.to_vec();
            given.iter().for_each(|g| w.extend(["--fingerprint", g]));
            let (code, _, err) = f.repo(&w);
            assert!(code == 1 && err.contains("does not name the keys of this file"), "{err}");
        }
        assert!(!f.b.repos.exists() && f.software().is_empty());
        let (code, out, _) = f.repo(&[&words[..], &["--fingerprint", TWO_IS, "--fingerprint", ONE_IS]].concat());
        assert!(code == 0 && out.ends_with("is tried when ao --deb makes the box\n"), "{out}");
        // No box was made for it.
        assert_eq!((f.names().as_str(), f.software().len()), ("", 1));
    }

    #[test]
    fn a_repository_is_put_in_the_box_and_in_each_new_one() {
        let f = Fake::new("repo-box");
        let k = f.key(ONE);
        assert_eq!(f.call(&["hello"], true).0, 0);
        f.log();
        // apt does not take it: everything is as it was.
        let words = ["add", "vscode", URL, "stable", "main", "--key", &k, "--fingerprint", ONE_IS];
        f.fail("podman exec --user root --env RANG_REPO_ADD=1 deb apt-get -o Dir::Etc::sourcelist");
        let (code, _, err) = f.repo(&words);
        assert!(code == 1 && err.ends_with("the box cannot use the repository (apt says why above); everything is as it was\n"), "{err}");
        assert!(!f.b.repo_file("vscode").exists() && !f.b.key_file("vscode").exists() && f.software().is_empty() && !f.script().contains("vscode"));
        f.fail("");
        let (code, out, err) = f.repo(&[&words[..], &["--json"]].concat());
        assert_eq!((code, out.as_str()), (0, format!("{{\"ok\":true,\"verb\":\"add\",\"name\":\"vscode\",\"url\":\"{URL}\",\"suite\":\"stable\",\"components\":[\"main\"],\"arch\":null,\"keys\":[\"{ONE_IS}\"],\"in_box\":true}}\n").as_str()), "{err}");
        assert!(f.script().contains(&format!("URIs: {URL}\nSuites: stable\nComponents: main\n")));
        assert_eq!(std::fs::read(f.b.key_file("vscode")).unwrap(), pgp::binary(ONE.as_bytes()).unwrap());

        // A new box: before its packages are installed.
        std::fs::remove_file(f.dir.join("script")).unwrap();
        f.log();
        let (code, out, _) = f.call(&[], true);
        assert!(code == 0 && out.contains("comes: the repositories of rang repo: vscode\n"), "{out}");
        let log = f.log();
        assert!(log.find("create").unwrap() < log.find("--user root deb sh").unwrap() && log.find("--user root deb sh").unwrap() < log.find("install -- ").unwrap(), "{log}");
        assert!(f.script().contains("rang-repo-vscode.sources"));

        // Another key file in its place: no request goes on, and none asks the box anything.
        std::fs::write(f.b.key_file("vscode"), pgp::binary(TWO.as_bytes()).unwrap()).unwrap();
        for words in [&["hello"][..], &[]] {
            let (code, _, err) = f.call(words, true);
            assert!(code == 1 && err.contains("is not the key that was approved for the repository vscode: rang repo add vscode --key") && err.ends_with("nothing was changed\n"), "{err}");
        }
        assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
        let (code, out, _) = f.repo(&["list", "--json"]);
        assert!(code == 0 && out.contains("\"error\":\"") && out.contains("is not the key that was approved"), "{out}");

        // Approved again, with the address that is known.
        let k = f.key(TWO);
        let (code, out, err) = f.repo(&["add", "vscode", "--key", &k, "--fingerprint", TWO_IS]);
        assert!(code == 0 && out.contains("THE KEY CHANGES; approved until now: 682C 0C02 "), "{out}{err}");
        assert_eq!(f.call(&["hello"], true).0, 0);
        assert_eq!(f.repo(&["list"]).1, format!("vscode  deb {URL} stable main\n  key {}\n", grouped(TWO_IS)));

        // Gone, after a question. Each start of the box has a cache directory of its own (F125).
        std::fs::remove_file(f.dir.join("pipes")).unwrap();
        assert_eq!(f.repo(&["add", "vscode", "--key", &k, "--fingerprint", TWO_IS]).0, 0);
        assert_eq!(f.repo(&["rm", "vscode"]).0, 2);
        let pipes = std::fs::read_to_string(f.dir.join("pipes")).unwrap();
        let own: std::collections::BTreeSet<&str> = pipes.lines().filter(|d| d.starts_with(std::env::temp_dir().to_str().unwrap()) && !std::path::Path::new(d).exists()).collect();
        assert!(own.len() == 2 && pipes.lines().count() == 2, "{pipes}");
        assert!(f.b.repo_file("vscode").exists());
        assert_eq!(f.repo(&["rm", "other", "--yes"]).0, 1);
        let (code, _, err) = f.repo(&["rm", "vscode", "--yes"]);
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(!f.script().contains("vscode") && f.b.repo_names().unwrap().is_empty() && !f.b.key_file("vscode").exists());
        let actions: Vec<String> = f.software().iter().map(|l| l.split('"').nth(7).unwrap().to_string()).collect();
        assert_eq!(actions, ["repo-add", "repo-key", "repo-add", "repo-rm"]);
        assert!(f.software()[1].contains(&format!("\"name\":\"vscode\",\"url\":\"{URL}\"")) && f.software()[1].contains(TWO_IS));
    }

    #[test]
    fn a_file_that_is_there_and_cannot_be_read_is_never_taken_for_none() {
        let f = Fake::new("repo-unread");
        let k = f.key(ONE);
        assert_eq!(f.call(&["hello"], true).0, 0);
        let words = ["add", "vscode", URL, "stable", "main", "--key", &k, "--fingerprint", ONE_IS];
        assert_eq!(f.repo(&words).0, 0);
        let no_apt = "podman exec --user root --env RANG_REPO_ADD=1 deb apt-get -o Dir::Etc::sourcelist";
        let files = [f.b.key_file("vscode"), f.b.repo_file("vscode")];
        let good = files.each_ref().map(|f| std::fs::read(f).unwrap());
        for (n, file) in files.iter().enumerate() {
            // A link to a directory: root cannot read it either, but it can be replaced and removed.
            std::fs::remove_file(file).unwrap();
            std::os::unix::fs::symlink(&f.dir, file).unwrap();
            f.fail(no_apt);
            f.log();
            let (code, _, err) = f.repo(&words);
            assert!(code == 1 && err.contains(&format!("rang repo: cannot read {}: Is a directory", file.display())) && err.ends_with("; nothing was changed\n"), "{err}");
            assert_eq!(std::fs::read_link(file).unwrap(), f.dir);
            assert_eq!(std::fs::read(&files[1 - n]).unwrap(), good[1 - n]);
            assert!(f.log().lines().all(|l| l.starts_with("podman ps ")));
            // ao --deb gives that reason too, and does not call it another key.
            let (code, _, err) = f.call(&["hello"], true);
            assert!(code == 1 && err.contains(&format!("cannot read {}: Is a directory", file.display())) && !err.contains("is not the key"), "{err}");
            std::fs::remove_file(file).unwrap();
            std::fs::write(file, &good[n]).unwrap();
        }
        // A record that is read and makes no sense: it comes back when the add fails, and can be written anew.
        std::fs::write(&files[1], b"nonsense \xff\n").unwrap();
        assert_eq!(f.repo(&words).0, 1);
        assert_eq!(files.each_ref().map(|f| std::fs::read(f).unwrap()), [good[0].clone(), b"nonsense \xff\n".to_vec()]);
        f.fail("");
        assert_eq!(f.repo(&words).0, 0);
        assert_eq!(files.each_ref().map(|f| std::fs::read(f).unwrap()), good);

        std::fs::remove_file(&files[0]).unwrap();
        assert!(f.call(&["hello"], true).2.contains(&format!("{} is missing: rang repo add vscode --key", files[0].display())));
        assert!(f.repo(&["rm", "other", "--yes"]).2.contains("there is no repository other"));
        // The directory cannot be searched: that is not "there is none".
        std::fs::rename(&f.b.repos, f.dir.join("aside")).unwrap();
        std::fs::write(&f.b.repos, "").unwrap();
        let (code, _, err) = f.repo(&["rm", "vscode", "--yes"]);
        assert!(code == 1 && err.contains(&format!("cannot read {}: Not a directory", files[1].display())) && err.ends_with("; nothing was changed\n"), "{err}");
    }

    #[test]
    fn two_that_are_not_in_order_can_be_mended_and_removed_one_after_the_other() {
        let f = Fake::new("repo-two");
        let k = f.key(ONE);
        assert_eq!(f.call(&["hello"], true).0, 0);
        let add = |n: &str| f.repo(&["add", n, URL, "stable", "main", "--key", &k, "--fingerprint", ONE_IS]);
        let mend = |n: &str| f.repo(&["add", n, "--key", &k, "--fingerprint", ONE_IS]);
        // One lost its key, the other has a strange one.
        let spoil = || {
            std::fs::remove_file(f.b.key_file("a")).unwrap();
            std::fs::write(f.b.key_file("b"), pgp::binary(TWO.as_bytes()).unwrap()).unwrap();
        };
        assert_eq!((add("a").0, add("b").0), (0, 0));
        spoil();
        let (code, out, err) = mend("a");
        assert!(code == 0 && out.contains("another one is not in order, and is left as it is: ") && out.contains("rang repo add b --key"), "{out}{err}");
        // The box got the one, and still has a word to say about the other.
        assert!(f.script().contains("rang-repo-a.sources") && !f.script().contains("rang-repo-b.sources") && f.script().contains("rang repo add b --key"));
        assert_eq!(f.call(&["hello"], true).0, 1);
        let (code, out, _) = mend("b");
        assert!(code == 0 && !out.contains("not in order"), "{out}");
        assert_eq!(f.call(&["hello"], true).0, 0);

        // One that is not there yet can be added as well.
        spoil();
        assert_eq!(add("c").0, 0);
        assert!(f.repo(&["rm", "a", "--yes"]).1.contains("rang repo add b --key"));
        assert_eq!(f.call(&["hello"], true).0, 1);
        assert_eq!(f.repo(&["rm", "b", "--yes"]).0, 0);
        assert_eq!(f.call(&["hello"], true).0, 0);
        assert_eq!(f.b.repo_names().unwrap(), ["c"]);
    }

    #[test]
    fn a_repository_that_is_not_there_has_no_address_for_a_new_key() {
        let f = Fake::new("repo-none");
        let k = f.key(ONE);
        let (code, _, err) = f.repo(&["add", "vscode", "--key", &k, "--fingerprint", ONE_IS]);
        assert!(code == 1 && err.contains("there is no repository vscode: its address and its suite are missing"), "{err}");
        // A record that cannot be read can be written anew, and can go.
        std::fs::create_dir_all(&f.b.repos).unwrap();
        std::fs::write(f.b.repo_file("vscode"), "url x\n").unwrap();
        assert!(f.repo(&["add", "vscode", "--key", &k, "--fingerprint", ONE_IS]).2.contains("vscode.repo: not an http or https address"));
        assert_eq!(f.repo(&["add", "vscode", URL, "stable", "main", "--key", &k, "--fingerprint", ONE_IS]).0, 0);
        std::fs::write(f.b.repo_file("vscode"), "url x\n").unwrap();
        assert_eq!(f.repo(&["rm", "vscode", "--yes"]).0, 0);
        assert!(f.b.repo_names().unwrap().is_empty());
    }
}
