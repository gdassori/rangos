//! `ao --sandbox` (T05.9; D05.2 of plan/design/05-software.md): one package in a root of its
//! own, in the home of the account that asks, whose programs run in namespaces of their own
//! (bwrap) and see neither the home nor the session. The optional route: nothing uses it by
//! itself. Nothing here runs as root on the system, and `/etc` does not change.
//!
//! The places, below `~/.local/share/PRODUCT_ID`:
//! - `sandboxes/<package>`: the root, an apk root in usermode with the package, what it needs
//!   and a shell. Its programs see it read-only;
//! - `sandboxes/<package>.home`: the home its programs see, and may write to;
//! - `sandboxes/.work`: what a request makes or removes; the next request empties it;
//! - `export/bin`: a script per command, in the directory `ao --deb` has for its own (D05.3).
//!
//! A root is never changed in place: each request makes a new one and puts it in the place of
//! the old one when it is whole. So the same request again is the update, and an interrupted
//! one leaves the sandbox as it was. apk downloads as the account, with the repositories and
//! the keys of the system, before anything of a package has run; it installs in a namespace
//! that has no network and can write to `.work/cell` alone, and so do the scripts of the packages.
//! They are root in there, so all of `.work/cell` is theirs: the new root is taken out of their
//! reach and looked at before anything else follows its name.
use crate::boxes;
use crate::pkg::{self, Io, Lock, LockError};
use std::ffi::OsString;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const USAGE: &str = "\
usage: ao --sandbox [--net] [--yes] [--json] <package>     install it, or bring it up to date
       ao --sandbox --run [--net] <package> [<command> [<argument>...]]
       ao --sandbox --rm [--yes] [--json] <package>
";

/// How the second line of an exported command starts; then comes `<path> of the sandbox
/// <package>.` Only such a file is ever replaced or removed, by the sandbox it names.
const MARK: &str = "# Written by ao --sandbox: ";
/// What every root has besides its package: the directories, the account files and a shell,
/// which install scripts are written for.
const BASE: [&str; 2] = ["alpine-baselayout", "busybox"];
/// The home inside, and the name of the account there: not those of the real one.
const HOME: &str = "/home/user";
const PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
/// All of the caller's environment that a program in a sandbox gets.
const KEPT: [&str; 7] = ["TERM", "COLORTERM", "NO_COLOR", "LANG", "LC_ALL", "LC_CTYPE", "TZ"];
/// `0` here: no program can type into its terminal (D03.4).
const TIOCSTI: &str = "/proc/sys/dev/tty/legacy_tiocsti";

/// The section of ao(1).
pub fn man() -> String {
    let mut s = String::from(".SH SANDBOX\n");
    s += "\\(lqao \\-\\-sandbox \\fIpackage\\fR\\(rq installs one package of the system's repositories into a root of its own, for software you want to try without letting it near your files. Nothing is installed this way unless you ask for it. It takes \\-\\-yes and \\-\\-json like \\fBadd\\fR, says what it will do and asks. Nothing runs as root on the system and /etc does not change.\n";
    s += ".PP\n";
    s += "A program in a sandbox sees its own root, which it cannot change, a home of its own, an empty /tmp and its own processes. It does not see your home, your session (no display, sound or D\\-Bus: a program with a window does not start), the sockets in /run, among them the one that asks for root, or your environment but for the terminal and the language. It has no network unless the request says \\-\\-net; with it, it has all of the network, the services of this machine that listen on localhost included. Open files are handed over as to any program: \\(lqjq . < file.json\\(rq works, \\(lqjq . file.json\\(rq does not. A file it should keep goes into its home, ~/.local/share/\\fIproduct id\\fR/sandboxes/\\fIpackage\\fR.home.\n";
    s += ".PP\n";
    s += "This protects your files and your session from a program that is curious or goes wrong. It does not protect from one that attacks the kernel, which it shares with the system, nor does it limit how much memory, processor time or disk it takes, or what it prints on your terminal.\n";
    s += ".PP\n";
    s += "Each command of the package gets a script in ~/.local/share/\\fIproduct id\\fR/export/bin, the last directory of the PATH: where the system, or you in ~/.local/bin, have a command of that name, that one runs when you type it, and \\fBao\\fR says so. A file of that name which is not from this sandbox is left as it is, and named. \\(lqao \\-\\-sandbox \\-\\-run \\fIpackage command\\fR\\(rq starts the one in the sandbox in any case; without a command, a shell in there; and \\-\\-net after \\-\\-run gives that one start the network.\n";
    s += ".PP\n";
    s += "The packages are downloaded by the system's apk, from the repositories in /etc/apk/repositories, and must be signed by a key in /etc/apk/keys; a sandbox has no say in either. Their install scripts run in a sandbox too, without a network. \\fBrang apply\\fR, \\fBrang diff\\fR and an upgrade of the system know nothing of sandboxes: the same request again makes the root anew with the newest packages, and decides about the network anew; the home stays. Until the new root is complete the old one is kept, so that a request that fails or is interrupted leaves the sandbox as it was. \\(lqao \\-\\-sandbox \\-\\-rm \\fIpackage\\fR\\(rq removes the root, the home with everything in it, and the commands. End the programs of a sandbox before either. Backups leave sandboxes out.\n";
    s += ".PP\n";
    s += "The program bwrap makes the sandbox: where it is missing, \\(lqao bubblewrap\\(rq installs it.\n";
    s
}

