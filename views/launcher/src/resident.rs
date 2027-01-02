//! The launcher on the desktop (D08.10, T08.18): one process for the whole session, which
//! shows and hides the box. The box is a terminal window (foot, `app_id` `PRODUCT_ID.launcher`)
//! with the launcher in it (`--window`): shown is started, hidden is ended, so that a box that
//! comes up is always the first one, and one that fails takes nothing with it.
//!
//! What it is asked comes on a socket of the user: one of four words, `show`, `hide`,
//! `toggle` and `shown`. There is no word that runs anything. The answer comes when it is done: nothing, or
//! the reason why not.
//!
//! It sleeps until a word comes, the box is left, or the desktop ends (its connection to the
//! compositor, over which nothing is ever said, is closed then).
use crate::cli::PRODUCT_ID;
use crate::window::FOOT;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use view_core::sanitize;

/// The words.
pub const WORDS: [&str; 4] = ["show", "hide", "toggle", "shown"];

/// The answer to `shown` when it is not.
pub const HIDDEN: &str = "it is hidden\n";

/// A caller that says nothing, or a box that does not end, is waited for this long.
const PATIENCE: Duration = Duration::from_secs(2);

/// The one before, of a desktop that is just ending, is waited for this long: it waits
/// `PATIENCE` for its box.
const BEFORE: Duration = Duration::from_secs(5);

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

/// `rang launcher show|hide|toggle|shown`. Exit status: 0 done, or it is shown; 1 not.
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
        ("shown", Some(s)) => *shown = Some(s),
        ("shown", None) => return HIDDEN.to_string(),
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
    files.into_iter().find(|f| Path::new(f).is_file()).unwrap_or_else(|| format!("/usr/share/{PRODUCT_ID}/xdg/foot/launcher.ini"))
}

/// The files with what the system has to say: the disk, the boot partition, and the login
/// (`session-tty`), which names the services that did not start.
pub fn notices() -> Vec<PathBuf> {
    let login = std::env::var_os("XDG_RUNTIME_DIR").map(|dir| Path::new(&dir).join("os-login.notice"));
    ["/run/os/disk.notice", "/run/os/esp.notice"].map(PathBuf::from).into_iter().chain(login).collect()
}

/// The terminal window with the launcher in it.
fn window() -> io::Result<Shown> {
    let me = std::env::current_exe()?;
    let mut foot = Command::new(FOOT);
    foot.arg(format!("--config={}", config(std::env::var("XDG_CONFIG_DIRS").as_deref().unwrap_or(""))));
    foot.arg(format!("--app-id={PRODUCT_ID}.launcher")).args(["--title=launcher", "--"]).arg(me);
    foot.arg("--window");
    for file in notices() {
        foot.arg("--notice").arg(file);
    }
    foot.stdin(Stdio::null());
    Shown::start(foot)
}

/// The socket, which only the user can reach, and the lock that makes its owner the only one:
/// taken before the socket is touched, given back after it is removed. The file of the lock
/// stays. (The lock is not inherited: std opens files with close-on-exec.)
struct Place {
    listener: UnixListener,
    path: PathBuf,
    _alone: File,
}

