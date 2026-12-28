//! The launcher on the desktop (D08.10, T08.18): one process for the whole session, which
//! shows and hides the box. The box is a terminal window (foot, `app_id` `PRODUCT_ID.launcher`)
//! with the launcher in it (`--window`): shown is started, hidden is ended, so that a box that
//! comes up is always the first one, and one that fails takes nothing with it.
//!
//! What it is asked comes on a socket of the user: one of three words, `show`, `hide` and
//! `toggle`. There is no word that runs anything. The answer comes when it is done: nothing, or
//! the reason why not.
//!
//! It sleeps until a word comes, the box is left, or the desktop ends (its connection to the
//! compositor, over which nothing is ever said, is closed then).
use crate::cli::PRODUCT_ID;
use crate::window::FOOT;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use view_core::sanitize;

/// The three words.
pub const WORDS: [&str; 3] = ["show", "hide", "toggle"];

/// A caller that says nothing, or a box that does not end, is waited for this long.
const PATIENCE: Duration = Duration::from_secs(2);

fn runtime() -> Result<PathBuf, String> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute());
    dir.ok_or_else(|| "XDG_RUNTIME_DIR is not set: this is no session of a login".to_string())
}

fn socket(runtime: &Path) -> PathBuf {
    runtime.join(PRODUCT_ID).join("launcher.sock")
}

fn ask(socket: &Path, word: &str) -> io::Result<String> {
    let mut s = UnixStream::connect(socket)?;
    s.write_all(format!("{word}\n").as_bytes())?;
    let mut answer = String::new();
    s.read_to_string(&mut answer)?;
    Ok(answer)
}

/// `rang launcher show|hide|toggle`. Exit status: 0 done, 1 not.
pub fn say(word: &str, err: &mut dyn Write) -> u8 {
    let answer = runtime().and_then(|dir| {
        ask(&socket(&dir), word).map_err(|e| format!("the launcher of the desktop does not answer ({e}); `rang launcher` by itself is the text box"))
    });
    match answer {
        Ok(answer) if answer.is_empty() => 0,
        Ok(why) | Err(why) => {
            let _ = writeln!(err, "rang launcher: {}", sanitize::line(why.trim_end()));
            1
        }
    }
}

/// The box: a process, and a descriptor that can be read once it has ended.
struct Shown {
    child: Child,
    ended: OwnedFd,
}

fn poll(fds: &mut [libc::pollfd], wait: libc::c_int) -> bool {
    // SAFETY: poll on descriptors that are open, in an array of the caller.
    unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait) > 0 }
}

fn reading(fd: libc::c_int) -> libc::pollfd {
    libc::pollfd { fd, events: libc::POLLIN, revents: 0 }
}

