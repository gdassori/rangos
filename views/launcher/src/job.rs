//! A program in the foreground (D08.10, "What Enter does", the `program` row on a TTY):
//! the argv is started as a child in a process group of its own, that group is given the
//! terminal, and the launcher waits. When the child ends, or is stopped with `Ctrl-Z`,
//! the launcher takes the terminal back. One program at a time.
//!
//! No shell is involved: the child is `execvp` of the argv. The launcher must be the
//! foreground group of its controlling terminal for any of the job control; where it is
//! not (its input is a pipe, it was given a terminal that is not its own), the child
//! simply runs in the launcher's group and is waited for.
//!
//! A signal that ends the launcher, and the terminal going away (`end_on_signals`), are
//! taken by threads of their own, whatever the main thread is doing: the program in the
//! foreground and a suspended one get the signal too, the terminal is given back, and the
//! process exits with `128 + n`.
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

/// Whom to signal for the program in the foreground, and for the suspended one (a process,
/// or minus a process group); 0 when there is none. For the thread of `end_on_signals`.
static FOREGROUND: AtomicI32 = AtomicI32::new(0);
static SUSPENDED: AtomicI32 = AtomicI32::new(0);

/// The terminal the launcher reads (its standard input), as the launcher found it.
pub struct Tty {
    modes: Option<libc::termios>,
    /// The launcher is the foreground process group of this terminal.
    controls: bool,
}

fn modes_of_stdin() -> Option<libc::termios> {
    // SAFETY: tcgetattr fills the struct it is given, or fails.
    unsafe {
        let mut t = std::mem::zeroed::<libc::termios>();
        (libc::tcgetattr(0, &mut t) == 0).then_some(t)
    }
}

impl Tty {
    /// Reads the terminal's modes, and stops the launcher from being stopped when it
    /// takes the terminal back from the background (`SIGTTOU`), as a shell does.
    pub fn here() -> Tty {
        // SAFETY: plain system calls on this process and its standard input.
        let controls = unsafe {
            libc::signal(libc::SIGTTOU, libc::SIG_IGN);
            libc::isatty(0) == 1 && libc::tcgetpgrp(0) == libc::getpgrp()
        };
        Tty { modes: modes_of_stdin(), controls }
    }

    pub fn is_terminal(&self) -> bool {
        self.modes.is_some()
    }

    /// The modes the launcher found: what a program is started with, and what the
    /// launcher goes back to after one (which may have left the terminal in any mode).
    pub fn restore(&self) {
        if let Some(t) = &self.modes {
            // SAFETY: the struct is the one tcgetattr filled.
            unsafe { libc::tcsetattr(0, libc::TCSADRAIN, t) };
        }
    }

    /// For the plain mode: keys one at a time, not echoed, no signal from a key.
    pub fn keys_one_at_a_time(&self) {
        if let Some(t) = &self.modes {
            let mut raw = *t;
            raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            // SAFETY: as above.
            unsafe { libc::tcsetattr(0, libc::TCSADRAIN, &raw) };
        }
    }

    /// SIGTERM, SIGHUP and a SIGINT from outside end the launcher, and so does the
    /// terminal going away, from threads that wait for just that: the main thread may be
    /// waiting for a program, or be inside the terminal's event source, which does not
    /// come back once the terminal is gone. The hang-up is watched on the terminal itself
    /// as well as by its signal: the signal goes to the foreground process group, which
    /// is the program's while one runs. The program in the foreground gets the same
    /// signal, a suspended one is ended; unless the terminal is gone, `leave` and the
    /// modes the launcher found give it back. Exit status `128 + n`.
    pub fn end_on_signals(&self, leave: impl Fn() + Send + 'static) {
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        fn finish(sig: libc::c_int) -> ! {
            // SAFETY: signals to our own children, and _exit.
            unsafe {
                let fore = FOREGROUND.load(Ordering::SeqCst);
                if fore != 0 {
                    libc::kill(fore, sig);
                    libc::kill(fore, libc::SIGCONT);
                }
                let stopped = SUSPENDED.load(Ordering::SeqCst);
                if stopped != 0 {
                    libc::kill(stopped, libc::SIGTERM);
                    libc::kill(stopped, libc::SIGCONT);
                }
                libc::_exit(128 + sig)
            }
        }
        let modes = self.modes;
        if let Ok(mut signals) = signal_hook::iterator::Signals::new([SIGTERM, SIGHUP, SIGINT]) {
            std::thread::spawn(move || {
                let Some(sig) = signals.forever().next() else { return };
                if sig != SIGHUP {
                    leave();
                    if let Some(t) = &modes {
                        // SAFETY: the struct is the one tcgetattr filled.
                        unsafe { libc::tcsetattr(0, libc::TCSADRAIN, t) };
                    }
                }
                finish(sig);
            });
        }
        if modes.is_some() {
            std::thread::spawn(|| loop {
                // Nothing is asked for: a hang-up and an error are reported all the same,
                // and nothing else is, so this sleeps until the terminal is gone.
                let mut fd = libc::pollfd { fd: 0, events: 0, revents: 0 };
                // SAFETY: poll on one descriptor, in a struct of this thread.
                let n = unsafe { libc::poll(&mut fd, 1, -1) };
                if n > 0 && fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                    finish(SIGHUP);
                }
                if n < 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                    return;
                }
            });
        }
    }

    fn take_back(&self) {
        if self.controls {
            // SAFETY: plain system calls; SIGTTOU is ignored, so the call cannot stop us.
            unsafe {
                libc::tcsetpgrp(0, libc::getpgrp());
                // Keys typed at the program that it never read are not the launcher's.
                libc::tcflush(0, libc::TCIFLUSH);
            }
        }
    }
}

