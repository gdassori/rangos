//! `rang lock` (T08.25, D08.3): the lock screen of the desktop, which the password of the account
//! opens, and the watcher that locks an idle desktop and one that goes to sleep.
//!
//! Everything locks by `rang lock`: the key, the row of the launcher, idleness and the sleep. It
//! ends when the screen is locked. What stays is the holder, `rang lock --hold`, which waits for
//! the locker, swaylock:
//! - when the password was right, the mark `session-sway.locked` is emptied and it is over;
//! - when swaylock dies in another way, sway keeps the screen covered, with nothing on it to type
//!   a password into: the holder starts it again;
//! - when sway dies, the mark stays as it is. session-sway reads it and ends the session, where
//!   an unlocked one goes on in text: a crash must not open what was locked.
//!
//! It is not a wall between programs of one account: each of them can end the locker.
use crate::{deskd, pkg, theme};
use std::fs::{File, TryLockError};
use std::io::{IsTerminal, Read, Seek, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const USAGE: &str = "\
usage: rang lock            locks the screen of the desktop
       rang lock --watch    started by the desktop: locks when idle and before the sleep
";
pub const MAN: &str = "\
.SH LOCK
\\fBrang lock\\fR locks the screen of the desktop and ends when it is locked; the password of the account opens it. The key is Mod+Ctrl+l, and the launcher has the row \\fBlock\\fR. The desktop locks by itself after ten minutes without input and before the machine sleeps, and after fifteen the screens go dark. A program that shows a video can hold this off.
.PP
The file \\fBlock.conf\\fR in the product directory of XDG_CONFIG_HOME (or ~/.config) has other times, a line for each: \\fBlock 5m\\fR and \\fBdark 90s\\fR, in minutes or seconds, or \\fBnever\\fR. It is read when the desktop starts. The lock before the sleep stays in every case.
.PP
On the live medium the account has no password, so nothing could open the screen again: there it is never locked. Without a desktop there is nothing to lock: leave the session with the row \\fBlog out\\fR of the launcher. Exit status: 0 the screen is locked, 1 it is not, 2 usage.
";

const SWAYLOCK: &str = "/usr/bin/swaylock";
const SWAYIDLE: &str = "/usr/bin/swayidle";
/// Of the locks of the session, next to those of session-sway, which reads it. The holder has a
/// lock on it, and it says `LOCKED` from when the screen is locked until the password opens it.
const MARK: &str = "session-sway.locked";
const LOCKED: &str = "locked\n";
/// The process of the watcher of this session.
const WATCHER: &str = "session-sway.idle";
/// The locker has to have the screen within this time.
const TIME: Duration = Duration::from_secs(15);
/// So often a locker that dies is started again, if none of them lives for `TIME`.
const AGAIN: u32 = 5;

/// What a desktop of this account has for its programs, and its directory in /run/user.
struct Session {
    env: Vec<(&'static str, String)>,
    dir: PathBuf,
}

fn session() -> Result<Session, String> {
    extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: a system call that takes nothing and cannot fail.
    let uid = unsafe { getuid() };
    if uid == 0 {
        return Err("this locks the desktop of an account: run it as that account, not as root".into());
    }
    let env = deskd::environment(uid).map_err(|e| format!("{e}. A text session is left with the row `log out` of the launcher"))?;
    Ok(Session { env, dir: PathBuf::from(format!("/run/user/{uid}")) })
}

/// Whether a password can open the screen again. The installer asks for one; the account of the
/// live medium has none (build.sh).
fn can_open() -> Result<(), String> {
    match pkg::has_repo() {
        true => Ok(()),
        false => Err("this is the live medium: its account has no password, and nothing could open the screen again".into()),
    }
}

fn lock() -> Result<(), String> {
    can_open()?;
    let s = session()?;
    let path = s.dir.join(MARK);
    let said = |e: std::io::Error| format!("{}: {e}", path.display());
    let mark = File::options().read(true).write(true).create(true).truncate(false).open(&path).map_err(said)?;
    match mark.try_lock() {
        Ok(()) => {}
        // Another one has locked it, or is about to.
        Err(TryLockError::WouldBlock) => return wait_for(&path),
        Err(TryLockError::Error(e)) => return Err(said(e)),
    }
    extern "C" {
        fn setsid() -> i32;
    }
    let mut holder = Command::new("/proc/self/exe");
    // Its standard input is the mark, and with it the lock on it. It outlives who asked: a
    // terminal that is closed, the watcher that waits for the end of its command.
    holder.args(["lock", "--hold"]).stdin(mark).stdout(Stdio::piped()).stderr(Stdio::null()).current_dir("/");
    // SAFETY: a plain system call between fork and exec.
    unsafe {
        holder.pre_exec(|| {
            setsid();
            Ok(())
        });
    }
    let mut child = holder.spawn().map_err(|e| format!("rang lock --hold: {e}"))?;
    let mut word = String::new();
    // One line, or the end of the holder.
    let mut pipe = child.stdout.take().ok_or("no pipe")?;
    let mut byte = [0];
    while let Ok(1) = pipe.read(&mut byte) {
        if byte[0] == b'\n' {
            break;
        }
        word.push(byte[0] as char);
    }
    if word == LOCKED.trim_end() { Ok(()) } else { Err(if word.is_empty() { "the locker did not start".into() } else { word }) }
}

fn wait_for(mark: &Path) -> Result<(), String> {
    let end = Instant::now() + TIME;
    while Instant::now() < end {
        if std::fs::read_to_string(mark).is_ok_and(|t| t == LOCKED) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("another rang lock has begun, and the screen is not locked".into())
}

/// How a locker ended: whether it had the screen, and whether the password was right.
struct End {
    had: bool,
    opened: bool,
    how: String,
}

/// Starts lockers until one is opened. `one` runs a locker to its end, and calls what it gets when
/// that has the screen. `gone`: whether sway has ended. `locked`: the screen is locked now.
fn hold(one: &mut dyn FnMut(&mut dyn FnMut()) -> End, gone: &mut dyn FnMut() -> bool, locked: &mut dyn FnMut(), pause: Duration) -> Result<(), String> {
    let (mut ever, mut short) = (false, 0);
    loop {
        let begun = Instant::now();
        let end = one(locked);
        ever |= end.had;
        if end.opened && end.had {
            // swaylock ends just as well when sway dies under it. What dies takes a moment.
            std::thread::sleep(pause);
            return if gone() { Err("the desktop ended while it was locked".into()) } else { Ok(()) };
        }
        if !ever {
            return Err(format!("the screen is not locked: {}", end.how));
        }
        short = if begun.elapsed() < TIME { short + 1 } else { 1 };
        if gone() || short > AGAIN {
            return Err(format!("the screen stays covered: {}", end.how));
        }
        std::thread::sleep(pause);
    }
}

fn locker(s: &Session, conf: Option<&Path>, has: &mut dyn FnMut()) -> End {
    let mut c = Command::new(SWAYLOCK);
    // It writes a line to this descriptor when it has the screen.
    c.args(["--ready-fd", "1"]).envs(s.env.iter().cloned()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    if let Some(conf) = conf {
        c.arg("--config").arg(conf);
    }
    let failed = |how: String| End { had: false, opened: false, how };
    let mut child = match c.spawn() {
        Ok(child) => child,
        Err(e) => return failed(format!("{SWAYLOCK}: {e}")),
    };
    let had = child.stdout.take().is_some_and(|mut ready| matches!(ready.read(&mut [0]), Ok(1)));
    if had {
        has();
    }
    match child.wait() {
        Ok(status) => End { had, opened: status.success(), how: format!("swaylock ended ({status})") },
        Err(e) => failed(format!("swaylock: {e}")),
    }
}

/// The mark is the standard input.
fn holder(out: &mut dyn Write) -> Result<(), String> {
    use std::os::fd::AsFd;
    let mut mark = File::from(std::io::stdin().as_fd().try_clone_to_owned().map_err(|e| e.to_string())?);
    let mut write = |text: &str| mark.set_len(0).and_then(|()| mark.rewind()).and_then(|()| mark.write_all(text.as_bytes()));
    let s = session()?;
    write("").map_err(|e| format!("the mark: {e}"))?;
    let conf = theme::config_dir().ok().map(|d| d.join("theme/swaylock.conf")).filter(|f| f.is_file());
    let mut told = false;
    let ended = hold(
        &mut |has| locker(&s, conf.as_deref(), has),
        &mut || session().is_err(),
        &mut || {
            let _ = write(LOCKED);
            if !std::mem::replace(&mut told, true) {
                let _ = write!(out, "{LOCKED}").and_then(|()| out.flush());
            }
        },
        Duration::from_millis(500),
    );
    if ended.is_ok() {
        let _ = write("");
    }
    ended
}

// --- idleness --------------------------------------------------------------------------------------

/// Seconds without input until the screen is locked and until the screens go dark; `None`: never.
#[derive(Debug, PartialEq)]
struct Times {
    lock: Option<u32>,
    dark: Option<u32>,
}

/// What `lock.conf` says, and what is wrong with it: a bad line leaves its time as it is.
fn times(text: &str) -> (Times, Vec<String>) {
    let (mut times, mut wrong) = (Times { lock: Some(600), dark: Some(900) }, vec![]);
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let value = |w: &str| match w {
            "never" => Some(None),
            w => {
                let (n, unit) = w.strip_suffix('m').map(|n| (n, 60)).or(w.strip_suffix('s').map(|n| (n, 1)))?;
                let n: u32 = n.parse().ok()?;
                n.checked_mul(unit).filter(|s| (1..=86400).contains(s)).map(Some)
            }
        };
        match words.as_slice() {
            ["lock", w] if value(w).is_some() => times.lock = value(w).flatten(),
            ["dark", w] if value(w).is_some() => times.dark = value(w).flatten(),
            _ => wrong.push(format!("not understood: {line}")),
        }
    }
    (times, wrong)
}

/// The arguments of swayidle. It runs each command with `sh -c` and, with `-w`, waits for its end:
/// the machine sleeps when the screen is locked, not before.
fn idle(times: &Times, can_lock: bool) -> Vec<String> {
    const LOCK: &str = "/usr/bin/rang lock";
    const ON: &str = "swaymsg 'output * power on'";
    let mut args = vec!["-w".to_string()];
    let mut add = |words: &[&str]| args.extend(words.iter().map(|w| w.to_string()));
    if let Some(after) = times.lock.filter(|_| can_lock) {
        add(&["timeout", &after.to_string(), LOCK]);
    }
    if let Some(after) = times.dark {
        add(&["timeout", &after.to_string(), "swaymsg 'output * power off'", "resume", ON, "after-resume", ON]);
    }
    if can_lock {
        // `lock`: what `loginctl lock-session` asks for.
        add(&["before-sleep", LOCK, "lock", LOCK]);
    }
    args
}

/// Becomes the watcher, in the place of the one that this session has.
fn watch(err: &mut dyn Write) -> Result<(), String> {
    let s = session()?;
    let conf = theme::config_dir()?.join("lock.conf");
    let (times, wrong) = times(&std::fs::read_to_string(&conf).unwrap_or_default());
    for w in wrong {
        let _ = writeln!(err, "rang lock: {}: {w}", conf.display());
    }
    let args = idle(&times, can_open().is_ok());
    let file = s.dir.join(WATCHER);
    if let Some(old) = std::fs::read_to_string(&file).ok().and_then(|p| p.trim().parse::<u32>().ok()) {
        if std::fs::read_link(format!("/proc/{old}/exe")).is_ok_and(|e| e == Path::new(SWAYIDLE)) {
            let _ = Command::new("kill").arg(old.to_string()).status();
        }
    }
    std::fs::write(&file, format!("{}\n", std::process::id())).map_err(|e| format!("{}: {e}", file.display()))?;
    Err(format!("{SWAYIDLE}: {}", Command::new(SWAYIDLE).args(args).envs(s.env).stdin(Stdio::null()).exec()))
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let did = match words.as_slice() {
        [] => lock(),
        ["--watch"] => watch(err),
        // Its reader is `lock`, which passes on what it says.
        ["--hold"] => {
            return match holder(out) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(out, "{e}");
                    1
                }
            };
        }
        ["-h" | "--help"] => {
            let _ = write!(out, "{USAGE}");
            return 0;
        }
        _ => {
            let _ = write!(err, "{USAGE}");
            return 2;
        }
    };
    match did {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "rang lock: {e}");
            // A key and the launcher have no terminal to say it on.
            if let (false, Ok(s)) = (std::io::stderr().is_terminal(), session()) {
                let _ = Command::new("/usr/bin/notify-send").args(["--app-name", "rang", "--", &format!("Not locked: {e}")]).envs(s.env).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            }
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `hold` with lockers that end as `ends` says; how often the screen was said to be locked.
    fn held(ends: &[(bool, bool)], sway_ends_after: usize) -> (Result<(), String>, usize, usize) {
        let (begun, mut locked) = (std::cell::Cell::new(0), 0);
        let did = hold(
            &mut |has| {
                let (had, opened) = *ends.get(begun.get()).unwrap_or(ends.last().unwrap());
                begun.set(begun.get() + 1);
                if had {
                    has();
                }
                End { had, opened, how: "it ended".into() }
            },
            &mut || begun.get() >= sway_ends_after,
            &mut || locked += 1,
            Duration::ZERO,
        );
        (did, begun.get(), locked)
    }

    #[test]
    fn the_password_ends_it_and_a_dead_locker_is_started_again() {
        assert_eq!(held(&[(true, true)], 99), (Ok(()), 1, 1));
        assert_eq!(held(&[(true, false), (true, false), (true, true)], 99), (Ok(()), 3, 3));
        // One that never had the screen, whatever it ends with, has locked nothing.
        assert_eq!(held(&[(false, false)], 99), (Err("the screen is not locked: it ended".into()), 1, 0));
        assert_eq!(held(&[(false, true)], 99).0, Err("the screen is not locked: it ended".into()));
    }

    #[test]
    fn a_dead_sway_or_a_locker_that_always_dies_is_not_an_open_screen() {
        // swaylock says that all went well when sway is gone.
        assert_eq!(held(&[(true, true)], 1), (Err("the desktop ended while it was locked".into()), 1, 1));
        assert_eq!(held(&[(true, false)], 1), (Err("the screen stays covered: it ended".into()), 1, 1));
        assert_eq!(held(&[(true, false), (false, false)], 99), (Err("the screen stays covered: it ended".into()), AGAIN as usize + 1, 1));
        // After it was locked, a locker that could not have the screen and ends well opens nothing.
        assert!(held(&[(true, false), (false, true)], 99).0.is_err());
    }

    #[test]
    fn the_times_of_the_file() {
        let of = |text| times(text);
        assert_eq!(of(""), (Times { lock: Some(600), dark: Some(900) }, vec![]));
        assert_eq!(of("# mine\n lock 5m \n\ndark 90s\n"), (Times { lock: Some(300), dark: Some(90) }, vec![]));
        assert_eq!(of("lock never\ndark never"), (Times { lock: None, dark: None }, vec![]));
        for bad in ["lock", "lock 5", "lock 0m", "lock -1m", "lock 5h", "lock 99999999m", "dark 5m 6m", "lock=5m", "lock 4294967295m"] {
            let (times, wrong) = of(bad);
            assert_eq!((times, wrong), (Times { lock: Some(600), dark: Some(900) }, vec![format!("not understood: {bad}")]), "{bad}");
        }
    }

    #[test]
    fn the_sleep_always_locks_and_the_live_medium_never() {
        let all = idle(&Times { lock: Some(600), dark: Some(900) }, true).join("|");
        assert!(all.starts_with("-w|timeout|600|/usr/bin/rang lock|timeout|900|swaymsg 'output * power off'|resume|"), "{all}");
        assert!(all.ends_with("|before-sleep|/usr/bin/rang lock|lock|/usr/bin/rang lock"), "{all}");
        let never = idle(&Times { lock: None, dark: None }, true).join("|");
        assert_eq!(never, "-w|before-sleep|/usr/bin/rang lock|lock|/usr/bin/rang lock");
        let live = idle(&Times { lock: Some(600), dark: Some(900) }, false).join("|");
        assert!(!live.contains("rang lock") && live.contains("timeout|900|"), "{live}");
    }
}
