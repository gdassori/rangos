//! `ao mise` (T05.7; D05.4 of plan/design/05-software.md): mise, the supported way to get
//! language toolchains (node, python, go, ...), installed for the account that asks.
//!
//! mise is not a package of the system: its program goes to `~/.local/bin/mise`, and what
//! it installs afterwards to `~/.local/share/mise` (its cache to `~/.cache/mise`, what the
//! account chose to `~/.config/mise`), all in the home, at mise's own default places.
//! Nothing here runs as root, nothing is written outside the home, and `/etc` (the record
//! of the system's packages) does not change: a toolchain belongs to the account.
//!
//! The program is the upstream musl build of one release (`VERSION`), taken from that
//! release's archive on GitHub. Before anything is put in place the archive must have the
//! SHA-256 that the release's own `SHASUMS256.txt` lists for it, and the program in it
//! must start and say that it is that release. Both downloads have a time limit, and a
//! failure names the host and the step. A mise that is already there and starts is left as
//! it is, whatever its version: mise updates itself (`mise self-update`).
//!
//! `ao mise <tool>...` then hands the tools to `mise use -g`, which installs them and
//! records them in `~/.config/mise/config.toml`.
//!
//! Prebuilt toolchains only: node, python, ruby and erlang, the four mise can also build
//! from source, are never compiled by this route. `ao mise <tool>...` gives mise the
//! settings for that itself (`PREBUILT_ONLY`, `use_command`), whatever the environment it
//! was called from has. For a mise the person calls, the installer writes the same settings, and the
//! two directories on the PATH, to `/etc/profile.d/mise.sh`, which every login shell reads.
use crate::agent::{json_string, one_line};
use crate::cnf::{command_in, path_dirs};
use crate::pkg::{self, Io};
use crate::{sha256, sub};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// The release `ao mise` installs.
pub const VERSION: &str = "2026.12.18";
/// Where a release's files are downloaded from: `<RELEASES>/v<version>/<file>`.
const RELEASES: &str = "https://github.com/jdx/mise/releases/download";
/// The host of `RELEASES`, for messages. It redirects a download to its storage host.
const HOST: &str = "github.com";
/// The checksum list of a release: one `<sha256>  ./<file>` line per file.
const MANIFEST: &str = "SHASUMS256.txt";
/// The program inside a release archive (mise's own updater reads the same member).
const MEMBER: &str = "mise/bin/mise";

/// A checksum list is a few KiB; more than this is not one.
const MANIFEST_MAX: usize = 256 * 1024;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(60);
/// The whole download of the archive (some tens of MiB) may take this long.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// wget gives up on a connection that stays silent for this many seconds.
const WGET_IDLE_SECS: &str = "30";
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// `mise --version` answers at once; a program that does not is not started again.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// Prebuilt toolchains only: every setting of mise `VERSION` that turns a compile on, off.
/// They are the ones the installer writes to `/etc/profile.d/mise.sh` (a test compares the
/// two).
///
/// The general setting alone does not do it. mise reads `all_compile` only for a language
/// that has no setting of its own ("a tool's own setting takes precedence", settings.toml),
/// and an `all_compile` of false is then the same as none (src/config/settings.rs:
/// `compile.or_else(|| all_compile.then_some(true))`): mise takes a prebuilt toolchain where
/// there is one and compiles where there is none, as for ruby and erlang on musl. Only a
/// language's own false is "fails when none exists". So the four are set, not removed; and a
/// variable wins over what a config file of mise says. What is built by nature, whatever
/// these say (a crate with `cargo:`, a Go module with `go:`), is not covered.
const PREBUILT_ONLY: [(&str, &str); 5] = [
    ("MISE_ALL_COMPILE", "false"),
    ("MISE_NODE_COMPILE", "false"),
    ("MISE_PYTHON_COMPILE", "false"),
    ("MISE_RUBY_COMPILE", "false"),
    ("MISE_ERLANG_COMPILE", "false"),
];
/// Where there is no bash: mise replaces the npm of a node it installs with a bash script,
/// and the install of node fails when that cannot run.
const WITHOUT_BASH: (&str, &str) = ("MISE_NODE_NPM_SHIM", "false");

/// The word that names this route.
pub const ROUTE: &str = "mise";

/// What a package request of `ao` that has the word `mise` in it is.
#[derive(Debug, PartialEq, Eq)]
pub enum Word {
    /// A request for this route: `run` with these words.
    Route(Vec<String>),
    /// `mise` where a package name is expected, and no `--core`: refused (`NOT_A_PACKAGE`).
    NotAPackage,
    /// Nothing to do with this route: a package request like any other.
    Package,
}

/// What `ao` says to `ao add mise` and its like, before it exits with status 2.
pub const NOT_A_PACKAGE: &str = "ao: mise is a route of ao, not a package to install: `ao mise` installs mise for this account, `ao mise <tool>` a toolchain through it; the package of that name is asked for with --core; nothing was changed";

