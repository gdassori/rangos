//! `rang rollback` after an update (T05.12), checked on the installed system itself.
//!
//! A test program: `./build.sh rollback-check` builds it into out/test, test/update.py hands it to
//! the guest, and it is in no image, package or release. It runs as the logged-in user, on a
//! terminal (doas asks there), when the last commit of `/etc` is the update of the `t-*` packages
//! of test/fixtures/update/build.sh and no repository can be reached. It leaves the same packages
//! installed as it found. With the word `cut`, as root, it does the other half: an update that
//! is cut off (module `cut`).
//!
//! It prints one `ok   - ` or `FAIL - ` line for each check and, if all of them passed, `END` as
//! its last line. Exit status: 0 all passed, 1 not.
use std::collections::BTreeSet;
use std::process::{Command, ExitCode, Stdio};

mod cut;
mod image;

/// The packages of the test before the update, and after it.
const OLD: [&str; 3] = ["t-base-1.0-r0", "t-old-1.0-r0", "t-tool-1.0-r0"];
const NEW: [&str; 3] = ["t-base-1.1-r0", "t-new-1.0-r0", "t-tool-1.1-r0"];
/// The last line of a run in which every check passed: test/update.py waits for it.
const END: &str = "rollback-check: the end, every check passed";

/// How a command ended; `code` is `None` if it did not start or was killed.
struct Ran {
    code: Option<i32>,
    out: String,
    err: String,
}

impl Ran {
    /// What it printed, if it succeeded.
    fn good(&self) -> Result<&str, String> {
        if self.code == Some(0) { Ok(&self.out) } else { Err(self.told()) }
    }

    fn told(&self) -> String {
        let code = self.code.map_or("none".to_string(), |c| c.to_string());
        format!("exit status: {code}\n{}{}", self.out, self.err)
    }
}

/// Runs a command on this machine. Its standard input stays the terminal.
fn real(argv: &[&str]) -> Ran {
    match Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::inherit()).output() {
        Ok(o) => Ran {
            code: o.status.code(),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => Ran { code: None, out: String::new(), err: format!("{}: {e}\n", argv[0]) },
    }
}

/// The packages of the test among the lines of `apk info -v`.
fn installed(listing: &str) -> BTreeSet<&str> {
    listing.lines().map(str::trim).filter(|l| l.starts_with("t-")).collect()
}

/// The package of a file in apk's cache: `<name>-<version>.<eight hexadecimal digits>.apk`.
fn cached(file: &str) -> Option<&str> {
    let (package, hash) = file.trim().strip_suffix(".apk")?.rsplit_once('.')?;
    (hash.len() == 8 && hash.bytes().all(|c| c.is_ascii_hexdigit())).then_some(package)
}

/// Exactly the packages of `want` are installed: none is missing and there is no other.
fn same_packages(listing: &str, want: &[&str]) -> Result<(), String> {
    let (have, want) = (installed(listing), want.iter().copied().collect::<BTreeSet<_>>());
    if have == want { Ok(()) } else { Err(format!("installed: {have:?}\nexpected:  {want:?}")) }
}

/// The cache has the packages of both sides of the update.
fn both_kept(listing: &str) -> Result<(), String> {
    let have: BTreeSet<&str> = listing.lines().filter_map(cached).collect();
    let missing: BTreeSet<&str> = OLD.into_iter().chain(NEW).filter(|p| !have.contains(p)).collect();
    if missing.is_empty() { Ok(()) } else { Err(format!("not in the cache: {missing:?}\n{listing}")) }
}

/// `rang generations` lists both sides of the update at least, and none that needs the network.
fn none_needs_the_network(listing: &str) -> Result<(), String> {
    if listing.lines().filter(|l| !l.trim().is_empty()).count() < 2 {
        return Err(format!("fewer than two generations:\n{listing}"));
    }
    if listing.contains("needs the network") { Err(listing.to_string()) } else { Ok(()) }
}

/// `git status --porcelain` names nothing.
fn clean(status: &str) -> Result<(), String> {
    if status.trim().is_empty() { Ok(()) } else { Err(format!("not committed in /etc:\n{status}")) }
}

/// The full id of a commit, as `git rev-parse` prints it.
fn commit(printed: &str) -> Result<String, String> {
    let id = printed.trim();
    if id.len() >= 40 && id.bytes().all(|c| c.is_ascii_hexdigit()) { Ok(id.to_string()) } else { Err(format!("not a commit: {printed:?}")) }
}

