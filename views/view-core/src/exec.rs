//! Process execution for sources and actions (D07.2, D07.9). An argv is executed directly
//! (`execvp` through `std::process::Command`), never through a shell. Children get a cleaned
//! environment, no stdin, their own session (no controlling terminal, so a command cannot
//! draw on the view or read its keys) and bounded output and run time.
use std::fmt;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIGKILL: i32 = 9;
const SIGTERM: i32 = 15;
/// After SIGTERM a process gets this long before SIGKILL.
pub const GRACE: Duration = Duration::from_secs(2);
/// How long the output of a command is still read after it has exited.
const LINGER: Duration = Duration::from_millis(250);

extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
    fn setsid() -> i32;
}

/// How a command ended. `Display` is the text of the status bar (D07.2).
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Exit(i32),
    Signal(i32),
    NotFound,
    Timeout,
    /// Could not be started for another reason (permission, not an executable).
    Failed(String),
    /// The broker did not run it (`root`, D07.9): why.
    Refused(String),
    /// The broker ended while it ran.
    Lost,
    /// The broker had the request and ended before it said whether it runs.
    Unknown,
}

impl Status {
    pub fn ok(&self) -> bool {
        *self == Status::Exit(0)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Status::Exit(0) => write!(f, "ok"),
            Status::Exit(n) => write!(f, "exit {n}"),
            Status::Signal(n) => {
                let name = match n {
                    1 => "HUP",
                    2 => "INT",
                    3 => "QUIT",
                    4 => "ILL",
                    6 => "ABRT",
                    7 => "BUS",
                    8 => "FPE",
                    9 => "KILL",
                    11 => "SEGV",
                    13 => "PIPE",
                    14 => "ALRM",
                    15 => "TERM",
                    _ => return write!(f, "killed by SIG{n}"),
                };
                write!(f, "killed by SIG{name}")
            }
            Status::NotFound => write!(f, "not found"),
            Status::Timeout => write!(f, "timeout"),
            Status::Failed(e) => write!(f, "cannot run: {e}"),
            Status::Refused(why) => write!(f, "not run: {why}"),
            Status::Lost => write!(f, "the broker went away, the command may still run"),
            Status::Unknown => write!(f, "not known whether it ran: look before you do it again"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub status: Status,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Bounds of one run: wall time and how much of each stream is kept (the rest is read
/// and dropped, so the child never blocks on a full pipe).
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub timeout: Duration,
    pub stdout: usize,
    pub stderr: usize,
}

/// The commands of one running view: what is started through it can be stopped through
/// it. It holds the children that are running or not yet reaped; their pid is also their
/// process group (`setsid`). A pid is removed under the lock in the same step that reaps
/// it, so a signal sent under the lock can never reach a recycled pid. Once `kill_all`
/// has closed it nothing starts through it any more.
#[derive(Clone, Default)]
pub struct Procs(Arc<Mutex<Live>>);

#[derive(Default)]
struct Live {
    /// Set by `kill_all`, under the lock, before the first signal: no child after that.
    closed: bool,
    pids: Vec<i32>,
}

/// Make the calling process the leader of a new session, and so of its own process
/// group, without a controlling terminal. Runs in the forked child before exec.
fn new_session() -> std::io::Result<()> {
    // SAFETY: setsid is async-signal-safe and touches no memory.
    if unsafe { setsid() } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

impl Procs {
    pub fn new() -> Procs {
        Procs::default()
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn spawn(&self, argv: &[String]) -> Result<Child, Status> {
        let Some(prog) = argv.first() else {
            return Err(Status::Failed("empty command".into()));
        };
        let mut c = Command::new(prog);
        c.args(&argv[1..]).env_clear();
        for k in ["PATH", "HOME", "LANG", "TERM"] {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        c.env("NO_COLOR", "1");
        if let Some(home) = std::env::var_os("HOME").filter(|h| std::path::Path::new(h).is_dir()) {
            c.current_dir(home);
        }
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // SAFETY: the closure only makes a syscall and reads errno. If it fails the command
        // is not executed and `spawn` returns its error: a child is only ever registered as
        // the leader of its own process group, the one the signals below are sent to.
        unsafe {
            c.pre_exec(new_session);
        }
        // The lock is held across the spawn: `kill_all` sees either no child or a registered
        // one, and after it has closed the registry no child is started at all.
        let mut l = self.live();
        if l.closed {
            return Err(Status::Failed("the view is stopping".into()));
        }
        match c.spawn() {
            Ok(ch) => {
                l.pids.push(ch.id() as i32);
                Ok(ch)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Status::NotFound),
            Err(e) => Err(Status::Failed(e.to_string())),
        }
    }

    /// Reap the child if it has exited; `None` while it runs.
    fn reap(&self, ch: &mut Child) -> Option<Status> {
        let mut l = self.live();
        let st = match ch.try_wait() {
            Ok(None) => return None,
            Ok(Some(st)) => match (st.code(), st.signal()) {
                (Some(c), _) => Status::Exit(c),
                (None, Some(s)) => Status::Signal(s),
                _ => Status::Failed("unknown exit status".into()),
            },
            Err(e) => Status::Failed(e.to_string()),
        };
        let pid = ch.id() as i32;
        l.pids.retain(|p| *p != pid);
        Some(st)
    }

    /// Signal the process group of a child that has not been reaped yet.
    fn signal(&self, ch: &Child, sig: i32) {
        let pid = ch.id() as i32;
        let l = self.live();
        if l.pids.contains(&pid) {
            // SAFETY: plain syscall; the pid is unreaped while it is listed, so it is ours.
            unsafe { kill(-pid, sig) };
        }
    }

    /// SIGTERM to the group, SIGKILL after the grace period; returns once the child is reaped.
    fn terminate(&self, ch: &mut Child) -> Status {
        self.signal(ch, SIGTERM);
        let end = Instant::now() + GRACE;
        loop {
            if let Some(st) = self.reap(ch) {
                return st;
            }
            if Instant::now() >= end {
                self.signal(ch, SIGKILL);
                loop {
                    if let Some(st) = self.reap(ch) {
                        return st;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

struct Sink {
    data: Mutex<Vec<u8>>,
    done: AtomicBool,
}

/// Read a stream to its end on a thread, keeping the first `cap` bytes.
fn drain(mut r: impl Read + Send + 'static, cap: usize) -> Arc<Sink> {
    let sink = Arc::new(Sink { data: Mutex::new(Vec::new()), done: AtomicBool::new(false) });
    let s = sink.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut d = s.data.lock().unwrap_or_else(|e| e.into_inner());
                    let room = cap.saturating_sub(d.len());
                    d.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        s.done.store(true, Ordering::SeqCst);
    });
    sink
}

fn take(s: &Sink) -> Vec<u8> {
    std::mem::take(&mut *s.data.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Longest line `stream` hands over in one piece; a longer one is split.
const LINE_MAX: usize = 4096;

impl Procs {
    /// Run a command to its end and capture its output. Past the timeout the process group
    /// gets SIGTERM, then SIGKILL, and the status is `Timeout`.
    pub fn run(&self, argv: &[String], lim: &Limits) -> Output {
        let mut ch = match self.spawn(argv) {
            Ok(c) => c,
            Err(status) => return Output { status, stdout: vec![], stderr: vec![] },
        };
        let out = drain(ch.stdout.take().expect("piped"), lim.stdout);
        let err = drain(ch.stderr.take().expect("piped"), lim.stderr);
        let deadline = Instant::now() + lim.timeout;
        let mut pause = Duration::from_micros(500);
        let mut exited: Option<(Status, Instant)> = None;
        let status = loop {
            if exited.is_none() {
                exited = self.reap(&mut ch).map(|st| (st, Instant::now()));
            }
            if let Some((st, at)) = &exited {
                // The streams normally end with the process. If something it started keeps
                // a pipe open (a daemon), a short wait is enough: keep what was read.
                let read = out.done.load(Ordering::SeqCst) && err.done.load(Ordering::SeqCst);
                if read || at.elapsed() >= LINGER {
                    break st.clone();
                }
            } else if Instant::now() >= deadline {
                self.terminate(&mut ch);
                break Status::Timeout;
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(10));
        };
        Output { status, stdout: take(&out), stderr: take(&err) }
    }

    /// Run a command and pass its stdout on line by line (decoded lossily, without the line
    /// end) until it ends. Returns its status and the first `stderr_cap` bytes of stderr.
    /// There is no timeout: a stream ends by itself or through `kill_all`.
    pub fn stream(
        &self,
        argv: &[String],
        stderr_cap: usize,
        on_line: &mut dyn FnMut(String),
    ) -> (Status, Vec<u8>) {
        let mut ch = match self.spawn(argv) {
            Ok(c) => c,
            Err(status) => return (status, vec![]),
        };
        let mut out = ch.stdout.take().expect("piped");
        let err = drain(ch.stderr.take().expect("piped"), stderr_cap);
        let (mut buf, mut line) = ([0u8; 4096], Vec::new());
        let mut emit = |line: &mut Vec<u8>| {
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            on_line(String::from_utf8_lossy(line).into_owned());
            line.clear();
        };
        loop {
            match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for &b in &buf[..n] {
                        if b == b'\n' {
                            emit(&mut line);
                        } else {
                            line.push(b);
                            if line.len() >= LINE_MAX {
                                emit(&mut line);
                            }
                        }
                    }
                }
            }
        }
        if !line.is_empty() {
            emit(&mut line);
        }
        let status = loop {
            if let Some(st) = self.reap(&mut ch) {
                break st;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        // What it wrote to stderr is normally all read by now; if something it started
        // keeps that pipe open, a short wait is enough.
        let end = Instant::now() + LINGER;
        while !err.done.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        (status, take(&err))
    }

    /// Stop every child that is still running and start no other (the view exits): under
    /// one lock the registry is closed and each process group gets SIGTERM, then SIGKILL
    /// goes to those still there after the grace period. The threads that started them
    /// reap them; this returns as soon as none is left. A thread that was about to start
    /// a command gets `Failed` instead.
    pub fn kill_all(&self) {
        let sig = |s: i32| {
            let mut l = self.live();
            l.closed = true;
            for &pid in l.pids.iter() {
                // SAFETY: plain syscall on a pid that is unreaped while the lock is held.
                unsafe { kill(-pid, s) };
            }
        };
        sig(SIGTERM);
        let end = Instant::now() + GRACE;
        while !self.live().pids.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        sig(SIGKILL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn run(argv: &[String], lim: &Limits) -> Output {
        Procs::new().run(argv, lim)
    }
    fn stream(argv: &[String], cap: usize, f: &mut dyn FnMut(String)) -> (Status, Vec<u8>) {
        Procs::new().stream(argv, cap, f)
    }
    const LIM: Limits = Limits { timeout: Duration::from_secs(10), stdout: 1 << 20, stderr: 4096 };

    #[test]
    fn captures_output_and_status() {
        let o = run(&argv(&["sh", "-c", "echo out; echo err >&2; exit 3"]), &LIM);
        assert_eq!(
            (o.status.clone(), o.stdout, o.stderr),
            (Status::Exit(3), b"out\n".to_vec(), b"err\n".to_vec())
        );
        assert_eq!(o.status.to_string(), "exit 3");
        assert_eq!(run(&argv(&["true"]), &LIM).status.to_string(), "ok");
    }

    #[test]
    fn not_found_signal_and_timeout() {
        let o = run(&argv(&["/nonexistent/vw-test-cmd"]), &LIM);
        assert_eq!(o.status.to_string(), "not found");
        let o = run(&argv(&["sh", "-c", "kill -9 $$"]), &LIM);
        assert_eq!(
            (o.status.clone(), o.status.to_string()),
            (Status::Signal(9), "killed by SIGKILL".to_string())
        );
        let t0 = Instant::now();
        let lim = Limits { timeout: Duration::from_millis(200), ..LIM };
        let o = run(&argv(&["sleep", "30"]), &lim);
        assert_eq!(o.status.to_string(), "timeout");
        assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    }

    #[test]
    fn no_shell_no_stdin_clean_environment() {
        // One argv element stays one element; nothing is interpreted.
        let o = run(&argv(&["printf", "%s|", "a b; touch /tmp/pwn", "$(id)", "*"]), &LIM);
        assert_eq!(String::from_utf8_lossy(&o.stdout), "a b; touch /tmp/pwn|$(id)|*|");
        // stdin is /dev/null: `cat` ends at once with nothing.
        let o = run(&argv(&["cat"]), &LIM);
        assert_eq!((o.status, o.stdout), (Status::Exit(0), vec![]));
        // cargo sets CARGO_* for the test process: none of it may reach a child.
        assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
        let o = run(&argv(&["env"]), &LIM);
        let env = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(!env.contains("CARGO"), "{env}");
        assert!(env.contains("NO_COLOR=1"), "{env}");
        for l in env.lines() {
            let k = l.split('=').next().unwrap();
            assert!(["PATH", "HOME", "LANG", "TERM", "NO_COLOR", "PWD", "SHLVL", "_"].contains(&k), "{l}");
        }
    }

    #[test]
    fn output_is_capped_and_the_child_is_not_blocked() {
        let lim = Limits { stdout: 1000, ..LIM };
        // 200 KiB is more than a pipe holds: the child only ends if the rest is drained.
        let o = run(&argv(&["sh", "-c", "head -c 200000 /dev/zero; echo done >&2"]), &lim);
        assert_eq!((o.status, o.stdout.len(), o.stderr), (Status::Exit(0), 1000, b"done\n".to_vec()));
    }

    #[test]
    fn a_process_left_behind_with_the_pipe_does_not_hold_the_result() {
        // The command exits at once; what it started keeps stdout open for a while.
        let t0 = Instant::now();
        let o = run(&argv(&["sh", "-c", "echo started; sleep 5 &"]), &LIM);
        assert_eq!((o.status, o.stdout), (Status::Exit(0), b"started\n".to_vec()));
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    }

    #[test]
    fn stream_passes_lines_as_they_come() {
        let mut lines = vec![];
        let (st, err) =
            stream(&argv(&["sh", "-c", "printf 'a\\r\\nb\\n\\377c'; echo e >&2; exit 2"]), 4096, &mut |l| {
                lines.push(l)
            });
        assert_eq!(lines, ["a", "b", "\u{fffd}c"]);
        assert_eq!((st, err), (Status::Exit(2), b"e\n".to_vec()));
    }

    #[test]
    fn a_child_has_no_controlling_terminal() {
        // `setsid`: the child is a session leader, so its pid is its session and group id.
        let o = run(
            &argv(&["sh", "-c", "read -r _ _ _ _ pgrp sid _ < /proc/self/stat; echo $$ $pgrp $sid"]),
            &LIM,
        );
        let s = String::from_utf8_lossy(&o.stdout).into_owned();
        let f: Vec<&str> = s.split_whitespace().collect();
        assert_eq!(f.len(), 3, "{s}");
        assert!(f[0] == f[1] && f[1] == f[2], "{s}");
    }
}

#[cfg(test)]
mod kill_tests {
    use super::*;

    #[test]
    fn nothing_starts_once_the_view_is_stopping() {
        let argv = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let lim = Limits { timeout: Duration::from_secs(10), stdout: 100, stderr: 100 };
        let mark = std::env::temp_dir().join(format!("vw-exec-{}-late", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let script = format!("touch {}; sleep 2", mark.display());
        let procs = Procs::new();
        procs.kill_all();
        // A worker that already held its job gets here after the view was stopped.
        let t0 = Instant::now();
        let o = procs.run(&argv(&["sh", "-c", &script]), &lim);
        assert!(matches!(o.status, Status::Failed(_)), "{:?}", o.status);
        let (st, _) = procs.stream(&argv(&["sh", "-c", &script]), 100, &mut |_| {});
        assert!(matches!(st, Status::Failed(_)), "{st:?}");
        assert!(!mark.exists() && t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
        assert!(procs.live().pids.is_empty());
    }

    #[test]
    fn a_child_that_cannot_lead_its_own_group_is_not_started() {
        let mark = std::env::temp_dir().join(format!("vw-exec-{}-session", std::process::id()));
        let _ = std::fs::remove_file(&mark);
        let mut c = Command::new("touch");
        c.arg(&mark);
        // The second call fails (a session leader cannot make another session): what the
        // child reports must stop the exec and reach the caller of `spawn`.
        // SAFETY: as in `Procs::spawn`.
        unsafe {
            c.pre_exec(|| {
                new_session()?;
                new_session()
            });
        }
        let e = c.spawn().expect_err("the command ran without its own session");
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
        assert!(!mark.exists());
    }

    #[test]
    fn kill_all_stops_what_this_view_started_and_nothing_else() {
        let argv = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let lim = Limits { timeout: Duration::from_secs(60), stdout: 100, stderr: 100 };
        let (mine, other) = (Procs::new(), Procs::new());
        let m = mine.clone();
        let a = argv(&["sleep", "50"]);
        let t = std::thread::spawn(move || m.run(&a, &lim));
        let o = other.clone();
        // This one ignores SIGTERM: only the SIGKILL after the grace period ends it.
        let b = argv(&["sh", "-c", "trap '' TERM; echo up; while :; do sleep 1; done"]);
        let stubborn = Procs::new();
        let s2 = stubborn.clone();
        let t2 = std::thread::spawn(move || {
            let mut up = false;
            let st = s2.stream(&b, 100, &mut |l| up |= l == "up");
            (st.0, up)
        });
        let c = argv(&["sh", "-c", "sleep 1; echo survived"]);
        let t3 = std::thread::spawn(move || o.run(&c, &lim));
        while mine.live().pids.is_empty() || stubborn.live().pids.is_empty() {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::thread::sleep(Duration::from_millis(300)); // the shell has set its trap
        let t0 = Instant::now();
        mine.kill_all();
        assert_eq!(t.join().unwrap().status, Status::Signal(SIGTERM));
        assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
        let t0 = Instant::now();
        stubborn.kill_all();
        assert_eq!(t2.join().unwrap(), (Status::Signal(SIGKILL), true));
        assert!(t0.elapsed() >= GRACE && t0.elapsed() < GRACE + Duration::from_secs(2), "{:?}", t0.elapsed());
        let out = t3.join().unwrap();
        assert_eq!((out.status, out.stdout), (Status::Exit(0), b"survived\n".to_vec()));
    }
}