/// The one place where `ao` tells the route `mise` from a package of that name. `args` are
/// the words of a package request: all of them for the shorthand (`ao [flags] <name>...`,
/// `shorthand`), or what follows `add` or `try`.
///
/// - The first word that is not a flag is `mise`, in the shorthand: the route, whatever
///   flags stand before it (`ao --yes mise`, `ao -y mise node@22`, `ao --json mise`). The
///   flags and the words after it are the route's own, as after `ao mise`.
/// - `mise` anywhere else a package name is expected (`ao add mise`, `ao try mise`,
///   `ao htop mise`): refused, so that the package of that name, which is large and is not
///   what gives this system its toolchains, is never installed by a slip.
/// - `--core` among the flags names the route for packages, and with it `mise` is the
///   package: `ao --core mise` is the one way to ask for it.
pub fn word(args: &[String], shorthand: bool) -> Word {
    let mut flags = true;
    let mut core = false;
    let mut first = None;
    let mut named = false;
    for (i, a) in args.iter().enumerate() {
        if flags && a.starts_with('-') {
            match a.as_str() {
                "--" => flags = false,
                "--core" => core = true,
                _ => {}
            }
            continue;
        }
        first.get_or_insert(i);
        named |= a == ROUTE;
    }
    match first {
        _ if core || !named => Word::Package,
        Some(i) if shorthand && args[i] == ROUTE => Word::Route(args[..i].iter().chain(&args[i + 1..]).cloned().collect()),
        _ => Word::NotAPackage,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Args {
    pub tools: Vec<String>,
    pub yes: bool,
    pub json: bool,
}

/// A tool as mise names one, with an optional backend and version: `node`, `node@22`,
/// `python@3.13`, `npm:prettier`, `aqua:BurntSushi/ripgrep@15`. Nothing that could be read
/// as an option (a leading `-`) and no character outside those such names are made of.
pub fn valid_tool(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 128
        && b[0].is_ascii_alphanumeric()
        && b.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-' | b':' | b'/' | b'@'))
}

/// `s` made safe to print in an error message: control characters escaped, cut at 60.
fn printable(s: &str) -> String {
    s.chars().take(60).flat_map(char::escape_default).collect()
}

/// Parses what follows `ao mise`. Flags: `--yes`/`-y`, `--json`, and `--` to end the flags.
/// Every other word must be a tool; none at all means mise itself and nothing else.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args { tools: Vec::new(), yes: false, json: false };
    let mut flags = true;
    for w in args {
        if flags && w.starts_with('-') {
            match w.as_str() {
                "--" => flags = false,
                "--yes" | "-y" => a.yes = true,
                "--json" => a.json = true,
                _ => return Err(format!("unknown flag: {}", printable(w))),
            }
            continue;
        }
        if !valid_tool(w) {
            return Err(format!("not a tool name: {}", printable(w)));
        }
        if !a.tools.contains(w) {
            a.tools.push(w.clone());
        }
    }
    Ok(a)
}

/// The archive of release `version` for a machine of architecture `arch` (as Rust names
/// it), built for musl: the C library of this system. `None` for an architecture mise has
/// no such build for.
pub fn asset(version: &str, arch: &str) -> Option<String> {
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    Some(format!("mise-v{version}-linux-{arch}-musl.tar.gz"))
}

/// The SHA-256 a checksum list gives for `file`: a line `<sha256>  <file>`, the name as
/// sha256sum writes it (`./<file>`, `*<file>` for binary mode, or bare). `None` if the list
/// does not name the file with a well-formed SHA-256, or names it with two different ones.
pub fn listed_sha256<'a>(manifest: &'a str, file: &str) -> Option<&'a str> {
    let mut found = None;
    for l in manifest.lines() {
        let mut f = l.split_whitespace();
        let (Some(hash), Some(name), None) = (f.next(), f.next(), f.next()) else { continue };
        let name = name.strip_prefix('*').unwrap_or(name);
        let name = name.strip_prefix("./").unwrap_or(name);
        if name != file {
            continue;
        }
        let ok = hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
        if !ok || found.is_some_and(|h| h != hash) {
            return None;
        }
        found = Some(hash);
    }
    found
}

/// The version `mise --version` reports: the first word of its first line, when that is a
/// version (`2026.12.18 linux-x64 (2026-12-25)`).
pub fn version_word(output: &[u8]) -> Option<String> {
    let line = one_line(output);
    let word = line.split_whitespace().next()?;
    let ok = word.as_bytes()[0].is_ascii_digit() && word.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'+'));
    ok.then(|| word.to_string())
}

/// The directory mise's program goes to, in the home `home` names (`$HOME`).
pub fn bin_dir(home: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    let home = home.map(Path::new).filter(|h| h.is_absolute() && h.is_dir());
    let home = home.ok_or("ao mise: no home directory to install mise in ($HOME is not set, or is not a directory); nothing was changed")?;
    Ok(home.join(".local/bin"))
}

/// Where the files of a release come from: the real one downloads them, a test hands out
/// files it made.
pub trait Source {
    /// The release's checksum list, as text.
    fn manifest(&self) -> Result<String, String>;
    /// Writes the release's file `name` to `to`.
    fn file(&self, name: &str, to: &Path) -> Result<(), String>;
}

/// The release `version` on GitHub, downloaded with wget. `log` is a file wget's own
/// messages go to: the last of them is the reason given when a download fails.
struct Download<'a> {
    version: &'a str,
    log: &'a Path,
}

impl Download<'_> {
    fn url(&self, name: &str) -> String {
        format!("{RELEASES}/v{}/{name}", self.version)
    }

    fn wget(&self, name: &str, to: &str) -> Result<Command, String> {
        let log = File::create(self.log).map_err(|e| format!("ao mise: cannot write {}: {e}; nothing was changed", self.log.display()))?;
        let mut c = Command::new("wget");
        c.args(["-q", "-T", WGET_IDLE_SECS, "-O", to, &self.url(name)]).current_dir("/").stderr(log);
        Ok(c)
    }

    /// What to say when the download of `name` failed (`timeout`: it was stopped).
    fn failure(&self, name: &str, timeout: Option<Duration>) -> String {
        let said = std::fs::read(self.log).unwrap_or_default();
        let said = String::from_utf8_lossy(&said).lines().rev().map(|l| one_line(l.as_bytes())).find(|l| !l.is_empty());
        let why = match (timeout, said) {
            (Some(t), _) => format!("wget could not be started, or was not done after {} s", t.as_secs()),
            (None, Some(said)) => said,
            (None, None) => "wget failed and said nothing".to_string(),
        };
        format!("ao mise: the download of {name} of mise {} from {HOST} failed ({why}); nothing was changed", self.version)
    }
}