/// The URLs in `/etc/apk/repositories`, without a tag in front of them.
fn repositories(file: &str) -> Vec<&str> {
    file.lines().map(str::trim).filter(|l| !l.starts_with('#')).filter_map(|l| l.split_whitespace().last()).collect()
}

/// None of the repositories has an index for this machine. Without this the rollbacks could
/// pass by a download.
fn unreachable(run: &mut dyn FnMut(&[&str]) -> Ran) -> Result<(), String> {
    let arch = run(&["apk", "--print-arch"]).good()?.trim().to_string();
    let file = run(&["cat", "/etc/apk/repositories"]);
    let urls = repositories(file.good()?);
    if urls.is_empty() {
        return Err("no repository is configured".to_string());
    }
    for url in urls {
        let index = format!("{url}/{arch}/APKINDEX.tar.gz");
        let got = run(&["wget", "-q", "-T", "20", "-O", "/dev/null", &index]);
        // 1: wget ran, and could not have the file.
        if got.code != Some(1) {
            return Err(format!("{index}\n{}", got.told()));
        }
    }
    Ok(())
}

/// `rang rollback <to>` succeeds, and then exactly `want` is installed.
fn goes_to(run: &mut dyn FnMut(&[&str]) -> Ran, to: &Result<String, String>, want: &[&str]) -> Result<(), String> {
    let back = run(&["rang", "rollback", to.as_ref()?]);
    back.good()?;
    same_packages(run(&["apk", "info", "-v"]).good()?, want).map_err(|why| format!("{why}\n{}", back.told()))
}

type Side = Result<String, String>;

fn git(run: &mut dyn FnMut(&[&str]) -> Ran, args: [&str; 2]) -> Ran {
    run(&["doas", "git", "-C", "/etc", args[0], args[1]])
}

/// The commits before the update and of it.
fn sides(run: &mut dyn FnMut(&[&str]) -> Ran) -> (Side, Side) {
    let last = git(run, ["rev-parse", "HEAD"]).good().and_then(commit);
    (git(run, ["rev-parse", "HEAD^"]).good().and_then(commit), last)
}

/// The checks of the way back and forth, in order: what each one says, and why it failed.
fn checks(run: &mut dyn FnMut(&[&str]) -> Ran, before: &Side, last: &Side) -> Vec<(&'static str, Result<(), String>)> {
    vec![
        ("no repository can be reached", unreachable(run)),
        ("after an update, no generation needs the network", run(&["rang", "generations"]).good().and_then(none_needs_the_network)),
        ("the packages it brought and the ones it replaced are kept", run(&["ls", "/var/cache/apk"]).good().and_then(both_kept)),
        ("with no repository there, rang rollback goes back to the versions before the update (0)", goes_to(run, before, &OLD)),
        ("and to those of the update again (0)", goes_to(run, last, &NEW)),
        ("and nothing in /etc is left that is not committed", git(run, ["status", "--porcelain"]).good().and_then(clean)),
    ]
}

/// All checks. Those of `image` go to the same two commits again: only if that went well.
fn all(run: &mut dyn FnMut(&[&str]) -> Ran) -> Vec<(&'static str, Result<(), String>)> {
    let (before, last) = sides(run);
    let mut results = checks(run, &before, &last);
    if let (Ok(before), Ok(last), true) = (before, last, results.iter().all(|(_, r)| r.is_ok())) {
        results.extend(image::checks(run, &before, &last));
    }
    results
}

/// What is printed, and whether every check passed.
fn report(results: &[(&str, Result<(), String>)]) -> (String, bool) {
    let mut text = String::new();
    for (what, result) in results {
        match result {
            Ok(()) => text += &format!("ok   - {what}\n"),
            Err(why) => {
                text += &format!("FAIL - {what}\n");
                why.lines().for_each(|l| text += &format!("  | {l}\n"));
            }
        }
    }
    let passed = !results.is_empty() && results.iter().all(|(_, r)| r.is_ok());
    if passed {
        text += &format!("{END}\n");
    }
    (text, passed)
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let results = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => all(&mut real),
        ["cut"] => cut::checks(),
        _ => {
            eprintln!("usage: rollback-check [cut]");
            return ExitCode::from(2);
        }
    };
    let (text, passed) = report(&results);
    print!("{text}");
    if passed { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests;