#[derive(Debug, PartialEq, Eq)]
enum Request {
    Install { package: String, net: bool, yes: bool, json: bool },
    Remove { package: String, yes: bool, json: bool },
    Run { package: String, net: bool, words: Vec<String> },
}

/// What follows `ao --sandbox`. After the package of `--run` every word is the program's.
fn parse(args: &[String]) -> Result<Request, String> {
    let (mut run, mut rm, mut net, mut yes, mut json) = (false, false, false, false, false);
    let mut package = None;
    let mut words = args.iter();
    while !(run && package.is_some()) {
        match words.next().map(String::as_str) {
            None => break,
            Some("--run") => run = true,
            Some("--rm") => rm = true,
            Some("--net") => net = true,
            Some("--yes" | "-y") => yes = true,
            Some("--json") => json = true,
            Some(w) if w.starts_with('-') => return Err(format!("unknown flag: {}", w.escape_default())),
            Some(w) if package.is_some() => return Err(format!("one package at a time, not also {}", w.escape_default())),
            // `<package>.home` is the name of a home.
            Some(w) if pkg::valid_name(w) && !w.ends_with(".home") => package = Some(w.to_string()),
            Some(w) => return Err(format!("not a package name: {}", w.escape_default())),
        }
    }
    let package = package.ok_or("missing package name")?;
    match (run, rm) {
        (true, false) if !yes && !json => Ok(Request::Run { package, net, words: words.cloned().collect() }),
        (false, true) if !net => Ok(Request::Remove { package, yes, json }),
        (false, false) => Ok(Request::Install { package, net, yes, json }),
        _ => Err("these flags do not go together".to_string()),
    }
}