impl Source for Download<'_> {
    fn manifest(&self) -> Result<String, String> {
        let mut c = self.wget(MANIFEST, "-")?;
        match sub::capture(&mut c, MANIFEST_MAX, MANIFEST_TIMEOUT) {
            Some((true, text)) if text.len() <= MANIFEST_MAX => Ok(String::from_utf8_lossy(&text).into_owned()),
            Some((true, _)) => Err(format!("ao mise: what {HOST} answered for {MANIFEST} of mise {} is not a checksum list (too large); nothing was changed", self.version)),
            Some((false, _)) => Err(self.failure(MANIFEST, None)),
            None => Err(self.failure(MANIFEST, Some(MANIFEST_TIMEOUT))),
        }
    }

    fn file(&self, name: &str, to: &Path) -> Result<(), String> {
        let to = to.to_str().ok_or_else(|| format!("ao mise: {} is not a path wget can be given; nothing was changed", to.display()))?;
        let mut c = self.wget(name, to)?;
        match sub::status(c.stdout(Stdio::null()), DOWNLOAD_TIMEOUT) {
            Some(true) => Ok(()),
            Some(false) => Err(self.failure(name, None)),
            None => Err(self.failure(name, Some(DOWNLOAD_TIMEOUT))),
        }
    }
}

/// The name of the scratch directory of the run with process id `pid`.
const SCRATCH: &str = ".ao-mise.";

/// A directory of this run's own, next to where the program goes (the same filesystem: the
/// program is moved into place, never copied there), removed with everything in it when
/// the run is over, however it ends.
struct Scratch(PathBuf);

