//! How `build.sh` stops (F130, F124, F62), with the real command in the build's own container, on a copy
//! of what it reads until it has its packages:
//!   - a mirror that cannot be reached is tried three times and named as the reason, and the lock
//!     file is not called stale;
//!   - next to another build in the same checkout it does not start, and changes nothing there; when
//!     that one is gone, also by a kill, the next one starts;
//!   - a command that fails in one of its functions stops it there, also when that function was
//!     called by another one. Such a command is planted at the start of the function.
//! The container has no network, so no build gets further than the packages it cannot fetch.
//!
//! Usage: build_guard <checkout>   (test/build-guard.sh compiles and runs it)
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

const BESIDE: &str = "build.sh: another build is running in this checkout, and two at once damage each other: \
                      wait for its end, or build in a copy of the checkout";

/// What a build said, and its exit status.
struct Said {
    status: Option<i32>,
    text: String,
}

/// It got as far as the packages.
fn started(s: &Said) -> Result<(), String> {
    let at = s.text.lines().any(|l| l.starts_with("fetching ") && l.ends_with(" recipe.lock"));
    if at { Ok(()) } else { Err("it did not come to the packages of recipe.lock".into()) }
}

fn no_mirror(s: &Said, mirror: &str) -> Result<(), String> {
    started(s)?;
    let end = format!("build.sh: the package index of the mirror {mirror} could not be fetched, in 3 tries: ");
    let again = s.text.lines().filter(|l| l.starts_with("build.sh: apk fetch failed, retrying (")).count();
    if s.status != Some(1) {
        Err("the exit status is not 1".into())
    } else if again != 2 {
        Err(format!("it tried again {again} times, not twice"))
    } else if !s.text.lines().last().is_some_and(|l| l.starts_with(&end)) {
        Err("its last line does not name the mirror".into())
    } else if let Some(l) = s.text.lines().find(|l| l.contains("stale") || l.contains(" is not in ")) {
        Err(format!("it blames the lock file: {l}"))
    } else {
        Ok(())
    }
}

fn beside(s: &Said) -> Result<(), String> {
    if s.status == Some(1) && s.text.trim_end() == BESIDE { Ok(()) } else { Err("it was not refused with that line alone".into()) }
}

/// The command and the function that it comes to, where the planted command stands.
const PLANTS: [(&str, &str); 12] = [
    ("rootfs", "rootfs"), ("efi", "efi"), ("iso", "efi"), ("sbom", "rootfs"), ("all", "rootfs"), ("lock", "lock"), ("cli", "install_tools"), ("views", "install_tools"),
    ("os-verify", "install_tools"), ("guest-check", "install_tools"), ("rollback-check", "install_tools"), ("wallpaper", "install_tools"),
];
const WENT_ON: &str = "the build went on after a command that failed";

/// `script` with a failing command at the start of `function`, and a line that says it was passed over.
fn planted(script: &str, function: &str) -> Option<String> {
    let head = format!("\n{function}() {{\n");
    (script.matches(&head).count() == 1).then(|| script.replace(&head, &format!("{head}  echo 'planted'; false\n  echo '{WENT_ON}'\n")))
}

fn stopped(s: &Said) -> Result<(), String> {
    if !s.text.lines().any(|l| l == "planted") {
        Err("it did not come to the planted command".into())
    } else if s.text.contains(WENT_ON) {
        Err("it went on after a command that failed".into())
    } else if s.status != Some(1) {
        Err("the exit status is not 1".into())
    } else {
        Ok(())
    }
}

/// The value of a plain `NAME="value"` of recipe.conf.
fn recipe(text: &str, name: &str) -> Option<String> {
    let value = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('='))?;
    let value = value.split(" #").next()?.trim().trim_matches('"');
    (!value.is_empty() && !value.contains('$')).then(|| value.to_string())
}

/// The copy of the checkout, and a container that plays another build. Both go with it.
struct Fixture {
    dir: PathBuf,
    src: PathBuf,
    image: String,
    other: Option<String>,
}