impl Drop for Place {
    // The fields are dropped after this, the lock with them.
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Takes the place, or waits for as long as `wait` until it is free.
fn listen(path: PathBuf, wait: Duration) -> Result<Place, String> {
    let lock = path.with_extension("lock");
    let of = |path: &Path, e: io::Error| format!("{}: {e}", path.display());
    std::fs::create_dir_all(path.parent().unwrap_or(&path)).map_err(|e| of(&path, e))?;
    let alone = OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(&lock).map_err(|e| of(&lock, e))?;
    let end = Instant::now() + wait;
    loop {
        match alone.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if Instant::now() < end => std::thread::sleep(Duration::from_millis(50)),
            Err(TryLockError::WouldBlock) => return Err("it is running already".to_string()),
            Err(TryLockError::Error(e)) => return Err(of(&lock, e)),
        }
    }
    // What is there now is of one that was killed.
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).map_err(|e| of(&path, e))?;
    let place = Place { listener, path, _alone: alone };
    std::fs::set_permissions(&place.path, std::fs::Permissions::from_mode(0o600)).map_err(|e| of(&place.path, e))?;
    Ok(place)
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
        Ok((listen(socket(&dir), BEFORE)?, desktop))
    });
    let (place, desktop) = match started {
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
        let mut fds = [reading(place.listener.as_raw_fd()), reading(desktop.as_raw_fd()), reading(ended)];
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
            if let Ok((caller, _)) = place.listener.accept() {
                serve(caller, &mut shown, &mut window);
            }
        }
    }
    if let Some(s) = shown {
        s.end();
    }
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
        assert_eq!(told("shown"), (String::new(), first));
        assert_eq!(told("run"), ("the words are show, hide, toggle, shown\n".to_string(), first));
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
        let place = listen(path.clone(), Duration::ZERO).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let at = path.clone();
        let caller = std::thread::spawn(move || [ask(&at, "show").unwrap(), ask(&at, "").unwrap(), ask(&at, "run").unwrap()]);
        let mut shown = None;
        let mut briefly = || Shown::start(Command::new("/bin/true"));
        for _ in 0..3 {
            serve(place.listener.accept().unwrap().0, &mut shown, &mut briefly);
        }
        let no = "the words are show, hide, toggle, shown\n";
        assert_eq!(caller.join().unwrap(), ["", no, no]);
        // The descriptor says that the box is gone.
        let s = shown.unwrap();
        assert!(poll(&mut [reading(s.ended.as_raw_fd())], 5000));
        s.end();
        assert_eq!(config(&format!("x:/nonexistent:{}", dir.display())), format!("/usr/share/{PRODUCT_ID}/xdg/foot/launcher.ini"));
        std::fs::create_dir_all(dir.join("foot")).unwrap();
        std::fs::write(dir.join("foot/launcher.ini"), "").unwrap();
        assert_eq!(config(&format!("x:/nonexistent:{}", dir.display())), format!("{}/foot/launcher.ini", dir.display()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Of several that start at once, over a socket that one before them left, one wins, and
    /// it is the one that is heard.
    #[test]
    fn of_several_that_start_at_once_there_is_one() {
        let dir = std::env::temp_dir().join(format!("launcher-at-once-{}", std::process::id()));
        for round in 0..50 {
            let path = socket(&dir.join(round.to_string()));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            drop(UnixListener::bind(&path).unwrap());
            let start = std::sync::Barrier::new(8);
            let got: Vec<_> = std::thread::scope(|s| {
                let one = || {
                    start.wait();
                    listen(path.clone(), Duration::ZERO)
                };
                let all: Vec<_> = (0..8).map(|_| s.spawn(one)).collect();
                all.into_iter().map(|t| t.join().unwrap()).collect()
            });
            let (won, lost): (Vec<_>, Vec<_>) = got.into_iter().partition(Result::is_ok);
            assert_eq!(won.len(), 1, "round {round}");
            assert!(lost.into_iter().all(|l| l.err().unwrap() == "it is running already"));
            let place = won.into_iter().next().unwrap().unwrap();
            let caller = std::thread::spawn(move || ask(&path, "hide").unwrap());
            place.listener.set_nonblocking(true).unwrap();
            assert!(poll(&mut [reading(place.listener.as_raw_fd())], 5000), "round {round}: its socket is another one's");
            serve(place.listener.accept().unwrap().0, &mut None, &mut sleeper);
            assert_eq!(caller.join().unwrap(), "");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The desktop is left and entered again: the next one waits for the one before, and has a
    /// socket of its own then. The box does not hold the lock, nor does what else is started.
    #[test]
    fn the_next_one_waits_for_the_one_before_and_not_for_its_box() {
        let dir = std::env::temp_dir().join(format!("launcher-next-{}", std::process::id()));
        let path = socket(&dir);
        let first = listen(path.clone(), Duration::ZERO).unwrap();
        let held = |pid: &str| {
            let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap();
            fds.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|to| to == path.with_extension("lock")))
        };
        let box_of_first = sleeper().unwrap();
        assert!(held("self") && !held(&box_of_first.child.id().to_string()));
        assert_eq!(listen(path.clone(), Duration::from_millis(100)).err().unwrap(), "it is running already");
        assert!(path.exists());
        let next = std::thread::scope(|s| {
            let next = s.spawn(|| listen(path.clone(), BEFORE));
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
            next.join().unwrap().unwrap()
        });
        assert!(UnixStream::connect(&path).is_ok());
        drop(next);
        assert!(!path.exists() && path.with_extension("lock").exists());
        box_of_first.end();
        // No other failure of the lock is taken for "running already", or for none.
        std::fs::remove_file(path.with_extension("lock")).unwrap();
        std::fs::create_dir(path.with_extension("lock")).unwrap();
        assert!(listen(path.clone(), BEFORE).err().unwrap().contains("launcher.lock: "));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