impl Shown {
    fn start(mut command: Command) -> io::Result<Shown> {
        // SAFETY: a system call that is async-signal-safe, in the child before its exec. The box
        // ends with this process: another one would not know of it.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        // SAFETY: a system call about our own child; the descriptor it gives is nobody else's.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0) } as libc::c_int;
        if fd < 0 {
            let e = io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        // SAFETY: as above.
        Ok(Shown { child, ended: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    fn end(mut self) {
        // SAFETY: a signal to our own child, which has not been waited for.
        unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) };
        if !poll(&mut [reading(self.ended.as_raw_fd())], PATIENCE.as_millis() as libc::c_int) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// Does what a word says; the answer to it.
fn obey(word: &str, shown: &mut Option<Shown>, open: &mut dyn FnMut() -> io::Result<Shown>) -> String {
    match (word, shown.take()) {
        ("hide" | "toggle", Some(s)) => s.end(),
        ("show", Some(s)) => *shown = Some(s),
        ("show" | "toggle", None) => match open() {
            Ok(s) => *shown = Some(s),
            Err(e) => return format!("cannot open its window: {e}\n"),
        },
        ("hide", None) => {}
        (_, before) => {
            *shown = before;
            return format!("the words are {}\n", WORDS.join(", "));
        }
    }
    String::new()
}

/// The configuration of its window: the first one in the directories foot itself looks in. A
/// session whose `XDG_CONFIG_HOME` is another one puts a directory before that of the system
/// (`session-sway`).
fn config(dirs: &str) -> String {
    let files = dirs.split(':').filter(|d| d.starts_with('/')).map(|d| format!("{d}/foot/launcher.ini"));
    files.into_iter().find(|f| Path::new(f).is_file()).unwrap_or_else(|| "/etc/xdg/foot/launcher.ini".to_string())
}

/// The terminal window with the launcher in it.
fn window() -> io::Result<Shown> {
    let me = std::env::current_exe()?;
    let mut foot = Command::new(FOOT);
    foot.arg(format!("--config={}", config(std::env::var("XDG_CONFIG_DIRS").as_deref().unwrap_or(""))));
    foot.arg(format!("--app-id={PRODUCT_ID}.launcher")).args(["--title=launcher", "--"]).arg(me);
    foot.args(["--window", "--notice", "/run/os/disk.notice", "--notice", "/run/os/esp.notice"]);
    foot.stdin(Stdio::null());
    Shown::start(foot)
}

/// The socket, which only the user can reach. One that nobody answers on is left from before.
fn listen(path: &Path) -> Result<UnixListener, String> {
    if UnixStream::connect(path).is_ok() {
        return Err("it is running already".to_string());
    }
    let _ = std::fs::remove_file(path);
    let bound = || {
        std::fs::create_dir_all(path.parent().unwrap_or(path))?;
        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(listener)
    };
    bound().map_err(|e: io::Error| format!("{}: {e}", path.display()))
}

/// One caller: its word, what comes of it, and the answer.
fn serve(mut caller: UnixStream, shown: &mut Option<Shown>, open: &mut dyn FnMut() -> io::Result<Shown>) {
    let _ = caller.set_read_timeout(Some(PATIENCE));
    // The longest word and its line end; whoever says more is not a caller of ours.
    let mut said = [0u8; 8];
    let mut n = 0;
    while n < said.len() && !said[..n].contains(&b'\n') {
        match caller.read(&mut said[n..]) {
            Ok(0) | Err(_) => break,
            Ok(more) => n += more,
        }
    }
    let answer = obey(String::from_utf8_lossy(&said[..n]).trim_end_matches('\n'), shown, open);
    let _ = caller.write_all(answer.as_bytes());
}

/// `os-launcher --resident [--show]`: started by the configuration of the desktop. Exit
/// status: 0 the desktop ended, 1 it could not start.
pub fn run(show: bool, err: &mut dyn Write) -> u8 {
    let started = runtime().and_then(|dir| {
        let display = std::env::var_os("WAYLAND_DISPLAY").ok_or("WAYLAND_DISPLAY is not set: this is no graphical session")?;
        let desktop = UnixStream::connect(dir.join(display)).map_err(|e| format!("the desktop does not answer: {e}"))?;
        Ok((listen(&socket(&dir))?, desktop, socket(&dir)))
    });
    let (listener, desktop, path) = match started {
        Ok(started) => started,
        Err(why) => {
            let _ = writeln!(err, "rang launcher: {why}");
            return 1;
        }
    };
    let mut shown = None;
    if show {
        let _ = write!(err, "{}", obey("show", &mut shown, &mut window));
    }
    loop {
        let ended = shown.as_ref().map_or(-1, |s: &Shown| s.ended.as_raw_fd());
        let mut fds = [reading(listener.as_raw_fd()), reading(desktop.as_raw_fd()), reading(ended)];
        if !poll(&mut fds, -1) {
            continue;
        }
        if fds[1].revents != 0 {
            break;
        }
        if fds[2].revents != 0 {
            if let Some(mut s) = shown.take() {
                let _ = s.child.wait();
            }
        }
        if fds[0].revents != 0 {
            if let Ok((caller, _)) = listener.accept() {
                serve(caller, &mut shown, &mut window);
            }
        }
    }
    if let Some(s) = shown {
        s.end();
    }
    let _ = std::fs::remove_file(path);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sleeper() -> io::Result<Shown> {
        let mut c = Command::new("/bin/sleep");
        c.arg("60");
        Shown::start(c)
    }

    #[test]
    fn the_three_words_and_no_other() {
        let mut shown = None;
        let mut told = |word: &str| (obey(word, &mut shown, &mut sleeper), shown.as_ref().map(|s| s.child.id()));
        assert_eq!(told("hide"), (String::new(), None));
        let (said, first) = told("show");
        assert!(said.is_empty() && first.is_some());
        // Shown already: the same box. A word that is none changes nothing.
        assert_eq!(told("show"), (String::new(), first));
        assert_eq!(told("run"), ("the words are show, hide, toggle\n".to_string(), first));
        assert_eq!(told("toggle"), (String::new(), None));
        let (_, second) = told("toggle");
        assert!(second.is_some() && second != first);
        assert_eq!(told("hide"), (String::new(), None));
        let failed = obey("show", &mut None, &mut || Err(io::Error::other("no")));
        assert_eq!(failed, "cannot open its window: no\n");
    }

    #[test]
    fn a_word_over_the_socket_and_a_box_that_ends_by_itself() {
        let dir = std::env::temp_dir().join(format!("launcher-resident-{}", std::process::id()));
        let path = socket(&dir);
        let listener = listen(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let at = path.clone();
        let caller = std::thread::spawn(move || [ask(&at, "show").unwrap(), ask(&at, "").unwrap(), ask(&at, "run").unwrap()]);
        let mut shown = None;
        let mut briefly = || Shown::start(Command::new("/bin/true"));
        for _ in 0..3 {
            serve(listener.accept().unwrap().0, &mut shown, &mut briefly);
        }
        let no = "the words are show, hide, toggle\n";
        assert_eq!(caller.join().unwrap(), ["", no, no]);
        // The descriptor says that the box is gone.
        let s = shown.unwrap();
        assert!(poll(&mut [reading(s.ended.as_raw_fd())], 5000));
        s.end();
        // A second one is refused while there is an answer, and takes a socket that has none.
        assert_eq!(listen(&path).unwrap_err(), "it is running already");
        // (A child that another test starts at this moment has the old one open until its exec.)
        drop(listener);
        assert!((0..500).any(|_| listen(&path).is_ok() || { std::thread::sleep(Duration::from_millis(10)); false }));
        assert_eq!(config(&format!("x:/nonexistent:{}", dir.display())), "/etc/xdg/foot/launcher.ini");
        std::fs::create_dir_all(dir.join("foot")).unwrap();
        std::fs::write(dir.join("foot/launcher.ini"), "").unwrap();
        assert_eq!(config(&format!("x:/nonexistent:{}", dir.display())), format!("{}/foot/launcher.ini", dir.display()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