impl Scratch {
    /// `procs`: the directory that has an entry for every running process (`/proc`).
    fn new(bin: &Path, procs: &Path) -> Result<Scratch, String> {
        let nothing = "nothing was changed";
        std::fs::create_dir_all(bin).map_err(|e| format!("ao mise: cannot create {}: {e}; {nothing}", bin.display()))?;
        // What a run that was killed left behind (some hundred MiB): the directory of a
        // process that is no longer there, or of one that now has this run's own id.
        let me = std::process::id().to_string();
        for entry in std::fs::read_dir(bin).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|n| n.strip_prefix(SCRATCH)) else { continue };
            let a_pid = !pid.is_empty() && pid.bytes().all(|c| c.is_ascii_digit());
            if a_pid && (pid == me || !procs.join(pid).exists()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
        let path = bin.join(format!("{SCRATCH}{me}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path).map_err(|e| format!("ao mise: cannot create {}: {e}; {nothing}", path.display()))?;
        Ok(Scratch(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The version of the mise at `program`, if it starts and says one.
fn version_at(program: &Path) -> Option<String> {
    match sub::capture(Command::new(program).arg("--version").stderr(Stdio::null()), 4096, START_TIMEOUT) {
        Some((true, out)) => version_word(&out),
        _ => None,
    }
}

/// `mise use -g <tools>` with the mise at `program`, each tool an argument of its own, in
/// the environment `caller`. What makes it prebuilt only is set here over what the caller
/// has: a service, the launcher or an agent has read no login profile, and a caller that
/// asks for a compile of a toolchain, of all or of one language, gets none from this route
/// (`mise` itself is there for that).
fn use_command(program: &Path, tools: &[String], caller: impl Iterator<Item = (OsString, OsString)>) -> Command {
    let caller: Vec<_> = caller.collect();
    let path = caller.iter().find(|(name, _)| name == OsStr::new("PATH")).map(|(_, dirs)| path_dirs(dirs)).unwrap_or_default();
    let mut mise = Command::new(program);
    mise.args(["use", "-g"]).args(tools).env_clear().envs(caller).envs(PREBUILT_ONLY);
    if !path.iter().any(|dir| command_in(dir, "bash").is_some()) {
        mise.env(WITHOUT_BASH.0, WITHOUT_BASH.1);
    }
    mise
}

/// What an install put in place.
#[derive(Debug, PartialEq, Eq)]
pub struct Installed {
    pub archive: String,
    pub archive_bytes: u64,
    pub sha256: String,
    pub program_bytes: u64,
}

/// Installs the mise of release `version` from `source` as `target`, working in `scratch`
/// (a directory on the filesystem of `target`). The archive must have the SHA-256 the
/// release lists for it, and its program must start and report `version`; only then is
/// the program moved to `target`. On an error nothing is at `target` that was not there.
pub fn install(source: &dyn Source, version: &str, arch: &str, scratch: &Path, target: &Path) -> Result<Installed, String> {
    let refused = "refused, nothing was installed";
    let name = asset(version, arch).ok_or_else(|| format!("ao mise: mise has no musl build for this machine ({arch}); nothing was changed"))?;
    let manifest = source.manifest()?;
    let listed = listed_sha256(&manifest, &name)
        .ok_or_else(|| format!("ao mise: the {MANIFEST} of mise {version} on {HOST} does not list {name} with one SHA-256; {refused}"))?;
    let archive = scratch.join(&name);
    source.file(&name, &archive)?;
    let unreadable = |e: std::io::Error| format!("ao mise: cannot read the downloaded {name}: {e}; {refused}");
    let (got, archive_bytes) = sha256::hex_of(&mut File::open(&archive).map_err(unreadable)?).map_err(unreadable)?;
    if got != listed {
        return Err(format!("ao mise: the {name} downloaded from {HOST} is not the one its release lists (sha256 {got}, listed {listed}); {refused}"));
    }
    // One member, written to a file of this run: no path of the archive is ever created.
    let program = scratch.join("mise");
    let unpacked = {
        let into = File::create(&program).map_err(|e| format!("ao mise: cannot write {}: {e}; {refused}", program.display()))?;
        let mut tar = Command::new("tar");
        tar.arg("-xzO").arg("-f").arg(&archive).arg(MEMBER).current_dir("/").stdout(into).stderr(Stdio::null());
        sub::status(&mut tar, EXTRACT_TIMEOUT) == Some(true)
        // The file is closed here, with the command that held it: a program that is still
        // open for writing cannot be started.
    };
    let program_bytes = std::fs::metadata(&program).map(|m| m.len()).unwrap_or(0);
    if !unpacked || program_bytes == 0 {
        return Err(format!("ao mise: {name} cannot be unpacked, or has no {MEMBER} in it; {refused}"));
    }
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("ao mise: cannot make {} executable: {e}; {refused}", program.display()))?;
    match version_at(&program) {
        Some(v) if v == version => {}
        Some(v) => return Err(format!("ao mise: the program in {name} says it is mise {v}, not {version}; {refused}")),
        None => return Err(format!("ao mise: the program in {name} does not start on this system; {refused}")),
    }
    std::fs::rename(&program, target).map_err(|e| format!("ao mise: cannot put the program at {}: {e}; {refused}", target.display()))?;
    Ok(Installed { archive: name, archive_bytes, sha256: got, program_bytes })
}

fn mib(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}

/// `ao mise [--yes] [--json] [<tool>...]` as typed by the user. Exit codes: D03.14.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => {
            let _ = writeln!(err, "ao mise: {e}");
            return 2;
        }
    };
    let mut io = Io { out, err, json: a.json };
    if pkg::is_root() {
        io.fail("ao mise: mise belongs to an account and is installed in its home: run this as that account, not as root; nothing was changed");
        return 1;
    }
    let bin = match bin_dir(std::env::var_os("HOME").as_deref()) {
        Ok(b) => b,
        Err(msg) => {
            io.fail(&msg);
            return 1;
        }
    };
    let target = bin.join("mise");
    let arch = std::env::consts::ARCH;
    let tools = a.tools.join(" ");
    // D05.1: the route and the plan are printed before anything happens.
    let there = version_at(&target);
    match &there {
        Some(v) if a.tools.is_empty() => {
            io.say(&format!("ao: route mise: mise {v} is installed ({}); nothing to do", target.display()));
            if a.json {
                let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"mise\",\"route\":\"mise\",\"version\":{},\"path\":{},\"installed\":false,\"tools\":[]}}", json_string(v), json_string(&target.to_string_lossy()));
            }
            return 0;
        }
        Some(v) => io.say(&format!("ao: route mise: {tools} (mise {v}, {})", target.display())),
        None => {
            let Some(name) = asset(VERSION, arch) else {
                io.fail(&format!("ao mise: mise has no musl build for this machine ({arch}); nothing was changed"));
                return 1;
            };
            let what = if a.tools.is_empty() { format!("mise {VERSION}") } else { format!("mise {VERSION}, then {tools}") };
            io.say(&format!("ao: route mise: {what}"));
            if target.exists() {
                io.say(&format!("ao: {} is there and does not start: it is replaced", target.display()));
            }
            io.say(&format!(
                "ao: plan: download {name} from {HOST}, check it against the SHA-256 its release lists for it ({MANIFEST}), and put its program at {} for this account; nothing runs as root and nothing in /etc changes",
                target.display()
            ));
        }
    }
    if !a.tools.is_empty() {
        io.say(&format!("ao: plan: mise use -g {tools}: mise installs what is missing under ~/.local/share/mise and records the tools in ~/.config/mise/config.toml"));
    }
    if let Err(status) = io.confirm(a.yes) {
        return status;
    }
    let mut fresh = false;
    let version = match there {
        Some(v) => v,
        None => {
            let scratch = match Scratch::new(&bin, Path::new("/proc")) {
                Ok(s) => s,
                Err(msg) => {
                    io.fail(&msg);
                    return 1;
                }
            };
            let log = scratch.0.join("wget.log");
            let source = Download { version: VERSION, log: &log };
            match install(&source, VERSION, arch, &scratch.0, &target) {
                Ok(done) => {
                    io.say(&format!("ao: {}: {} MiB, sha256 {}, as its release lists it", done.archive, mib(done.archive_bytes), done.sha256));
                    io.say(&format!("ao: installed mise {VERSION}: {} ({} MiB)", target.display(), mib(done.program_bytes)));
                }
                Err(msg) => {
                    io.fail(&msg);
                    return 1;
                }
            }
            let on_path = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d == bin));
            if !on_path {
                io.say(&format!("ao: {} is not on the PATH of this session: log in again, or call {}", bin.display(), target.display()));
            }
            fresh = true;
            VERSION.to_string()
        }
    };
    if !a.tools.is_empty() {
        let _ = io.out.flush();
        let mut mise = use_command(&target, &a.tools, std::env::vars_os());
        if a.json {
            // stdout carries the JSON line only: what mise prints there goes to stderr.
            match std::io::stderr().as_fd().try_clone_to_owned() {
                Ok(fd) => mise.stdout(fd),
                Err(_) => mise.stdout(Stdio::null()),
            };
        }
        match mise.status() {
            Ok(s) if s.success() => {}
            Ok(s) => {
                io.fail(&format!("ao mise: mise use -g {tools} failed ({s}); what mise printed above says why"));
                return 1;
            }
            Err(e) => {
                io.fail(&format!("ao mise: cannot start {}: {e}", target.display()));
                return 1;
            }
        }
    }
    if a.json {
        let _ = writeln!(
            io.out,
            "{{\"ok\":true,\"verb\":\"mise\",\"route\":\"mise\",\"version\":{},\"path\":{},\"installed\":{fresh},\"tools\":{}}}",
            json_string(&version),
            json_string(&target.to_string_lossy()),
            pkg::json_names(&a.tools)
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn args(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_words_after_mise_are_flags_and_tools() {
        assert_eq!(parse(&args(&[])).unwrap(), Args { tools: vec![], yes: false, json: false });
        assert_eq!(parse(&args(&["--yes", "node@22", "--json", "node@22", "python@3.13"])).unwrap(), Args { tools: args(&["node@22", "python@3.13"]), yes: true, json: true });
        assert_eq!(parse(&args(&["-y", "--", "npm:prettier"])).unwrap(), Args { tools: args(&["npm:prettier"]), yes: true, json: false });
        assert_eq!(parse(&args(&["--force"])).unwrap_err(), "unknown flag: --force");
        // after `--` a word with a dash in front is still not a tool
        assert_eq!(parse(&args(&["--", "--global"])).unwrap_err(), "not a tool name: --global");
        assert_eq!(parse(&args(&["node;id"])).unwrap_err(), "not a tool name: node;id");
        assert_eq!(parse(&args(&["a\nb"])).unwrap_err(), "not a tool name: a\\nb");
    }

    #[test]
    fn the_word_mise_after_flags_is_the_route_with_those_flags() {
        let route = |l: &[&str]| match word(&args(l), true) {
            Word::Route(to) => parse(&to),
            other => panic!("{l:?} is not the route: {other:?}"),
        };
        let wanted = |tools: &[&str], yes: bool, json: bool| Ok(Args { tools: args(tools), yes, json });
        // every flag the dispatcher takes in first place, before the word
        assert_eq!(route(&["--yes", "mise"]), wanted(&[], true, false));
        assert_eq!(route(&["-y", "mise"]), wanted(&[], true, false));
        assert_eq!(route(&["--json", "mise"]), wanted(&[], false, true));
        assert_eq!(route(&["--json", "--yes", "mise"]), wanted(&[], true, true));
        assert_eq!(route(&["--", "mise"]), wanted(&[], false, false));
        // ... and the same with tools, and flags, after it
        assert_eq!(route(&["--yes", "mise", "node@22"]), wanted(&["node@22"], true, false));
        assert_eq!(route(&["-y", "mise", "node@22", "python@3.13"]), wanted(&["node@22", "python@3.13"], true, false));
        assert_eq!(route(&["--json", "mise", "--yes", "node@22"]), wanted(&["node@22"], true, true));
        assert_eq!(route(&["-y", "mise", "--", "npm:prettier"]), wanted(&["npm:prettier"], true, false));
        // a tool may be called mise: only the first word names the route
        assert_eq!(route(&["--yes", "mise", "mise"]), wanted(&["mise"], true, false));
        // what the route does not take is its own usage error, not a package request
        assert_eq!(route(&["--yes", "--frob", "mise"]), Err("unknown flag: --frob".to_string()));
        assert_eq!(route(&["--yes", "mise", "node;id"]), Err("not a tool name: node;id".to_string()));
    }

    #[test]
    fn mise_where_a_package_name_is_expected_is_refused_unless_core_is_named() {
        // after add or try, the word is never the route
        for l in [&["mise"][..], &["--yes", "mise"], &["mise", "--yes"], &["htop", "mise"], &["--", "mise"], &["--json", "htop", "mise", "jq"]] {
            assert_eq!(word(&args(l), false), Word::NotAPackage, "{l:?}");
        }
        // in the shorthand, behind another package
        for l in [&["htop", "mise"][..], &["--yes", "htop", "mise"], &["--yes", "htop", "--", "mise"]] {
            assert_eq!(word(&args(l), true), Word::NotAPackage, "{l:?}");
        }
        // --core names the route for packages: there mise is the package of that name
        for l in [&["--core", "mise"][..], &["--yes", "--core", "mise"], &["mise", "--core"], &["--core", "htop", "mise"]] {
            assert_eq!(word(&args(l), true), Word::Package, "{l:?}");
            assert_eq!(word(&args(l), false), Word::Package, "{l:?}");
        }
        // ... but not after the end of the flags, where --core is a word like any other
        assert_eq!(word(&args(&["--", "--core", "mise"]), false), Word::NotAPackage);
        // no mise in it: a package request like any other; a name that only contains the word too
        for l in [&[][..], &["htop"], &["--yes", "htop", "jq"], &["--yes"], &["mise-doc"], &["--yes", "promise"], &["--mise"], &["MISE"]] {
            assert_eq!(word(&args(l), true), Word::Package, "{l:?}");
            assert_eq!(word(&args(l), false), Word::Package, "{l:?}");
        }
        assert!(NOT_A_PACKAGE.starts_with("ao: mise is a route") && NOT_A_PACKAGE.ends_with("nothing was changed") && !NOT_A_PACKAGE.contains('\n'));
    }

    #[test]
    fn a_tool_name_is_made_of_the_characters_tool_names_are_made_of() {
        for ok in ["node", "node@22", "node@lts", "python@3.13.1", "npm:prettier", "aqua:BurntSushi/ripgrep@15.1.0", "go@1.25", "cargo:eza", "c++"] {
            assert!(valid_tool(ok), "{ok}");
        }
        for bad in ["", "-g", "--yes", "@22", "node 22", "node$(id)", "node;id", "node=22", "a|b", "../x", "/bin/sh", "node\n", "node\"", "node'", "node*", "node~1"] {
            assert!(!valid_tool(bad), "{bad}");
        }
        assert!(valid_tool(&"a".repeat(128)) && !valid_tool(&"a".repeat(129)));
    }

    #[test]
    fn the_archive_is_the_musl_build_of_the_machine() {
        assert_eq!(asset("2026.12.18", "x86_64").as_deref(), Some("mise-v2026.12.18-linux-x64-musl.tar.gz"));
        assert_eq!(asset("2026.12.18", "aarch64").as_deref(), Some("mise-v2026.12.18-linux-arm64-musl.tar.gz"));
        assert_eq!(asset("2026.12.18", "riscv64"), None);
        // the release this program installs has an archive for the machine it is built for
        assert!(VERSION.split('.').count() == 3 && VERSION.bytes().all(|c| c.is_ascii_digit() || c == b'.'));
        assert!(RELEASES.starts_with(&format!("https://{HOST}/")));
    }

    #[test]
    fn the_checksum_of_a_file_is_read_from_the_list_of_its_release() {
        let h = "a".repeat(64);
        let g = "b".repeat(64);
        let name = "mise-v1.2.3-linux-x64-musl.tar.gz";
        // as sha256sum writes the names of a release: ./<file>
        let list = format!("{g}  ./mise-v1.2.3-linux-x64-musl\n{h}  ./{name}\n{g}  ./{name}.sig\n{g}  ./mise-v1.2.3-linux-x64.tar.gz\n");
        assert_eq!(listed_sha256(&list, name), Some(h.as_str()));
        assert_eq!(listed_sha256(&format!("{h}  {name}\n"), name), Some(h.as_str()));
        assert_eq!(listed_sha256(&format!("{h} *{name}\r\n"), name), Some(h.as_str()));
        assert_eq!(listed_sha256(&format!("{h}  ./{name}\n{h}  {name}\n"), name), Some(h.as_str()));
        // not listed; listed under a longer or another name only
        assert_eq!(listed_sha256("", name), None);
        assert_eq!(listed_sha256(&format!("{h}  ./{name}.sig\n{h}  ./x/{name}\n{h}  ./{name} x\n"), name), None);
        // not a SHA-256: too short, upper case, not hexadecimal
        for bad in ["a".repeat(63), "A".repeat(64), "g".repeat(64)] {
            assert_eq!(listed_sha256(&format!("{bad}  ./{name}\n"), name), None);
        }
        // two different checksums for the one file: neither is taken
        assert_eq!(listed_sha256(&format!("{h}  ./{name}\n{g}  ./{name}\n"), name), None);
        assert_eq!(listed_sha256(&format!("{h}  ./{name}\n{}  ./{name}\n", "z".repeat(64)), name), None);
    }

    #[test]
    fn the_version_is_the_first_word_mise_prints() {
        assert_eq!(version_word(b"2026.12.18 linux-x64 (2026-12-25)\n").as_deref(), Some("2026.12.18"));
        assert_eq!(version_word(b"2026.12.18\nmise WARN a newer version is there\n").as_deref(), Some("2026.12.18"));
        assert_eq!(version_word(b"2027.1.0-DEBUG linux-x64\n").as_deref(), Some("2027.1.0-DEBUG"));
        assert_eq!(version_word(b""), None);
        assert_eq!(version_word(b"\n2026.12.18\n"), None);
        assert_eq!(version_word(b"mise 2026.12.18\n"), None);
        assert_eq!(version_word(b"1.0;id\n"), None);
    }

    #[test]
    fn mise_goes_to_the_home_of_the_account() {
        let tmp = std::env::temp_dir();
        assert_eq!(bin_dir(Some(tmp.as_os_str())).unwrap(), tmp.join(".local/bin"));
        for none in [None, Some(std::ffi::OsStr::new("")), Some(std::ffi::OsStr::new("relative/home")), Some(std::ffi::OsStr::new("/nonexistent/home"))] {
            let e = bin_dir(none).unwrap_err();
            assert!(e.starts_with("ao mise: no home directory") && e.ends_with("nothing was changed"), "{e}");
        }
    }

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> TestDir {
            let dir = std::env::temp_dir().join(format!("ao-mise-{name}-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("bin")).unwrap();
            TestDir(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A release made here: a directory with the archive (its program a script that prints
    /// `says`, at `member`) and the checksum list `manifest` (`@` stands for the archive's
    /// real SHA-256). Counts how often the archive was asked for.
    struct Fake {
        dir: PathBuf,
        manifest: String,
        files: Cell<u32>,
    }

    const NAME: &str = "mise-v2026.12.18-linux-x64-musl.tar.gz";

    impl Fake {
        fn new(dir: &Path, member: &str, says: &str, manifest: &str) -> Fake {
            let tree = dir.join("tree");
            let program = tree.join(member);
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(&program, format!("#!/bin/sh\n{says}\n")).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let top = member.split('/').next().unwrap();
            let made = Command::new("tar").arg("-czf").arg(dir.join(NAME)).arg("-C").arg(&tree).arg(top).status().unwrap();
            assert!(made.success());
            let real = sha256::hex(&std::fs::read(dir.join(NAME)).unwrap());
            Fake { dir: dir.to_path_buf(), manifest: manifest.replace('@', &real), files: Cell::new(0) }
        }
    }

    impl Source for Fake {
        fn manifest(&self) -> Result<String, String> {
            Ok(self.manifest.clone())
        }
        fn file(&self, name: &str, to: &Path) -> Result<(), String> {
            self.files.set(self.files.get() + 1);
            std::fs::copy(self.dir.join(name), to).map(|_| ()).map_err(|e| format!("no {name}: {e}"))
        }
    }

    /// Runs `install` against a release made by `Fake::new` with these arguments; gives
    /// the result, what is at the target afterwards, and how often the archive was fetched.
    fn installed_from(name: &str, member: &str, says: &str, manifest: &str) -> (Result<Installed, String>, Option<String>, u32) {
        let dir = TestDir::new(name);
        let fake = Fake::new(&dir.0, member, says, manifest);
        let scratch = dir.0.join("bin/.scratch");
        std::fs::create_dir(&scratch).unwrap();
        let target = dir.0.join("bin/mise");
        let got = install(&fake, "2026.12.18", "x86_64", &scratch, &target);
        (got, std::fs::read_to_string(&target).ok(), fake.files.get())
    }

    #[test]
    fn a_release_whose_archive_is_the_listed_one_and_starts_is_installed() {
        let (got, at_target, fetched) = installed_from("good", MEMBER, "echo '2026.12.18 linux-x64 (test)'", &format!("{}  ./other\n@  ./{NAME}\n", "0".repeat(64)));
        let done = got.unwrap();
        assert_eq!(done.archive, NAME);
        assert_eq!(done.sha256.len(), 64);
        assert!(done.archive_bytes > 0 && done.program_bytes > 0);
        assert_eq!(at_target.as_deref(), Some("#!/bin/sh\necho '2026.12.18 linux-x64 (test)'\n"));
        assert_eq!(fetched, 1);
    }

    #[test]
    fn an_archive_that_is_not_the_listed_one_is_refused_before_it_is_unpacked() {
        // The program would leave a file behind if it were ever started.
        let marker = std::env::temp_dir().join(format!("ao-mise-ran-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let says = format!(": > {}; echo 2026.12.18", marker.display());
        let (got, at_target, fetched) = installed_from("wrong", MEMBER, &says, &format!("{}  ./{NAME}\n", "0".repeat(64)));
        let e = got.unwrap_err();
        assert!(e.starts_with(&format!("ao mise: the {NAME} downloaded from github.com is not the one its release lists (sha256 ")), "{e}");
        assert!(e.contains(&format!("listed {}", "0".repeat(64))) && e.ends_with("refused, nothing was installed") && !e.contains('\n'), "{e}");
        assert_eq!(at_target, None);
        assert_eq!(fetched, 1);
        assert!(!marker.exists(), "the program of a refused archive was started");
    }

    #[test]
    fn a_release_that_does_not_list_the_archive_is_refused_before_anything_is_fetched() {
        for manifest in [String::new(), format!("@  ./{NAME}.sig\n"), format!("@  ./{NAME}\n{}  ./{NAME}\n", "0".repeat(64)), "not a list".to_string()] {
            let (got, at_target, fetched) = installed_from("unlisted", MEMBER, "echo 2026.12.18", &manifest);
            let e = got.unwrap_err();
            assert_eq!(e, format!("ao mise: the SHASUMS256.txt of mise 2026.12.18 on github.com does not list {NAME} with one SHA-256; refused, nothing was installed"));
            assert_eq!((at_target, fetched), (None, 0));
        }
    }

    #[test]
    fn an_archive_without_the_program_or_with_another_one_is_refused() {
        let listed = format!("@  ./{NAME}\n");
        let (got, at_target, _) = installed_from("nomember", "mise/bin/other", "echo 2026.12.18", &listed);
        assert_eq!(got.unwrap_err(), format!("ao mise: {NAME} cannot be unpacked, or has no mise/bin/mise in it; refused, nothing was installed"));
        assert_eq!(at_target, None);
        let (got, at_target, _) = installed_from("other", MEMBER, "echo '2026.1.1 linux-x64'", &listed);
        assert_eq!(got.unwrap_err(), format!("ao mise: the program in {NAME} says it is mise 2026.1.1, not 2026.12.18; refused, nothing was installed"));
        assert_eq!(at_target, None);
        let (got, at_target, _) = installed_from("dead", MEMBER, "exit 1", &listed);
        assert_eq!(got.unwrap_err(), format!("ao mise: the program in {NAME} does not start on this system; refused, nothing was installed"));
        assert_eq!(at_target, None);
    }

    /// A program at `dir/name`, a script with these lines. The shell writes it, not this
    /// process: a file that another test's child still holds open cannot be started.
    fn script(dir: &Path, name: &str, lines: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let to = dir.join(name);
        let made = Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&to).arg(lines).status().unwrap();
        assert!(made.success());
        to
    }

    fn env_of(l: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        l.iter().map(|(n, v)| (n.into(), v.into())).collect()
    }

    #[test]
    fn mise_gets_the_tools_and_the_prebuilt_settings_whatever_the_caller_has() {
        let dir = TestDir::new("flags");
        let seen = dir.0.join("seen");
        // A stand-in for mise: what it was called with, one line each.
        let mise = script(
            &dir.0.join("home/.local/bin"),
            "mise",
            "{ for a in \"$@\"; do echo \"arg [$a]\"; done\n\
             echo \"all [${MISE_ALL_COMPILE-unset}] node [${MISE_NODE_COMPILE-unset}] python [${MISE_PYTHON_COMPILE-unset}]\"\n\
             echo \"ruby [${MISE_RUBY_COMPILE-unset}] erlang [${MISE_ERLANG_COMPILE-unset}] npm [${MISE_NODE_NPM_SHIM-unset}] other [${OTHER-unset}]\"; } > \"$SEEN\"",
        );
        script(&dir.0.join("with"), "bash", "exit 1");
        std::fs::create_dir(dir.0.join("without")).unwrap();
        // A file named bash that nobody may execute is no bash.
        std::fs::write(dir.0.join("without/bash"), "").unwrap();
        let tools = args(&["node@22", "npm:prettier", "python@3.13"]);
        let words = "arg [use]\narg [-g]\narg [node@22]\narg [npm:prettier]\narg [python@3.13]\n";
        let none: &[(&str, &str)] = &[];
        let compile = &[
            ("MISE_ALL_COMPILE", "true"),
            ("MISE_NODE_COMPILE", "true"),
            ("MISE_PYTHON_COMPILE", "true"),
            ("MISE_RUBY_COMPILE", "true"),
            ("MISE_ERLANG_COMPILE", "true"),
            ("MISE_NODE_NPM_SHIM", "true"),
        ][..];
        // One language only: mise would follow it, whatever the general setting says.
        let python = &[("MISE_PYTHON_COMPILE", "true")][..];
        // (the directory on the PATH, what the caller has set, the npm setting mise gets)
        for (path, set, npm) in [("without", none, "false"), ("without", compile, "false"), ("with", none, "unset"), ("with", compile, "true"), ("with", python, "unset")] {
            let path_dir = dir.0.join(path);
            let mut caller = env_of(&[("PATH", path_dir.to_str().unwrap()), ("SEEN", seen.to_str().unwrap()), ("OTHER", "kept")]);
            caller.extend(env_of(set));
            let _ = std::fs::remove_file(&seen);
            assert!(use_command(&mise, &tools, caller.into_iter()).status().unwrap().success());
            assert_eq!(
                std::fs::read_to_string(&seen).unwrap(),
                format!("{words}all [false] node [false] python [false]\nruby [false] erlang [false] npm [{npm}] other [kept]\n"),
                "PATH: {path}, the caller has {set:?}"
            );
        }
    }

    // The settings are in two places, for two callers: here, and in the profile the installer
    // writes for a mise the person calls. The profile is run by a shell that has nothing set,
    // with and without bash, and every MISE_ variable it leaves is compared.
    #[test]
    fn the_login_profile_sets_what_ao_mise_sets() {
        let installer = include_str!("../../overlay/usr/sbin/installer");
        let (_, rest) = installer.split_once("<<'MISEPROFILE'\n").unwrap();
        let (profile, _) = rest.split_once("\nMISEPROFILE\n").unwrap();
        let dir = TestDir::new("profile");
        let file = dir.0.join("mise.sh");
        std::fs::write(&file, profile).unwrap();
        script(&dir.0.join("with"), "bash", "exit 1");
        std::fs::create_dir(dir.0.join("without")).unwrap();
        for (path, count) in [("with", 5), ("without", 6)] {
            let caller = env_of(&[("PATH", dir.0.join(path).to_str().unwrap()), ("HOME", dir.0.to_str().unwrap())]);
            let shell = Command::new("/bin/sh").args(["-c", ". \"$1\"; export -p", "sh"]).arg(&file).env_clear().envs(caller.clone()).output().unwrap();
            let mut profile: Vec<(String, String)> = String::from_utf8(shell.stdout)
                .unwrap()
                .lines()
                .filter_map(|l| l.find("MISE_").and_then(|at| l[at..].split_once('=')))
                .map(|(name, value)| (name.to_string(), value.trim_matches(['"', '\'']).to_string()))
                .collect();
            profile.sort();
            let command = use_command(Path::new("mise"), &[], caller.into_iter());
            let text = |s: &OsStr| s.to_str().unwrap().to_string();
            let mut ours: Vec<(String, String)> =
                command.get_envs().filter_map(|(n, v)| Some((text(n), text(v?)))).filter(|(n, _)| n.starts_with("MISE_")).collect();
            ours.sort();
            assert_eq!(profile, ours, "PATH: {path}");
            assert_eq!(ours.len(), count, "PATH: {path}");
        }
    }

    #[test]
    fn a_machine_without_a_musl_build_and_a_failed_download_change_nothing() {
        let dir = TestDir::new("fail");
        let fake = Fake::new(&dir.0, MEMBER, "echo 2026.12.18", &format!("@  ./{NAME}\n"));
        let target = dir.0.join("bin/mise");
        std::fs::write(&target, "what was there").unwrap();
        let e = install(&fake, "2026.12.18", "riscv64", &dir.0.join("bin"), &target).unwrap_err();
        assert_eq!(e, "ao mise: mise has no musl build for this machine (riscv64); nothing was changed");
        assert_eq!(fake.files.get(), 0);
        // the archive of another release is not in this one: the source's own message is passed on
        let e = install(&fake, "2026.12.19", "x86_64", &dir.0.join("bin"), &target).unwrap_err();
        assert!(e.contains("does not list mise-v2026.12.19-linux-x64-musl.tar.gz"), "{e}");
        std::fs::remove_file(dir.0.join(NAME)).unwrap();
        let e = install(&fake, "2026.12.18", "x86_64", &dir.0.join("bin"), &target).unwrap_err();
        assert!(e.starts_with(&format!("no {NAME}: ")), "{e}");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "what was there");
    }

    #[test]
    fn a_failed_download_names_the_file_the_host_and_what_wget_said() {
        let dir = TestDir::new("log");
        let log = dir.0.join("wget.log");
        let d = Download { version: "2026.12.18", log: &log };
        assert_eq!(d.url(NAME), format!("https://github.com/jdx/mise/releases/download/v2026.12.18/{NAME}"));
        std::fs::write(&log, "Connecting to github.com (192.0.2.1:443)\nwget: server returned error: HTTP/1.1 404 Not Found\n\n").unwrap();
        assert_eq!(
            d.failure(NAME, None),
            format!("ao mise: the download of {NAME} of mise 2026.12.18 from github.com failed (wget: server returned error: HTTP/1.1 404 Not Found); nothing was changed")
        );
        assert_eq!(
            d.failure("SHASUMS256.txt", Some(Duration::from_secs(60))),
            "ao mise: the download of SHASUMS256.txt of mise 2026.12.18 from github.com failed (wget could not be started, or was not done after 60 s); nothing was changed"
        );
        std::fs::write(&log, "").unwrap();
        assert!(d.failure(NAME, None).contains("(wget failed and said nothing)"));
    }

    #[test]
    fn the_scratch_directory_is_private_goes_away_and_takes_what_killed_runs_left() {
        let dir = TestDir::new("scratch");
        let bin = dir.0.join("home/.local/bin");
        let procs = dir.0.join("proc");
        std::fs::create_dir_all(procs.join("77")).unwrap();
        let me = std::process::id();
        std::fs::create_dir_all(&bin).unwrap();
        // left by a run that is gone, by a run that is still there, by this id, and others
        for name in [".ao-mise.76", ".ao-mise.77", &format!(".ao-mise.{me}"), ".ao-mise.x1", ".ao-mise.", "kept"] {
            std::fs::create_dir_all(bin.join(name)).unwrap();
            std::fs::write(bin.join(name).join("file"), "x").unwrap();
        }
        let scratch = Scratch::new(&bin, &procs).unwrap();
        assert_eq!(scratch.0, bin.join(format!(".ao-mise.{me}")));
        assert_eq!(std::fs::metadata(&scratch.0).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 0, "what was left under this id is gone");
        let mut names: Vec<String> = std::fs::read_dir(&bin).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        let mut left = [".ao-mise.".to_string(), ".ao-mise.77".to_string(), format!(".ao-mise.{me}"), ".ao-mise.x1".to_string(), "kept".to_string()];
        left.sort();
        assert_eq!(names, left);
        std::fs::write(scratch.0.join("download"), "x").unwrap();
        let path = scratch.0.clone();
        drop(scratch);
        assert!(!path.exists());
        // a directory that cannot be made is an error that changes nothing
        std::fs::write(dir.0.join("file"), "x").unwrap();
        let e = Scratch::new(&dir.0.join("file/bin"), &procs).err().unwrap();
        assert!(e.starts_with("ao mise: cannot create ") && e.ends_with("nothing was changed"), "{e}");
    }

    #[test]
    fn sizes_are_given_in_whole_mib_rounded_up() {
        assert_eq!((mib(0), mib(1), mib(1024 * 1024), mib(1024 * 1024 + 1), mib(219_698_528)), (0, 1, 1, 2, 210));
    }
}