/// The namespaces both kinds of sandbox have, and what is in them before anything of the
/// system or of a root is.
fn cell(net: bool) -> Vec<OsString> {
    let mut a: Vec<&str> = vec!["--unshare-user", "--unshare-ipc", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try", "--die-with-parent", "--clearenv", "--setenv", "PATH", PATH];
    if !net {
        a.push("--unshare-net");
    }
    a.iter().map(OsString::from).collect()
}

/// The arguments of bwrap for a program of the sandbox: its root, read-only, and over it what
/// it may write to. `kept` is the environment it gets.
fn program_args(root: &Path, home: &Path, net: bool, new_session: bool, kept: &[(&str, OsString)], words: &[String]) -> Vec<OsString> {
    let mut a = cell(net);
    let mut add = |words: &[&dyn AsRef<std::ffi::OsStr>]| a.extend(words.iter().map(|w| w.as_ref().to_os_string()));
    // No namespace of its own making: less of the kernel in reach.
    add(&[&"--disable-userns", &"--ro-bind", &root, &"/", &"--proc", &"/proc", &"--dev", &"/dev"]);
    add(&[&"--tmpfs", &"/tmp", &"--tmpfs", &"/var/tmp", &"--tmpfs", &"/run", &"--bind", &home, &HOME, &"--chdir", &HOME]);
    add(&[&"--setenv", &"HOME", &HOME, &"--setenv", &"USER", &"user"]);
    // The terminal the person has may be one the root does not know.
    add(&[&"--ro-bind-try", &"/usr/share/terminfo", &"/run/terminfo", &"--setenv", &"TERMINFO_DIRS", &"/run/terminfo:/etc/terminfo:/usr/share/terminfo"]);
    for (name, value) in kept {
        add(&[&"--setenv", name, value]);
    }
    if net {
        add(&[&"--ro-bind-try", &"/etc/resolv.conf", &"/etc/resolv.conf"]);
    }
    if new_session {
        add(&[&"--new-session"]);
    }
    add(&[&"--"]);
    a.extend(words.iter().map(OsString::from));
    a
}

/// The script of an exported command.
fn script(package: &str, path: &str, net: bool) -> String {
    let net = if net { " --net" } else { "" };
    format!("#!/bin/sh\n{MARK}{path} of the sandbox {package}. ao --sandbox{net} {package} writes it again.\nexec /usr/bin/ao --sandbox --run{net} {package} {path} \"$@\"\n")
}

/// Where a program's own places are mounted in the root: directories, not links, in every root.
const MOUNTS: [&str; 9] = ["etc", "proc", "dev", "tmp", "run", "var", "var/tmp", "home", "home/user"];

/// Whether `path` is there, as a directory itself: a link leads out of the sandbox.
fn own_dir(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(_) => Err(format!("{} is not a directory", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

struct Sandboxes {
    /// `~/.local/share/PRODUCT_ID/sandboxes`
    dir: PathBuf,
    /// `~/.local/share/PRODUCT_ID/export/bin`
    exports: PathBuf,
    apk: PathBuf,
    bwrap: PathBuf,
}

impl Sandboxes {
    fn of_account() -> Result<Sandboxes, String> {
        if pkg::is_root() {
            return Err("a sandbox belongs to an account and lives in its home: run this as that account, not as root".to_string());
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).filter(|h| h.is_absolute() && h.is_dir()).ok_or("no home directory (HOME)")?;
        let s = Sandboxes::at(&home.join(".local/share").join(pkg::product_id()), "apk", "/usr/bin/bwrap");
        if !s.bwrap.is_file() {
            return Err("sandboxes need bwrap, which is not installed: ao bubblewrap".to_string());
        }
        Ok(s)
    }

    fn at(data: &Path, apk: impl Into<PathBuf>, bwrap: impl Into<PathBuf>) -> Sandboxes {
        Sandboxes { dir: data.join("sandboxes"), exports: data.join("export/bin"), apk: apk.into(), bwrap: bwrap.into() }
    }

    fn root(&self, package: &str) -> PathBuf {
        self.dir.join(package)
    }
    fn home(&self, package: &str) -> PathBuf {
        self.dir.join(format!("{package}.home"))
    }
    fn work(&self) -> PathBuf {
        self.dir.join(".work")
    }

    fn lock(&self, io: &mut Io) -> Result<Lock, String> {
        Lock::take(&self.dir.join(".lock"), Duration::from_secs(120), &mut || io.fail("ao --sandbox: another request works on the sandboxes: waiting for it")).map_err(|e| match e {
            LockError::Busy => "another request still works on the sandboxes; nothing was changed".to_string(),
            LockError::Failed(e) => format!("cannot take the lock: {e}; nothing was changed"),
        })
    }

    /// Runs `c`, whose output is progress: it goes to stderr, stdout has the answer of `ao` only.
    fn succeeds(c: &mut Command) -> bool {
        match std::io::stderr().as_fd().try_clone_to_owned() {
            Ok(fd) => c.stdout(fd),
            Err(_) => c.stdout(Stdio::null()),
        };
        c.stdin(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// `words`, a program of the system, where it and what it starts have the system's programs
    /// to read, `dir` to write to, and nothing else: no network, no home, no terminal to type into.
    fn inside(&self, dir: &Path, words: &[&dyn AsRef<std::ffi::OsStr>]) -> Command {
        let mut c = Command::new(&self.bwrap);
        c.args(cell(false)).arg("--new-session");
        for d in ["/usr", "/bin", "/sbin", "/lib", "/etc/apk"] {
            c.args(["--ro-bind", d, d]);
        }
        c.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--bind"]).arg(dir).arg(dir).arg("--");
        c.args(words);
        c
    }

    /// Removes `dir` and all that is in it, also what its owner made unreadable. A program that
    /// still runs in there may exchange a directory for a link meanwhile: it leads nowhere.
    fn wipe(&self, dir: &Path) -> Result<(), String> {
        if own_dir(dir)? {
            // `dir` itself stays: it is a mount point in there.
            Self::succeeds(self.inside(dir, &[&"sh", &"-c", &"chmod -R u+rwX \"$1\"; find \"$1\" -mindepth 1 -delete", &"sh", &dir]).stderr(Stdio::null()));
            std::fs::remove_dir(dir).map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
        }
        Ok(())
    }

    /// Makes the root of `package`, `.work/root`, and returns its commands: name and path.
    fn make(&self, package: &str) -> Result<Vec<(String, String)>, String> {
        let cell = self.work().join("cell");
        let (new, cache, root) = (cell.join("new"), cell.join("cache"), self.work().join("root"));
        std::fs::create_dir_all(&new).and_then(|_| std::fs::create_dir_all(&cache)).map_err(|e| format!("cannot make {}: {e}", new.display()))?;
        let me = new.symlink_metadata().map_err(|e| format!("cannot read {}: {e}", new.display()))?;
        // The keys and the repositories are the system's, by their paths: apk would look for
        // both in the root otherwise. Both runs check every signature.
        let from = |c: &mut Command, repositories: &str| {
            c.args(["--keys-dir", "/etc/apk/keys", "--repositories-file", repositories, "--root"]).arg(&new).arg("--cache-dir").arg(&cache);
        };
        let mut c = Command::new(&self.apk);
        from(c.args(["add", "--quiet", "--usermode", "--initdb"]), "/dev/null");
        if !Self::succeeds(&mut c) {
            return Err(format!("apk cannot begin a root in {} (what it says is above)", new.display()));
        }
        let mut c = Command::new(&self.apk);
        from(c.args(["cache", "download", "--add-dependencies"]), "/etc/apk/repositories");
        if !Self::succeeds(c.args(BASE).arg(package)) {
            return Err(format!("{package} cannot be downloaded (apk says why above)"));
        }
        let mut c = self.inside(&cell, &[&self.apk, &"add", &"--usermode", &"--no-network", &"--sync=yes"]);
        from(&mut c, "/etc/apk/repositories");
        if !Self::succeeds(c.args(BASE).arg(package)) {
            return Err(format!("{package} cannot be installed (apk says why above)"));
        }
        // First out of the reach of the scripts, of one that still runs too, and then the look:
        // is it the directory that was made above?
        std::fs::rename(&new, &root).map_err(|e| format!("{package} left no root behind: {e}"))?;
        if !root.symlink_metadata().is_ok_and(|m| m.is_dir() && (m.dev(), m.ino()) == (me.dev(), me.ino())) {
            return Err(format!("a script of {package}, or of what it needs, put something else in the place of its root"));
        }
        // What a program expects and no package brings: mount points, for its home and for the
        // name servers among them, and a name for the account.
        let finish = "cd \"$1\" && mkdir -p home/user proc dev tmp run var/tmp && rm -f etc/resolv.conf && : > etc/resolv.conf && echo \"user:x:$2:$3::/home/user:/bin/sh\" >> etc/passwd && echo \"user:x:$3:\" >> etc/group";
        if !Self::succeeds(&mut self.inside(&root, &[&"sh", &"-c", &finish, &"sh", &root, &me.uid().to_string(), &me.gid().to_string()])) {
            return Err("the new root cannot be finished (sh says why above)".to_string());
        }
        // bwrap would follow a link here when it mounts.
        if let Some(d) = MOUNTS.iter().find(|d| !own_dir(&root.join(d)).unwrap_or(false)) {
            return Err(format!("{d} in its root is not a directory"));
        }
        let mut c = self.inside(&root, &[&self.apk, &"info", &"--contents", &"--root", &root, &package]);
        let list = c.stdin(Stdio::null()).stderr(Stdio::inherit()).output().ok().filter(|o| o.status.success()).ok_or(format!("apk does not say what is in {package}"))?;
        let files: String = String::from_utf8_lossy(&list.stdout).lines().map(|l| format!("/{l}\n")).collect();
        Ok(boxes::commands_in(&files).into_iter().collect())
    }

    /// Whether `file` is a script of the sandbox `package`.
    fn ours(file: &Path, package: &str) -> bool {
        file.symlink_metadata().is_ok_and(|m| m.is_file())
            && std::fs::read_to_string(file).is_ok_and(|t| t.lines().nth(1).is_some_and(|l| l.starts_with(MARK) && l.contains(&format!(" of the sandbox {package}. "))))
    }

    /// Makes the scripts of the sandbox `package` those of `commands`. Returns the names in
    /// whose place somebody else has a file, which stays.
    fn publish(&self, package: &str, commands: &[(String, String)], net: bool) -> Result<Vec<String>, String> {
        for e in std::fs::read_dir(&self.exports).into_iter().flatten().flatten() {
            if Self::ours(&e.path(), package) && !commands.iter().any(|(name, _)| e.file_name() == name.as_str()) {
                std::fs::remove_file(e.path()).map_err(|err| format!("cannot remove {}: {err}", e.path().display()))?;
            }
        }
        let mut taken = Vec::new();
        for (name, path) in commands {
            let file = self.exports.join(name);
            if file.symlink_metadata().is_ok() && !Self::ours(&file, package) {
                taken.push(name.clone());
            } else {
                boxes::write(&file, script(package, path, net).as_bytes(), 0o755)??;
            }
        }
        Ok(taken)
    }

    fn install(&self, package: &str, net: bool, yes: bool, io: &mut Io) -> Result<(), Failed> {
        let _lock = self.lock(io)?;
        let (root, home, work) = (self.root(package), self.home(package), self.work());
        let there = own_dir(&root).and_then(|there| own_dir(&home).map(|_| there)).map_err(|e| format!("{e}; nothing was changed"))?;
        io.say(&format!("ao: route sandbox: {package}"));
        io.say(&if there {
            format!("ao: plan: make the root {} anew, with the newest packages; the home of the sandbox stays", root.display())
        } else {
            format!("ao: plan: download {package} and what it needs into a root of its own, {}", root.display())
        });
        io.say(&format!("ao: its programs see that root, a home of their own ({}) and {}; not your files, your session or your environment", home.display(), if net { "all of the network, this machine's own services included" } else { "no network (--net gives them one)" }));
        io.say("ao: that protects your files from a program that is curious or goes wrong; not from one that attacks the kernel, which it shares with the system");
        io.confirm(yes).map_err(Failed::Said)?;
        let after = if there { "the sandbox is as it was" } else { "nothing was installed" };
        let commands = self.wipe(&work).and_then(|_| self.make(package)).and_then(|commands| {
            std::fs::create_dir_all(&home).map_err(|e| format!("cannot make {}: {e}", home.display()))?;
            if there {
                std::fs::rename(&root, work.join("old")).map_err(|e| format!("cannot set {} aside: {e}", root.display()))?;
            }
            std::fs::rename(work.join("root"), &root).map_err(|e| {
                let _ = std::fs::rename(work.join("old"), &root);
                format!("cannot put {} in place: {e}", root.display())
            })?;
            Ok(commands)
        });
        // Whatever cannot be removed here, the next request tries again and says so.
        let _ = self.wipe(&work);
        let commands = commands.map_err(|e| format!("{e}; {after}"))?;
        let taken = self.publish(package, &commands, net).map_err(|e| format!("{package} is in the sandbox, but not all of its commands are in {}: {e}", self.exports.display()))?;
        let names: Vec<String> = commands.into_iter().map(|(name, _)| name).collect();
        io.say(&format!("ao: installed in the sandbox {package}{}", if names.is_empty() { "; no command came with it".to_string() } else { format!("; its commands: {}", names.join(" ")) }));
        for name in &taken {
            io.say(&format!("ao: {} is somebody else's and stays as it is; the one in the sandbox: ao --sandbox --run {package} {name}", self.exports.join(name).display()));
        }
        self.say_path(package, names.iter().filter(|n| !taken.contains(n)), io);
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"sandbox\",\"route\":\"sandbox\",\"package\":\"{package}\",\"made\":{},\"net\":{net},\"commands\":{},\"taken\":{}}}", !there, pkg::json_names(&names), pkg::json_names(&taken));
        }
        Ok(())
    }

    /// The commands that typing their name does not start: another one comes first on the PATH,
    /// or this session does not have the directory.
    fn say_path<'a>(&self, package: &str, commands: impl Iterator<Item = &'a String>, io: &mut Io) {
        let path = crate::cnf::path_dirs(&std::env::var_os("PATH").unwrap_or_default());
        let mut commands = commands.peekable();
        if commands.peek().is_some() && !path.contains(&self.exports) {
            io.say(&format!("ao: {} is not on the PATH of this session: log in again", self.exports.display()));
            return;
        }
        for name in commands {
            if let Some(first) = path.iter().take_while(|d| **d != self.exports).find_map(|d| crate::cnf::command_in(d, name)) {
                io.say(&format!("ao: {name} is still {}, outside the sandbox; the one inside: ao --sandbox --run {package} {name}", first.display()));
            }
        }
    }

    fn remove(&self, package: &str, yes: bool, io: &mut Io) -> Result<(), Failed> {
        let _lock = self.lock(io)?;
        let (root, home, work) = (self.root(package), self.home(package), self.work());
        let mut there = Vec::new();
        for d in [&root, &home] {
            if own_dir(d).map_err(|e| format!("{e}; nothing was changed"))? {
                there.push(d);
            }
        }
        if there.is_empty() {
            return Err(format!("there is no sandbox {package}; nothing was changed").into());
        }
        io.say(&format!("goes: the sandbox {package}: {}, with every file in {}, and its commands", there.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(" and "), if there.len() == 2 { "both" } else { "it" }));
        io.confirm(yes).map_err(Failed::Said)?;
        self.wipe(&work)?;
        self.publish(package, &[], false)?;
        if there.contains(&&root) {
            // Gone in one step: a root that is half removed is never taken for a sandbox.
            std::fs::create_dir_all(&work).and_then(|_| std::fs::rename(&root, work.join("old"))).map_err(|e| format!("cannot set {} aside: {e}", root.display()))?;
        }
        self.wipe(&home)?;
        self.wipe(&work)?;
        io.say(&format!("ao: removed: the sandbox {package}"));
        if io.json {
            let _ = writeln!(io.out, "{{\"ok\":true,\"verb\":\"sandbox-rm\",\"package\":\"{package}\"}}");
        }
        Ok(())
    }

    /// Becomes the program `words` of the sandbox, or a shell in there. Returns only when it cannot.
    fn run(&self, package: &str, net: bool, words: &[String]) -> String {
        let (root, home) = (self.root(package), self.home(package));
        match own_dir(&root).and_then(|there| own_dir(&home).map(|_| there)) {
            Ok(true) => {}
            Ok(false) => return format!("the sandbox {package} is not there: ao --sandbox{} {package} makes it", if net { " --net" } else { "" }),
            Err(e) => return e,
        }
        if let Err(e) = std::fs::create_dir_all(&home) {
            return format!("cannot make {}: {e}", home.display());
        }
        let kept: Vec<(&str, OsString)> = KEPT.iter().filter_map(|n| Some((*n, std::env::var_os(n)?))).collect();
        // Off for the whole system; where it is not, a session without the terminal does it too,
        // at the price of job control.
        let new_session = std::fs::read_to_string(TIOCSTI).map_or(true, |v| v.trim() != "0");
        let shell = ["/bin/sh".to_string()];
        let words = if words.is_empty() { &shell } else { words };
        let e = Command::new(&self.bwrap).args(program_args(&root, &home, net, new_session, &kept, words)).exec();
        format!("cannot start {}: {e}", self.bwrap.display())
    }
}

/// Why a request ended.
enum Failed {
    /// Said already, with this exit status (a question that was not answered with yes).
    Said(u8),
    Why(String),
}

impl From<String> for Failed {
    fn from(why: String) -> Failed {
        Failed::Why(why)
    }
}

/// `ao --sandbox ...` as typed by the user. Exit codes: D03.14; those of `--run` are the
/// program's, and 127 where it could not be started.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if args.first().map(String::as_str) == Some("--help") {
        let _ = write!(out, "{USAGE}");
        return 0;
    }
    let request = match parse(args) {
        Ok(r) => r,
        Err(e) => {
            let _ = write!(err, "ao --sandbox: {e}\n{USAGE}");
            return 2;
        }
    };
    let mut io = Io { out, err, json: matches!(request, Request::Install { json: true, .. } | Request::Remove { json: true, .. }) };
    let done = Sandboxes::of_account().map_err(Failed::Why).and_then(|s| match &request {
        Request::Install { package, net, yes, .. } => s.install(package, *net, *yes, &mut io),
        Request::Remove { package, yes, .. } => s.remove(package, *yes, &mut io),
        Request::Run { package, net, words } => Err(Failed::Why(s.run(package, *net, words))),
    });
    match done {
        Ok(()) => 0,
        Err(Failed::Said(status)) => status,
        Err(Failed::Why(why)) => {
            io.fail(&format!("ao --sandbox: {why}"));
            if matches!(request, Request::Run { .. }) { 127 } else { 1 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_words_after_sandbox() {
        let install = |net, yes, json| Ok(Request::Install { package: "jq".into(), net, yes, json });
        assert_eq!(parse(&args(&["jq"])), install(false, false, false));
        assert_eq!(parse(&args(&["--net", "jq", "--yes", "--json"])), install(true, true, true));
        assert_eq!(parse(&args(&["--rm", "-y", "jq"])), Ok(Request::Remove { package: "jq".into(), yes: true, json: false }));
        // What follows the package is the program's, flags of `ao` and all.
        let run = |net, words: &[&str]| Ok(Request::Run { package: "jq".into(), net, words: args(words) });
        assert_eq!(parse(&args(&["--run", "jq", "/usr/bin/jq", "--net", "--rm", "", "-x", "a b"])), run(false, &["/usr/bin/jq", "--net", "--rm", "", "-x", "a b"]));
        assert_eq!(parse(&args(&["--run", "--net", "jq"])), run(true, &[]));
        for bad in [
            &["../x"][..], &["a/b"], &["jq=1"], &["jq@edge"], &["x.apk"], &[".work"], &["jq.home"], &[""], &["-x"], &["jq", "htop"], &["jq", "--", "x"], &[], &["--run"],
            &["--rm", "--net", "jq"], &["--rm", "--run", "jq"], &["--run", "--yes", "jq"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn what_a_program_gets() {
        let get = |net, new_session| {
            let kept = [("TERM", OsString::from("foot"))];
            let a = program_args(Path::new("/s/jq"), Path::new("/s/jq.home"), net, new_session, &kept, &args(&["/usr/bin/jq", "--net"]));
            a.into_iter().map(|w| w.into_string().unwrap()).collect::<Vec<_>>().join(" ")
        };
        let a = get(false, true);
        for part in ["--unshare-user", "--unshare-pid", "--unshare-ipc", "--unshare-net", "--die-with-parent", "--clearenv", "--disable-userns", "--ro-bind /s/jq /", "--tmpfs /run", "--bind /s/jq.home /home/user", "--setenv TERM foot", "--new-session"] {
            assert!(a.contains(&format!("{part} ")), "{part}: {a}");
        }
        assert!(a.ends_with(" -- /usr/bin/jq --net") && !a.contains("resolv.conf"), "{a}");
        // All that comes from outside its own two directories.
        assert_eq!(a.matches("bind").count(), 3, "{a}");
        let b = get(true, false);
        assert!(!b.contains("--unshare-net") && !b.contains("--new-session") && b.contains("--ro-bind-try /etc/resolv.conf /etc/resolv.conf"), "{b}");
    }

    /// Sandboxes with an apk that installs `usr/bin/<package>`, and says it has what `extra`
    /// names too, and a bwrap that runs its program where it is; both write down what they are asked.
    struct Fake {
        dir: PathBuf,
        s: Sandboxes,
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    impl Fake {
        fn new(test: &str) -> Fake {
            let dir = std::env::temp_dir().join(format!("sandbox-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let apk = "for l; do [ \"$p\" != --root ] || r=$l; p=$l; done\n\
                       if [ -s fail ]; then f=$(cat fail); case \"$*\" in *\"$f\"*) exit 1 ;; esac; fi\n\
                       case $1 in info) echo \"$l-1 contains:\"; echo usr/bin/$l; cat extra ;;\n\
                       add) case \"$*\" in *--initdb*) exit 0 ;; esac; mkdir -p \"$r/usr/bin\" \"$r/etc\"; echo >> made; cat made > \"$r/usr/bin/$l\"\n\
                       case $(cat swap) in root) mv \"$r\" \"$r.moved\"; ln -s \"$PWD/elsewhere\" \"$r\" ;; tmp) ln -s \"$PWD/elsewhere\" \"$r/tmp\" ;; esac ;; esac\n";
            let bwrap = "while [ \"$1\" != -- ]; do shift; done; shift; cd /; exec \"$@\"\n";
            for (name, body) in [("apk", apk), ("bwrap", bwrap)] {
                // `cp` writes the file that is run, as in the tests of `boxes`.
                std::fs::write(dir.join("text"), format!("#!/bin/sh\ncd '{}'\necho \"{name} $*\" >> log\n{body}", dir.display())).unwrap();
                assert!(Command::new("sh").current_dir(&dir).args(["-c", "cp text \"$1\" && chmod 755 \"$1\"", "sh", name]).status().unwrap().success());
            }
            for name in ["extra", "swap"] {
                std::fs::write(dir.join(name), "").unwrap();
            }
            let s = Sandboxes::at(&dir.join("data"), dir.join("apk"), dir.join("bwrap"));
            Fake { dir, s }
        }
        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.dir.join(name), text).unwrap();
        }
        fn log(&self) -> String {
            let l = std::fs::read_to_string(self.dir.join("log")).unwrap_or_default();
            let _ = std::fs::remove_file(self.dir.join("log"));
            l
        }
        /// Installs or, with `net` none, removes: how it ended, and what was said.
        fn call(&self, package: &str, net: Option<bool>, yes: bool) -> (String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let mut io = Io { out: &mut out, err: &mut err, json: false };
            let done = match net {
                Some(net) => self.s.install(package, net, yes, &mut io),
                None => self.s.remove(package, yes, &mut io),
            };
            let done = match done {
                Ok(()) => "ok".to_string(),
                Err(Failed::Said(n)) => n.to_string(),
                Err(Failed::Why(w)) => w,
            };
            (done, String::from_utf8(out).unwrap())
        }
        /// The names in a directory below the data directory.
        fn names(&self, dir: &str) -> Vec<String> {
            let mut v: Vec<String> = std::fs::read_dir(self.dir.join("data").join(dir)).into_iter().flatten().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
            v.sort();
            v
        }
        fn text(&self, file: &str) -> String {
            std::fs::read_to_string(self.dir.join("data").join(file)).unwrap_or_default()
        }
    }

    #[test]
    fn a_request_makes_a_root_and_the_next_one_a_new_one() {
        let f = Fake::new("install");
        let (done, said) = f.call("jq", Some(false), false);
        assert_eq!(done, "2");
        assert!(said.contains("no network (--net gives them one)") && said.contains("not from one that attacks the kernel"), "{said}");
        assert_eq!((f.names("sandboxes"), f.log()), (vec![".lock".to_string()], String::new()));

        f.put("extra", "usr/bin/jqx\nusr/lib/libjq.so.1\n");
        let (done, said) = f.call("jq", Some(false), true);
        assert_eq!(done, "ok");
        assert!(said.contains("its commands: jq jqx\n") && said.contains("is not on the PATH of this session"), "{said}");
        assert_eq!((f.names("sandboxes"), f.names("export/bin")), (args(&[".lock", "jq", "jq.home"]), args(&["jq", "jqx"])));
        assert_eq!(f.text("export/bin/jq").lines().last(), Some("exec /usr/bin/ao --sandbox --run jq /usr/bin/jq \"$@\""));
        let log = f.log();
        // Only the download is outside of a bwrap, and that one is without a network.
        let outside: Vec<&str> = log.lines().enumerate().filter(|(i, l)| l.starts_with("apk") && !log.lines().nth(i.wrapping_sub(1)).is_some_and(|b| b.starts_with("bwrap"))).map(|(_, l)| l).collect();
        assert!(matches!(outside[..], [a, b] if a.contains(" --initdb ") && b.starts_with("apk cache download ")), "{log}");
        assert!(log.lines().filter(|l| l.starts_with("bwrap")).all(|l| l.contains(" --unshare-net ") && l.contains(" --new-session ")), "{log}");
        for l in log.lines().filter(|l| l.starts_with("apk") && !l.contains("--initdb") && !l.contains(" info ")) {
            assert!(l.contains(" --keys-dir /etc/apk/keys --repositories-file /etc/apk/repositories --root ") && l.ends_with(" alpine-baselayout busybox jq"), "{l}");
        }
        assert!(!log.contains("untrusted"));

        // Again, with a network: a new root, the same home, and no script for what is gone.
        std::fs::write(f.s.home("jq").join("mine"), "x").unwrap();
        let before = f.text("sandboxes/jq/usr/bin/jq");
        f.put("extra", "");
        assert_eq!(f.call("jq", Some(true), true).0, "ok");
        assert_ne!(f.text("sandboxes/jq/usr/bin/jq"), before);
        assert_eq!((f.text("sandboxes/jq.home/mine").as_str(), f.names("export/bin")), ("x", args(&["jq"])));
        assert!(f.text("export/bin/jq").contains(" --run --net jq "));
    }

    #[test]
    fn a_request_that_fails_or_was_killed_leaves_the_sandbox_as_it_was() {
        let f = Fake::new("fail");
        for (fail, why) in [("--initdb", "begin a root"), ("cache download", "cannot be downloaded"), ("add --usermode --no-network", "cannot be installed"), ("info", "does not say")] {
            f.put("fail", fail);
            let (done, _) = f.call("jq", Some(false), true);
            assert!(done.contains(why) && done.ends_with("; nothing was installed"), "{done}");
            assert_eq!((f.names("sandboxes"), f.names("export/bin")), (args(&[".lock"]), args(&[])), "{fail}");
        }
        f.put("fail", "");
        assert_eq!(f.call("jq", Some(false), true).0, "ok");
        let before = f.text("sandboxes/jq/usr/bin/jq");
        f.put("fail", "cache download");
        assert!(f.call("jq", Some(false), true).0.ends_with("; the sandbox is as it was"));
        assert_eq!((f.text("sandboxes/jq/usr/bin/jq"), f.names("export/bin")), (before, args(&["jq"])));
        // What a kill leaves goes with the next request, of any package.
        f.put("fail", "");
        std::fs::create_dir_all(f.s.work().join("cell/new/half")).unwrap();
        assert_eq!(f.call("htop", Some(false), true).0, "ok");
        assert_eq!(f.names("sandboxes"), args(&[".lock", "htop", "htop.home", "jq", "jq.home"]));
    }

    #[test]
    fn a_file_of_somebody_else_stays_and_a_removal_takes_only_its_own() {
        let f = Fake::new("taken");
        std::fs::create_dir_all(&f.s.exports).unwrap();
        let theirs = "#!/bin/sh\n# Written by ao --deb: /usr/bin/jq of the box deb.\n";
        f.put("data/export/bin/jq", theirs);
        let (done, said) = f.call("jq", Some(false), true);
        assert_eq!(done, "ok");
        assert!(said.contains("export/bin/jq is somebody else's and stays as it is; the one in the sandbox: ao --sandbox --run jq jq"), "{said}");
        assert_eq!(f.text("export/bin/jq"), theirs);
        // Another sandbox with a command of the same name is somebody else too.
        assert_eq!(f.call("yq", Some(false), true).0, "ok");
        f.put("extra", "usr/bin/yq\n");
        assert!(f.call("jq", Some(false), true).1.contains("export/bin/yq is somebody else's"));

        assert_eq!(f.call("jq", None, false).0, "2");
        assert_eq!(f.call("jq", None, true).0, "ok");
        assert_eq!((f.names("sandboxes"), f.names("export/bin")), (args(&[".lock", "yq", "yq.home"]), args(&["jq", "yq"])));
        assert_eq!(f.text("export/bin/jq"), theirs);
        assert_eq!(f.call("jq", None, true).0, "there is no sandbox jq; nothing was changed");
        assert_eq!(f.s.run("jq", true, &[]), "the sandbox jq is not there: ao --sandbox --net jq makes it");
    }

    #[test]
    fn a_link_is_never_taken_for_a_root_or_a_home() {
        let f = Fake::new("link");
        let elsewhere = f.dir.join("elsewhere");
        std::fs::create_dir_all(elsewhere.join("etc")).unwrap();
        f.put("elsewhere/mine", "x");
        let untouched = || std::fs::read_dir(&elsewhere).unwrap().count() == 2 && std::fs::read_dir(elsewhere.join("etc")).unwrap().count() == 0;
        // A script of the package leaves a link where its root was, or in it where a mount goes.
        for (swap, why) in [("root", "something else in the place of its root"), ("tmp", "tmp in its root is not a directory")] {
            f.put("swap", swap);
            let (done, _) = f.call("jq", Some(false), true);
            assert!(done.contains(why) && done.ends_with("; nothing was installed"), "{swap}: {done}");
            assert!(untouched(), "{swap}");
            assert_eq!((f.names("sandboxes"), f.names("export/bin")), (args(&[".lock"]), args(&[])), "{swap}");
        }
        f.put("swap", "");
        assert_eq!(f.call("jq", Some(false), true).0, "ok");
        let before = f.text("sandboxes/jq/usr/bin/jq");
        f.put("swap", "root");
        assert!(f.call("jq", Some(false), true).0.ends_with("; the sandbox is as it was"));
        assert_eq!((f.text("sandboxes/jq/usr/bin/jq"), f.names("sandboxes")), (before, args(&[".lock", "jq", "jq.home"])));

        // One that is there already is neither run, nor made anew, nor removed.
        f.put("swap", "");
        for place in [f.s.home("jq"), f.s.root("jq")] {
            std::fs::rename(&place, f.dir.join("aside")).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &place).unwrap();
            let why = format!("{} is not a directory", place.display());
            f.log();
            for done in [f.s.run("jq", false, &[]), f.call("jq", Some(false), true).0, f.call("jq", None, true).0] {
                assert!(done.starts_with(&why), "{done}");
            }
            assert_eq!(f.log(), "");
            assert!(untouched() && place.symlink_metadata().unwrap().is_symlink());
            std::fs::remove_file(&place).unwrap();
            std::fs::rename(f.dir.join("aside"), &place).unwrap();
        }
    }
}