/// A started program.
pub struct Job {
    pid: libc::pid_t,
    /// It has a process group of its own, which holds the terminal while it runs.
    own_group: bool,
    /// The terminal modes it had when it was stopped.
    modes: Option<libc::termios>,
    pub started: Instant,
}

impl Job {
    /// Whom a signal for this program goes to: its process group when it has its own.
    fn target(&self) -> libc::pid_t {
        if self.own_group {
            -self.pid
        } else {
            self.pid
        }
    }
}

/// How a wait ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ended {
    /// The exit status; `128 + n` for a program ended by signal `n`.
    Exited(i32),
    /// Stopped (`Ctrl-Z`): it can be resumed or ended.
    Stopped,
}

/// Start the argv, by its path, each element one argument. The terminal is in the modes
/// the launcher found, and belongs to the program from its first instruction.
pub fn start(argv: &[String], tty: &Tty) -> io::Result<Job> {
    let Some(program) = argv.first() else { return Err(io::Error::other("an empty argv")) };
    let own_group = tty.controls;
    let mut cmd = Command::new(program);
    cmd.args(&argv[1..]);
    // SAFETY: the closure runs in the child between fork and exec and makes only
    // async-signal-safe system calls.
    unsafe {
        cmd.pre_exec(move || {
            if own_group {
                libc::setpgid(0, 0);
                // SIGTTOU is still ignored here (inherited), so this cannot stop the child.
                libc::tcsetpgrp(0, libc::getpid());
            }
            // What the launcher ignores or handles, a program gets as it was by default.
            for sig in [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP, libc::SIGTTIN, libc::SIGTTOU] {
                libc::signal(sig, libc::SIG_DFL);
            }
            Ok(())
        });
    }
    tty.restore();
    let spawned = cmd.spawn();
    let child = match spawned {
        Ok(child) => child,
        Err(e) => {
            // The child may have taken the terminal before its exec failed.
            tty.take_back();
            return Err(e);
        }
    };
    let pid = child.id() as libc::pid_t;
    if own_group {
        // Also from this side, so that it holds whichever of the two runs first.
        // SAFETY: plain system calls on our own child.
        unsafe {
            libc::setpgid(pid, pid);
            libc::tcsetpgrp(0, pid);
        }
    }
    let job = Job { pid, own_group, modes: None, started: Instant::now() };
    FOREGROUND.store(job.target(), Ordering::SeqCst);
    Ok(job)
}

/// The status of the child when it has changed: `Ok(None)` when it has not (only with
/// `WNOHANG`), `Err` when there is no such child to wait for.
fn wait_status(pid: libc::pid_t, flags: libc::c_int) -> Result<Option<libc::c_int>, ()> {
    loop {
        let mut status = 0;
        // SAFETY: waitpid on our own child, with a place for the status.
        let r = unsafe { libc::waitpid(pid, &mut status, flags) };
        if r == pid {
            return Ok(Some(status));
        }
        if r == 0 {
            return Ok(None);
        }
        if io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            return Err(());
        }
    }
}

fn ended(status: libc::c_int) -> Ended {
    if libc::WIFSTOPPED(status) {
        Ended::Stopped
    } else if libc::WIFSIGNALED(status) {
        Ended::Exited(128 + libc::WTERMSIG(status))
    } else {
        Ended::Exited(libc::WEXITSTATUS(status))
    }
}

