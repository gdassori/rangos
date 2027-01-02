//! An update of which only `rang` is killed (`rollback-check cut`, as root): its apk works on
//! alone. What `rang update apply`, `ao` and the others do then (T05.12).
//!
//! It is run when the repositories offer an update of the `t-*` packages with a file in `/etc`
//! among them, and that is not installed yet. A hook of apk holds the transaction right before
//! its first change, so that apk still has to read every package it was told to install. At the
//! end the packages are those of the beginning, and nothing is left over.
use super::{clean, commit, installed, real, Ran};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const HOOK: &str = "/etc/apk/commit_hooks.d/t-hold";
/// There for as long as the hook holds apk, and made by the hook when it does.
const HOLD: &str = "/run/t-hold";
const HELD: &str = "/run/t-held";
const WAITS: &str = "an apk is still at work";
const WAY_ON: &str = "rang update apply finishes and records it";
/// A file in `/etc` that somebody makes after the cut.
const LATER: &str = "/etc/t-later";

/// A command that runs beside this program; what it says is in a file.
struct Beside {
    child: Child,
    log: PathBuf,
}

impl Beside {
    fn start(argv: &[&str], log: &str) -> Result<Beside, String> {
        let failed = |e: std::io::Error| format!("{}: {e}", argv[0]);
        let file = std::fs::File::create(log).map_err(failed)?;
        let both = file.try_clone().map_err(failed)?;
        let child = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(file).stderr(both).spawn().map_err(failed)?;
        Ok(Beside { child, log: log.into() })
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    fn ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// How it ended, if it does in time.
    fn end(mut self) -> Ran {
        if !until(Duration::from_secs(300), || self.ended()) {
            let _ = self.child.kill();
        }
        let code = self.child.wait().ok().and_then(|s| s.code());
        Ran { code, out: self.said(), err: String::new() }
    }
}

/// Waits for `there`, at most so long; whether it came.
fn until(limit: Duration, mut there: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + limit;
    loop {
        if there() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The number, if the line of `/proc/<pid>/stat` is that of a live process called `name`.
fn is_called(stat: &str, name: &str) -> Option<u32> {
    let (head, rest) = stat.rsplit_once(") ")?;
    let (pid, comm) = head.split_once(" (")?;
    (comm == name && !rest.starts_with(['Z', 'X'])).then(|| pid.parse().ok())?
}

fn apks() -> Vec<u32> {
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    all.filter_map(|p| is_called(&std::fs::read_to_string(p.path().join("stat")).ok()?, "apk")).collect()
}

/// It was refused: nothing changed by it, and the way on is named.
fn refused(ran: &Ran) -> Result<(), String> {
    let text = ran.told();
    if ran.code == Some(1) && text.contains("nothing was changed") && text.contains(WAY_ON) { Ok(()) } else { Err(text) }
}

/// The two are the same.
fn same<T: PartialEq + std::fmt::Debug>(what: &str, is: &T, was: &T) -> Result<(), String> {
    if is == was { Ok(()) } else { Err(format!("{what}: {is:?}\nexpected: {was:?}")) }
}

struct Machine {
    /// The note of an update under way, and the directory it installs from.
    note: PathBuf,
    packages: PathBuf,
}

impl Machine {
    /// The names of this system's directories, found by what the updates before this one left.
    fn here() -> Result<Machine, String> {
        let dirs = std::fs::read_dir("/var/lib").map_err(|e| format!("/var/lib: {e}"))?;
        let dir = dirs.flatten().map(|e| e.path()).find(|d| d.join("update.done").exists()).ok_or("no update was made on this machine")?;
        let name = dir.file_name().unwrap_or_default();
        Ok(Machine { note: dir.join("update.begun"), packages: Path::new("/var/cache").join(name).join("update/cache") })
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        real(&[&["git", "-C", "/etc"], args].concat()).good().map(str::to_string)
    }

    fn head(&self) -> Result<String, String> {
        commit(&self.git(&["rev-parse", "HEAD"])?)
    }

    fn there(&self) -> Result<BTreeSet<String>, String> {
        Ok(installed(real(&["apk", "info", "-v"]).good()?).into_iter().map(str::to_string).collect())
    }

    /// The note and the packages that are at hand for the update under way.
    fn kept(&self) -> (Option<Vec<u8>>, BTreeSet<PathBuf>) {
        let files = std::fs::read_dir(&self.packages).into_iter().flatten().flatten().map(|e| e.path());
        (std::fs::read(&self.note).ok(), files.filter(|p| p.extension().is_some_and(|e| e == "apk")).collect())
    }

    /// Starts an update and kills `rang` when apk is about to begin. apk is at work after it.
    fn cut(&self) -> Result<(), String> {
        let put = |path: &str, text: &str| std::fs::write(path, text).map_err(|e| format!("{path}: {e}"));
        let _ = std::fs::remove_file(HELD);
        put(HOLD, "")?;
        put(HOOK, &format!("#!/bin/sh\n[ \"$1\" != pre-commit ] || [ ! -e {} ] || while [ -e {HOLD} ]; do : > {HELD}; sleep 0.1; done\n", self.note.display()))?;
        real(&["chmod", "755", HOOK]).good()?;
        let mut first = Beside::start(&["rang", "update", "apply", "--yes"], "/run/t-first")?;
        let held = until(Duration::from_secs(300), || Path::new(HELD).exists() || first.ended());
        if !held || first.ended() {
            return Err(format!("apk did not come to its first change\n{}", first.end().told()));
        }
        first.child.kill().and_then(|()| first.child.wait()).map_err(|e| format!("rang cannot be killed: {e}"))?;
        if apks().is_empty() || !self.note.exists() {
            return Err(format!("no apk is at work after that, or there is no note\n{}", first.said()));
        }
        Ok(())
    }

    /// Runs a command until it waits for apk, looks with `meanwhile`, and lets apk go on.
    fn beside_apk(&self, argv: &[&str], meanwhile: &dyn Fn() -> Result<(), String>) -> Result<Ran, String> {
        let mut second = Beside::start(argv, "/run/t-second")?;
        until(Duration::from_secs(120), || second.said().contains(WAITS) || second.ended());
        std::thread::sleep(Duration::from_secs(1));
        let looked = meanwhile();
        self.release()?;
        let ran = second.end();
        looked.map_err(|why| format!("{why}\n{}", ran.told()))?;
        if ran.out.contains(WAITS) { Ok(ran) } else { Err(format!("it did not wait for apk\n{}", ran.told())) }
    }

    fn release(&self) -> Result<(), String> {
        std::fs::remove_file(HOLD).map_err(|e| format!("{HOLD}: {e}"))
    }

    /// The hook goes, and the system is again what `start` says: for the next part, and the end.
    fn back(&self, start: &str, packages: &BTreeSet<String>) -> Result<(), String> {
        let _ = std::fs::remove_file(HOLD);
        let _ = std::fs::remove_file(HOOK);
        real(&["rang", "rollback", start]).good()?;
        same("installed", &self.there()?, packages)?;
        clean(&self.git(&["status", "--porcelain"])?)
    }
}

/// All checks, in order. One that fails ends it: the next would stand on nothing.
pub fn checks() -> Vec<(&'static str, Result<(), String>)> {
    let mut done = Vec::new();
    let mut check = |what: &'static str, result: Result<(), String>| {
        done.push((what, result));
        done.last().is_some_and(|(_, r)| r.is_ok())
    };
    let began = Machine::here().and_then(|m| {
        let (start, packages) = (m.head()?, m.there()?);
        Ok((m, start, packages))
    });
    let (m, start, old) = match began {
        Ok(began) => began,
        Err(why) => {
            check("the machine is ready", Err(why));
            return done;
        }
    };
    let etc = || m.git(&["status", "--porcelain"]);
    let mut new = BTreeSet::new();
    // What every one of these leaves in /etc is the hook.
    let only_the_hook = || same("not committed", &etc()?.trim(), &"?? apk/commit_hooks.d/t-hold");

    let _ = check("an update, and rang alone is killed right before the first change: its apk is at work", m.cut())
        && check("rang update apply waits for that apk, and until then touches neither its packages nor the note", (|| {
            let kept = m.kept();
            if kept.1.is_empty() {
                return Err("there are no packages to install from".to_string());
            }
            let ran = m.beside_apk(&["rang", "update", "apply", "--yes"], &|| same("the note and the packages", &m.kept(), &kept))?;
            ran.good().map(drop)
        })())
        && check("then all of it is there, in one commit of /etc, and nothing of it is left over (0)", (|| {
            new = m.there()?;
            if new == old {
                return Err(format!("nothing was updated: {new:?}"));
            }
            only_the_hook()?;
            let parent = commit(&m.git(&["rev-parse", "HEAD^"])?)?;
            same("the commit before the last", &parent, &start)?;
            if m.note.exists() { Err("the note is there still".to_string()) } else { Ok(()) }
        })())
        && check("back to where it began", m.back(&start, &old))
        && check("the same cut again", m.cut())
        && check("ao waits for that apk, and then refuses and names rang update apply (1)", (|| {
            let before = m.head()?;
            let ran = m.beside_apk(&["ao", "rm", "--yes", "t-tool"], &|| Ok(()))?;
            refused(&ran)?;
            same("the last commit", &m.head()?, &before)?;
            same("installed", &m.there()?, &new)
        })())
        && check("rang apply, etc-commit and rang rollback refuse too (1), and change nothing", (|| {
            let before = (m.head()?, m.there()?, etc()?, m.kept().0);
            for argv in [&["rang", "apply"][..], &["/usr/libexec/os/ao-priv", "etc-commit", "--", "by hand"], &["rang", "rollback", &start]] {
                refused(&real(argv)).map_err(|why| format!("{argv:?}: {why}"))?;
            }
            same("the last commit, the packages, /etc and the note", &(m.head()?, m.there()?, etc()?, m.kept().0), &before)
        })())
        && check("rang update apply finishes and records it (0), and ao goes on (0)", (|| {
            real(&["rang", "update", "apply", "--yes"]).good()?;
            only_the_hook()?;
            real(&["ao", "rm", "--yes", "t-tool"]).good().map(drop)
        })())
        && check("back to where it began, again", m.back(&start, &old))
        && check("an update that is cut off before it changed anything, and an edit of somebody from before it", (|| {
            let motd = std::fs::read_to_string("/etc/motd").unwrap_or_default();
            std::fs::write("/etc/motd", format!("{motd}edited\n")).map_err(|e| format!("/etc/motd: {e}"))?;
            m.cut()?;
            for pid in apks() {
                real(&["kill", "-9", &pid.to_string()]).good()?;
            }
            if !until(Duration::from_secs(20), || apks().is_empty()) {
                return Err("apk is still there".to_string());
            }
            m.release()?;
            same("installed", &m.there()?, &old)
        })())
        && check("a file somebody made in /etc after it may be the update's: ao refuses and names it (1)", (|| {
            std::fs::write(LATER, "x\n").map_err(|e| format!("{LATER}: {e}"))?;
            let ran = real(&["ao", "rm", "--yes", "t-tool"]);
            std::fs::remove_file(LATER).map_err(|e| format!("{LATER}: {e}"))?;
            refused(&ran)?;
            if ran.told().contains(LATER) { Ok(()) } else { Err(ran.told()) }
        })())
        && check("without it ao goes on, and without a network (0): the older edit is not in its commit, and stays", (|| {
            real(&["unshare", "-n", "ao", "rm", "--yes", "t-tool"]).good()?;
            let files = m.git(&["show", "--format=%s", "--name-only"])?;
            if !files.starts_with("rm: t-tool\n") || files.contains("motd") || !etc()?.contains(" M motd") || m.note.exists() {
                return Err(format!("{files}{}the note is there: {}", etc()?, m.note.exists()));
            }
            m.git(&["restore", "motd"]).map(drop)
        })())
        && check("and back to where it began", m.back(&start, &old));
    for left in [HOLD, HELD, HOOK, "/run/t-first", "/run/t-second"] {
        let _ = std::fs::remove_file(left);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_by_its_name() {
        assert_eq!(is_called("12 (apk) S 1 12", "apk"), Some(12));
        for other in ["12 (apk) Z 1 12", "12 (apk2) S 1", "12 (sh) S 1", "", "12 (a) (apk) S 1"] {
            assert_eq!(is_called(other, "apk"), None, "{other}");
        }
    }

    #[test]
    fn refused_is_more_than_a_failure() {
        let ran = |code, out: &str| Ran { code: Some(code), out: out.to_string(), err: String::new() };
        let text = format!("ao: x. {WAY_ON}; nothing was changed");
        assert!(refused(&ran(1, &text)).is_ok());
        for bad in [ran(0, &text), ran(1, "nothing was changed"), ran(1, WAY_ON), Ran { code: None, out: text.clone(), err: String::new() }] {
            assert!(refused(&bad).is_err());
        }
    }

    #[test]
    fn a_command_beside_this_one() {
        let log = std::env::temp_dir().join(format!("rollback-check-beside-{}", std::process::id()));
        let mut b = Beside::start(&["sh", "-c", "echo one; read x; exit 3"], log.to_str().unwrap()).unwrap();
        assert!(until(Duration::from_secs(20), || b.ended()));
        let ran = b.end();
        assert_eq!((ran.code, ran.out.as_str()), (Some(3), "one\n"));
        assert!(!until(Duration::ZERO, || false));
        std::fs::remove_file(log).unwrap();
    }
}
