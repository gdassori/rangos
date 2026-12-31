//! `os-session-audio` (T08.4, D03.10): PipeWire, WirePlumber and pipewire-pulse for the
//! desktop session of one account. session-sway starts this program after the session bus,
//! and ends it with the session; they are per-account daemons and need the login's
//! XDG_RUNTIME_DIR and bus, so no OpenRC service starts them. Each daemon is restarted when
//! it ends, at most three times in a minute (then a minute's pause): a daemon that cannot
//! start must not spin. A daemon that is not installed is skipped, so a session without the
//! audio packages still comes up.
//!
//! It is one of the alternate names of the static `rang` binary (argv[0], like os-netstate):
//! build.sh and the installer link it at /usr/libexec/os/os-session-audio.
use std::ffi::{c_int, OsStr};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const NAME: &str = "os-session-audio";

/// The daemons of a session, in the order they start. pipewire-pulse needs PipeWire.
const DAEMONS: [&str; 3] = ["pipewire", "wireplumber", "pipewire-pulse"];

/// A daemon that keeps ending is restarted at most this many times in this window, then
/// paused for the same length of time before the count starts again.
const WINDOW: Duration = Duration::from_secs(60);
const MAX_TRIES: u32 = 3;
const QUICK_RESTART: Duration = Duration::from_secs(1);
const PAUSE: Duration = Duration::from_secs(60);
/// How often the supervisor looks at its children and at the stop flag.
const TICK: Duration = Duration::from_millis(25);

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn signal(sig: c_int, handler: usize) -> usize;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}
const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

extern "C" fn on_signal(_: c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// The restart policy of one daemon: after an exit, when it may start again. Mirrors the
/// shell loop it replaces: at most three quick restarts inside a minute, then a pause of a
/// minute that also resets the count and the window.
#[derive(Debug, Clone)]
struct Backoff {
    since: Instant,
    tries: u32,
    next: Option<Instant>,
}

impl Backoff {
    fn new(now: Instant) -> Self {
        Self { since: now, tries: 0, next: None }
    }

    /// Records an exit at `now` and returns the delay before the next start.
    fn on_exit(&mut self, now: Instant) -> Duration {
        if now.saturating_duration_since(self.since) > WINDOW {
            self.since = now;
            self.tries = 0;
        }
        self.tries += 1;
        if self.tries > MAX_TRIES {
            self.since = now;
            self.tries = 0;
            self.next = Some(now + PAUSE);
            PAUSE
        } else {
            self.next = Some(now + QUICK_RESTART);
            QUICK_RESTART
        }
    }

    /// True once `next` has come; the daemon may start (or wait for another event).
    fn ready(&mut self, now: Instant) -> bool {
        match self.next {
            Some(at) if now < at => false,
            Some(_) => {
                self.next = None;
                true
            }
            None => true,
        }
    }
}

struct Daemon {
    name: &'static str,
    child: Option<Child>,
    backoff: Backoff,
}

impl Daemon {
    fn new(name: &'static str, now: Instant) -> Self {
        Self { name, child: None, backoff: Backoff::new(now) }
    }

    fn spawn(&mut self) -> std::io::Result<()> {
        let child = Command::new(self.name).spawn()?;
        self.child = Some(child);
        Ok(())
    }

    fn ended(&mut self, now: Instant) {
        self.child = None;
        self.backoff.on_exit(now);
    }
}

/// `command -v`: an executable regular file of that name in one directory of PATH.
fn on_path(prog: &str, path: Option<&OsStr>) -> bool {
    let Some(path) = path else { return false };
    for dir in path.as_bytes().split(|&b| b == b':') {
        let dir: &[u8] = if dir.is_empty() { b"." } else { dir };
        let mut candidate = PathBuf::from(OsStr::from_bytes(dir));
        candidate.push(prog);
        if let Ok(meta) = std::fs::metadata(&candidate) {
            if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
                return true;
            }
        }
    }
    false
}

fn stop(daemons: &mut [Daemon]) {
    for d in daemons.iter_mut() {
        if let Some(child) = d.child.as_ref() {
            // SAFETY: a plain kill of the child we spawned; it gets the TERM the shell trap
            // sent to each daemon, and waits for it below.
            unsafe {
                kill(child.id() as c_int, SIGTERM);
            }
        }
    }
    for d in daemons.iter_mut() {
        if let Some(mut child) = d.child.take() {
            let _ = child.wait();
        }
    }
}

pub fn run(_args: &[String], _out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    STOP.store(false, Ordering::SeqCst);
    // SAFETY: plain signal dispositions for the three termination signals; the handler only
    // stores a flag.
    unsafe {
        signal(SIGHUP, on_signal as *const () as usize);
        signal(SIGINT, on_signal as *const () as usize);
        signal(SIGTERM, on_signal as *const () as usize);
    }
    let path = std::env::var_os("PATH");
    let now = Instant::now();
    let mut daemons: Vec<Daemon> =
        DAEMONS.iter().filter(|p| on_path(p, path.as_deref())).map(|p| Daemon::new(p, now)).collect();

    while !STOP.load(Ordering::SeqCst) {
        let now = Instant::now();
        for d in daemons.iter_mut() {
            if d.child.is_none() && d.backoff.ready(now) {
                if let Err(e) = d.spawn() {
                    let _ = writeln!(err, "{NAME}: {}: {e}", d.name);
                    d.ended(now);
                }
            }
            let exited = match d.child.as_mut() {
                Some(child) => match child.try_wait() {
                    Ok(None) => false,
                    Ok(Some(_)) => true,
                    Err(_) => true,
                },
                None => false,
            };
            if exited {
                d.ended(Instant::now());
            }
        }
        std::thread::sleep(TICK);
    }
    stop(&mut daemons);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_at_most_three_times_in_a_minute_then_pauses() {
        let t0 = Instant::now();
        let mut b = Backoff::new(t0);
        let t = |s: f64| t0 + Duration::from_secs_f64(s);
        assert_eq!(b.on_exit(t(10.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(12.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(14.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(16.0)), PAUSE);
        assert!(!b.ready(t(75.0)));
        assert!(b.ready(t(76.5)));
        assert_eq!(b.on_exit(t(80.0)), QUICK_RESTART);
    }

    #[test]
    fn a_quiet_minute_resets_the_count() {
        let t0 = Instant::now();
        let mut b = Backoff::new(t0);
        let t = |s: f64| t0 + Duration::from_secs_f64(s);
        assert_eq!(b.on_exit(t(61.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(62.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(63.0)), QUICK_RESTART);
        assert_eq!(b.on_exit(t(64.0)), PAUSE);
    }

    #[test]
    fn ready_once_the_delay_has_passed() {
        let t0 = Instant::now();
        let mut b = Backoff::new(t0);
        let next = t0 + b.on_exit(t0);
        assert!(!b.ready(next - Duration::from_millis(1)));
        assert!(b.ready(next));
        assert!(b.ready(next));
    }

    #[test]
    fn on_path_finds_only_executables() {
        let base = std::env::temp_dir().join(format!("os-session-audio-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let write = |name: &str, mode: u32| {
            let p = base.join(name);
            std::fs::write(&p, b"#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        write("pipewire", 0o755);
        write("wireplumber", 0o644);
        let path = base.as_os_str();
        assert!(on_path("pipewire", Some(path)));
        assert!(!on_path("wireplumber", Some(path)));
        assert!(!on_path("pipewire-pulse", Some(path)));
        assert!(!on_path("pipewire", None));
        let _ = std::fs::remove_dir_all(&base);
    }
}