/// Wait until the program ends or is stopped; then the terminal is the launcher's again,
/// in the modes the launcher found.
pub fn wait(job: &mut Job, tty: &Tty) -> Ended {
    let how = match wait_status(job.pid, libc::WUNTRACED) {
        Ok(Some(status)) => ended(status),
        _ => Ended::Exited(127),
    };
    FOREGROUND.store(0, Ordering::SeqCst);
    tty.take_back();
    if how == Ended::Stopped {
        job.modes = modes_of_stdin();
        SUSPENDED.store(job.target(), Ordering::SeqCst);
    }
    tty.restore();
    how
}

/// Bring a stopped program back: its modes, the terminal, and the signal to go on.
/// `wait` comes next.
pub fn resume(job: &mut Job, tty: &Tty) {
    SUSPENDED.store(0, Ordering::SeqCst);
    FOREGROUND.store(job.target(), Ordering::SeqCst);
    // SAFETY: plain system calls on our own child and its group.
    unsafe {
        if let Some(t) = &job.modes {
            libc::tcsetattr(0, libc::TCSADRAIN, t);
        }
        if job.own_group && tty.controls {
            libc::tcsetpgrp(0, job.pid);
        }
        libc::kill(job.target(), libc::SIGCONT);
    }
    job.started = Instant::now();
}

/// End a stopped program: asked to (`SIGTERM`), and after two seconds made to (`SIGKILL`).
pub fn end(job: Job) {
    SUSPENDED.store(0, Ordering::SeqCst);
    let to = job.target();
    // SAFETY: signals to our own child (and its group).
    unsafe {
        libc::kill(to, libc::SIGTERM);
        libc::kill(to, libc::SIGCONT);
    }
    let asked = Instant::now();
    loop {
        match wait_status(job.pid, libc::WNOHANG) {
            Ok(Some(status)) if !libc::WIFSTOPPED(status) => return,
            Err(()) => return,
            _ => {}
        }
        if asked.elapsed() >= Duration::from_secs(2) {
            // SAFETY: as above.
            unsafe { libc::kill(to, libc::SIGKILL) };
            let _ = wait_status(job.pid, 0);
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a terminal of its own (the tests' input is not one, or not theirs) a
    /// program runs in the launcher's group: its arguments reach it one by one, and its
    /// exit status comes back.
    #[test]
    fn a_program_runs_by_its_argv_and_its_status_comes_back() {
        let dir = std::env::temp_dir().join(format!("launcher-job-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tty = Tty { modes: None, controls: false };
        let out = dir.join("ran");
        let script = dir.join("recorder");
        std::fs::write(&script, "#!/bin/sh\nout=$1; shift\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done > \"$out\"\nexit 3\n").unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let argv: Vec<String> = [script.to_str().unwrap(), out.to_str().unwrap(), "a b; touch pwn", "$(touch pwn)", ""].map(String::from).to_vec();
        // A script just written can be "busy" for a moment when another test's thread
        // forked while it was open: that is the tests' doing, so they try again.
        let start = |argv: &[String], tty: &Tty| loop {
            match start(argv, tty) {
                Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) => std::thread::sleep(Duration::from_millis(10)),
                other => return other,
            }
        };
        let mut job = start(&argv, &tty).unwrap();
        assert_eq!(wait(&mut job, &tty), Ended::Exited(3));
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "a b; touch pwn\n$(touch pwn)\n\n");
        assert!(!dir.join("pwn").exists());
        // A program that is not there is an error, not a status.
        assert!(start(&[dir.join("gone").to_str().unwrap().to_string()], &tty).is_err());
        assert!(start(&[], &tty).is_err());
        // Ended by a signal: 128 + the signal. A stopped program can be ended.
        std::fs::write(&script, "#!/bin/sh\nkill -TERM $$\n").unwrap();
        let mut job = start(&argv[..1], &tty).unwrap();
        assert_eq!(wait(&mut job, &tty), Ended::Exited(128 + libc::SIGTERM));
        std::fs::write(&script, "#!/bin/sh\nkill -STOP $$\nsleep 30\n").unwrap();
        let mut job = start(&argv[..1], &tty).unwrap();
        assert_eq!(wait(&mut job, &tty), Ended::Stopped);
        let began = Instant::now();
        end(job);
        assert!(began.elapsed() < Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
