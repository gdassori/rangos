//! After the checks of `main`: a boot image that could not be made (F90 (b)), by an operation
//! that leaves the kernel as it is, and a generation that lacks what a login needs.
//!
//! The upgrade of `t-base` runs `boot-image` in its script (test/fixtures/update/build.sh), and
//! without the word that the ESP is in order, `CHECKED`, that fails and leaves its mark.
use super::{clean, commit, goes_to, same_packages, Ran, NEW, OLD};

type Run<'a> = &'a mut dyn FnMut(&[&str]) -> Ran;
type Checked = (&'static str, Result<(), String>);

/// What the check of the partition at boot leaves, and where it is put meanwhile.
const CHECKED: [&str; 2] = ["/run/esp.checked", "/run/esp.checked.t"];
/// The mark of a boot image that could not be made.
const OWED: &str = "/var/lib/boot-image/owed";
/// A hook of apk that makes the image after each of its transactions.
const HOOK: &str = "/etc/apk/commit_hooks.d/t-image";
const SAID: &str = "the last try to make the boot image failed";

/// A command ends with `code` and says all of `words`.
fn ends(ran: &Ran, code: i32, words: &[&str]) -> Result<(), String> {
    let missing: Vec<&&str> = words.iter().filter(|w| !ran.out.contains(**w) && !ran.err.contains(**w)).collect();
    if ran.code == Some(code) && missing.is_empty() { Ok(()) } else { Err(format!("expected: exit status {code}, and the words {missing:?}\n{}", ran.told())) }
}

fn git(run: Run, args: &[&str]) -> Ran {
    run(&[&["doas", "git", "-C", "/etc"], args].concat())
}

fn head(run: Run) -> Result<String, String> {
    commit(git(run, &["rev-parse", "HEAD"]).good()?)
}

/// `rang rollback <to>` ends with `code` and those words, and exactly `want` is installed.
fn rolls(run: Run, to: &str, code: i32, words: &[&str], want: &[&str]) -> Result<(), String> {
    let back = run(&["rang", "rollback", to]);
    ends(&back, code, words)?;
    same_packages(run(&["apk", "info", "-v"]).good()?, want).map_err(|why| format!("{why}\n{}", back.told()))
}

/// A commit without `/etc/passwd`, and one on top of it with the file again: a rollback to the
/// first is refused, and nothing is changed.
fn without_passwd(run: Run) -> Result<(), String> {
    let accounts = run(&["cat", "/etc/passwd"]).good()?.to_string();
    git(run, &["rm", "-q", "--cached", "passwd"]).good()?;
    git(run, &["commit", "-q", "-m", "without the accounts"]).good()?;
    let without = head(run)?;
    git(run, &["add", "passwd"]).good()?;
    git(run, &["commit", "-q", "-m", "with the accounts again"]).good()?;
    let last = head(run)?;
    let refused = run(&["rang", "rollback", &without]);
    let there = run(&["cat", "/etc/passwd"]);
    if there.out != accounts {
        return Err(format!("/etc/passwd is not what it was\n{}", refused.told()));
    }
    ends(&refused, 1, &["/etc/passwd", "nothing was changed"])?;
    clean(git(run, &["status", "--porcelain"]).good()?)?;
    if head(run)? == last { Ok(()) } else { Err("there is another commit".to_string()) }
}

/// The checks, in order. `before` and `last`: the commits before the update and of it.
pub fn checks(run: Run, before: &str, last: &str) -> Vec<Checked> {
    let mut done: Vec<Checked> = vec![("a generation without /etc/passwd is refused, and the file stays (1)", without_passwd(run))];
    let [checked, aside] = CHECKED;
    let hook = format!("printf '#!/bin/sh\\n[ \"$1\" != post-commit ] || /usr/libexec/os/boot-image || true\\n' > {HOOK} && chmod 755 {HOOK}");
    done.push(("nothing may be written to the ESP now, and no boot image is owed", (|| {
        run(&["doas", "mv", checked, aside]).good()?;
        run(&["doas", "sh", "-c", &hook]).good()?;
        ends(&run(&["ls", OWED]), 1, &[])
    })()));
    done.push(("a hook of apk cannot make the image, the kernel is the same: ao is done, and its status says it (5)", ends(&run(&["ao", "rm", "--yes", "t-tool"]), 5, &["recorded in /etc", SAID])));
    done.push(("the hook is gone again", run(&["doas", "rm", HOOK]).good().map(drop)));
    done.push(("a rollback that tries to make none: it is said, and is not its failure (0)", rolls(run, last, 0, &[SAID], &NEW)));
    done.push(("the same on the way back (0)", rolls(run, before, 0, &[SAID], &OLD)));
    done.push(("a script of a package tries during a rollback and cannot, and an older mark was there: its failure (5)", rolls(run, last, 5, &[SAID], &NEW)));
    done.push(("when it may be written again, rang apply makes the image (0), and it is owed no more", (|| {
        run(&["doas", "mv", aside, checked]).good()?;
        run(&["rang", "apply"]).good()?;
        ends(&run(&["ls", OWED]), 1, &[])
    })()));
    // The script that failed is marked in apk's database, until the package is installed anew.
    let (before, last) = (Ok(before.to_string()), Ok(last.to_string()));
    done.push(("back and forth once more, without a word about the image (0)", goes_to(run, &before, &OLD).and_then(|()| goes_to(run, &last, &NEW))));
    done.push(("and nothing is left in /etc", git(run, &["status", "--porcelain"]).good().and_then(clean)));
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAST: &str = "1111111111111111111111111111111111111111";
    const BEFORE: &str = "2222222222222222222222222222222222222222";

    /// A machine on which all is as it should be, but for what `wrong` names.
    struct Fake {
        wrong: &'static str,
        installed: Vec<&'static str>,
        commits: usize,
        unchecked: bool,
        hook: bool,
        owed: bool,
    }

    impl Fake {
        fn run(&mut self, argv: &[&str]) -> Ran {
            let (mut code, mut out) = (0, String::new());
            let image = |owed: &mut bool, tried: bool| {
                *owed = if tried { self.unchecked } else { *owed };
                if *owed { (if tried && self.wrong != "status" { 5 } else { 0 }, format!("recorded in /etc\n{}", if self.wrong == "silent" { "" } else { SAID })) } else { (0, "recorded in /etc".to_string()) }
            };
            match argv {
                ["cat", "/etc/passwd"] => out = format!("root:{}", if self.wrong == "passwd" { self.commits } else { 0 }),
                ["doas", "git", "-C", "/etc", "rev-parse", "HEAD"] => out = format!("{:040x}", self.commits),
                ["doas", "git", "-C", "/etc", "commit", ..] => self.commits += 1,
                ["doas", "git", "-C", "/etc", "status", ..] if self.wrong == "dirty" => out = " M motd\n".to_string(),
                ["doas", "git", ..] => {}
                ["rang", "rollback", to] if ![LAST, BEFORE].contains(to) => {
                    (code, out) = if self.wrong == "taken" { (0, String::new()) } else { (1, "no /etc/passwd; nothing was changed".to_string()) };
                }
                ["rang", "rollback", to] => {
                    let tried = *to == LAST && self.installed == OLD;
                    self.installed = if *to == LAST { NEW.to_vec() } else { OLD.to_vec() };
                    (code, out) = image(&mut self.owed, tried);
                }
                ["ao", "rm", "--yes", "t-tool"] => {
                    self.installed = vec![NEW[0]];
                    (code, out) = image(&mut self.owed, self.hook);
                }
                ["rang", "apply"] => (code, out) = image(&mut self.owed, true),
                ["doas", "mv", from, _] => self.unchecked = *from == CHECKED[0],
                ["doas", "sh", "-c", _] => self.hook = true,
                ["doas", "rm", HOOK] => self.hook = false,
                ["ls", OWED] => code = i32::from(!self.owed),
                ["apk", "info", "-v"] => out = self.installed.join("\n"),
                other => panic!("not expected: {other:?}"),
            }
            Ran { code: Some(code), out, err: String::new() }
        }
    }

    fn failing(wrong: &'static str) -> Vec<usize> {
        let mut m = Fake { wrong, installed: NEW.to_vec(), commits: 1, unchecked: false, hook: false, owed: false };
        checks(&mut |argv| m.run(argv), BEFORE, LAST).iter().enumerate().filter(|(_, (_, r))| r.is_err()).map(|(i, _)| i + 1).collect()
    }

    #[test]
    fn each_wrong_thing_is_found() {
        assert!(failing("").is_empty());
        assert_eq!(failing("passwd"), [1]);
        assert_eq!(failing("taken"), [1]);
        assert_eq!(failing("dirty"), [1, 10]);
        // the status 0 where the image could not be made, and nothing said about it
        assert_eq!(failing("status"), [3, 7]);
        assert_eq!(failing("silent"), [3, 5, 6, 7]);
    }
}