impl Fixture {
    fn docker(&self, before: &[&str], after: &[&str]) -> Result<Said, String> {
        let mount = format!("{}:/src", self.src.display());
        let out = Command::new("docker")
            .arg("run")
            .args(["--rm", "--network", "none", "-v", &mount, "-w", "/src"])
            .args(before)
            .arg(&self.image)
            .args(after)
            .output()
            .map_err(|e| format!("docker: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        Ok(Said { status: out.status.code(), text })
    }

    fn build(&self, command: &str) -> Result<Said, String> {
        let me = fs::metadata(&self.dir).map_err(|e| e.to_string())?;
        let (uid, gid) = (format!("HOST_UID={}", me.uid()), format!("HOST_GID={}", me.gid()));
        self.docker(&["-e", "SOURCE_DATE_EPOCH=1", "-e", &uid, "-e", &gid], &["sh", "/src/build.sh", command])
    }

    /// Another container has the lock of the checkout, as a build has it, until it is killed.
    /// It gives out/ an owner of its own, so that a change of it is seen.
    fn occupy(&mut self) -> Result<(), String> {
        let said = self.docker(&["-d"], &["sh", "-c", "exec 9< . && flock 9 && chown 7:7 out && : > locked && sleep 300"])?;
        self.other = Some(said.text.trim().to_string());
        let began = Instant::now();
        while !self.src.join("locked").exists() {
            if began.elapsed() > Duration::from_secs(60) {
                return Err(format!("the other container did not take the lock: {}", said.text));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn leave(&mut self) {
        if let Some(id) = self.other.take() {
            let _ = Command::new("docker").args(["kill", &id]).output();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.leave();
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fixture(root: &Path) -> Result<(Fixture, String), String> {
    let conf = fs::read_to_string(root.join("recipe.conf")).map_err(|e| format!("recipe.conf: {e}"))?;
    let value = |name: &str| recipe(&conf, name).ok_or(format!("recipe.conf has no plain {name}"));
    let (mirror, branch) = (value("ALPINE_MIRROR")?, value("ALPINE_BRANCH")?);
    let dir = std::env::temp_dir().join(format!("build-guard.{}", std::process::id()));
    let src = dir.join("src");
    fs::create_dir_all(&src).map_err(|e| format!("{}: {e}", src.display()))?;
    let f = Fixture { dir, src, image: format!("alpine:{}", branch.trim_start_matches('v')), other: None };
    for name in ["build.sh", "recipe.conf", "recipe.lock", "recipe", "keys"] {
        let copied = Command::new("cp").arg("-R").arg(root.join(name)).arg(&f.src).status();
        if !copied.is_ok_and(|s| s.success()) {
            return Err(format!("{name} was not copied"));
        }
    }
    Ok((f, mirror))
}

fn run(root: &Path) -> Result<bool, String> {
    let (mut f, mirror) = fixture(root)?;
    let mut good = true;
    let mut tell = |what: &str, s: &Said, verdict: Result<(), String>| match verdict {
        Ok(()) => println!("ok   - {what}"),
        Err(why) => {
            good = false;
            println!("FAIL - {what}: {why}; exit status {:?}:\n{}", s.status, s.text);
        }
    };
    let s = f.build("rootfs")?;
    tell("a mirror that cannot be reached is tried three times and named as the reason, not the lock file", &s, no_mirror(&s, &mirror));

    f.occupy()?;
    let s = f.build("rootfs")?;
    let owner = fs::metadata(f.src.join("out")).map(|m| (m.uid(), m.gid())).map_err(|e| format!("out: {e}"))?;
    let untouched = if owner == (7, 7) { Ok(()) } else { Err(format!("out/ belongs to {owner:?} now")) };
    tell("a second build in the same checkout is refused, and changes no owner in out/", &s, beside(&s).and(untouched));

    f.leave();
    let s = f.build("rootfs")?;
    tell("when the other one is gone, even killed, the next build starts", &s, started(&s));

    let script = fs::read_to_string(root.join("build.sh")).map_err(|e| format!("build.sh: {e}"))?;
    for (command, function) in PLANTS {
        let with = planted(&script, function).ok_or(format!("build.sh has no function {function}"))?;
        fs::write(f.src.join("build.sh"), with).map_err(|e| format!("build.sh: {e}"))?;
        let s = f.build(command)?;
        tell(&format!("{command}: a command that fails in {function} stops the build"), &s, stopped(&s));
    }
    Ok(good)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root] = args.as_slice() else {
        eprintln!("usage: build_guard <checkout>");
        return ExitCode::from(2);
    };
    match run(Path::new(root)) {
        Ok(good) => ExitCode::from(u8::from(!good)),
        Err(e) => {
            println!("FAIL - {e}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(status: i32, text: &str) -> Said {
        Said { status: Some(status), text: text.into() }
    }
    const TRIES: &str = "fetching 48 package(s) of recipe.lock\nbuild.sh: apk fetch failed, retrying (1/3)\nbuild.sh: apk fetch failed, retrying (2/3)\n";
    const END: &str = "build.sh: the package index of the mirror https://m could not be fetched, in 3 tries: nothing is wrong with recipe.lock\n";

    #[test]
    fn only_three_tries_and_the_name_of_the_mirror_pass() {
        assert_eq!(no_mirror(&said(1, &format!("{TRIES}{END}")), "https://m"), Ok(()));
        assert!(no_mirror(&said(0, &format!("{TRIES}{END}")), "https://m").is_err());
        assert!(no_mirror(&said(1, &format!("{TRIES}{END}")), "https://other").is_err());
        assert!(no_mirror(&said(1, TRIES), "https://m").is_err());
        assert!(no_mirror(&said(1, &format!("fetching 48 package(s) of recipe.lock\n{END}")), "https://m").is_err());
        // As it was before F130.
        let old = "fetching 2 package(s) of recipe.lock\nbuild.sh: recipe.lock: package zlib 1 is not in https://m/v3\n\
                   build.sh: recipe.lock names a package version the mirror does not have (the lock is stale or was edited)\n";
        assert!(no_mirror(&said(1, old), "https://m").is_err());
        assert!(no_mirror(&said(1, &format!("{old}{TRIES}{END}")), "https://m").unwrap_err().contains("blames"));
    }

    #[test]
    fn a_refusal_is_that_line_and_nothing_more() {
        assert_eq!(beside(&said(1, &format!("{BESIDE}\n"))), Ok(()));
        assert!(beside(&said(0, BESIDE)).is_err());
        assert!(beside(&said(1, &format!("{TRIES}{BESIDE}\n"))).is_err());
        assert!(beside(&said(1, "")).is_err());
    }

    #[test]
    fn a_failing_command_is_planted_once_and_has_to_stop_the_build() {
        let script = "x() {\n  a\n}\n\nrootfs() {\n  b\n}\n";
        assert_eq!(planted(script, "rootfs").unwrap(), format!("x() {{\n  a\n}}\n\nrootfs() {{\n  echo 'planted'; false\n  echo '{WENT_ON}'\n  b\n}}\n"));
        assert_eq!(planted(script, "efi"), None);
        assert_eq!(stopped(&said(1, "planted\n")), Ok(()));
        assert!(stopped(&said(0, "planted\n")).is_err());
        assert!(stopped(&said(1, "something else\n")).is_err());
        assert!(stopped(&said(1, &format!("planted\n{WENT_ON}\n"))).is_err());
    }

    #[test]
    fn a_plain_value_of_the_recipe_is_read() {
        let text = "# ALPINE_MIRROR=no\nALPINE_MIRROR_OLD=x\nALPINE_MIRROR=\"https://m/alpine\" # the mirror\nA=$B\n";
        assert_eq!(recipe(text, "ALPINE_MIRROR").as_deref(), Some("https://m/alpine"));
        assert_eq!(recipe(text, "A"), None);
        assert_eq!(recipe(text, "ALPINE_BRANCH"), None);
    }
}
