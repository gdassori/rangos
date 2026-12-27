//! The status fields (D08.2), drawn on the last row of the screen under the box: the line
//! of the session's status bar, `agent:<id|off>  net:<...>  bat:<...>  HH:MM`. One program
//! knows what the state files and the battery's say, `os-status`; it is asked for its plain
//! text when a state file changes and when the minute does (some milliseconds, for a shell
//! that reads four files). What it prints comes from files other programs write, so it is
//! sanitised and cut short here.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use view_core::sanitize;

/// The line is never longer than this many characters.
const LINE_MAX: usize = 120;

/// No more lines than this are taken from one file of a notice.
const NOTICE_MAX: usize = 8;

/// Where the status comes from. `standard` is the running system; tests point it at
/// fixtures.
#[derive(Debug, Clone)]
pub struct Places {
    /// The program that prints the line.
    pub program: PathBuf,
    /// The directory of the state files it reads, watched for changes.
    pub state: PathBuf,
}

impl Places {
    pub fn standard() -> Places {
        Places { program: PathBuf::from("/usr/libexec/os/os-status"), state: PathBuf::from("/run/os") }
    }
}

/// What a command prints on its first line, for display.
fn first_line(command: &mut Command) -> Option<String> {
    let out = command.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let line = sanitize::line(text.lines().next()?.trim());
    (!line.is_empty()).then(|| line.chars().take(LINE_MAX).collect())
}

/// The line, or only the time when there is no `os-status`.
pub fn line(places: &Places) -> String {
    first_line(Command::new(&places.program).arg("--plain")).unwrap_or_else(|| clock().0)
}

/// A thread that reads the line each time it is asked and calls `there` when it has one.
/// Questions that came meanwhile are one question. It ends when nobody asks any more.
pub fn reader(places: Places, there: impl Fn() + Send + 'static) -> (Sender<()>, Receiver<String>) {
    let (ask, asked) = channel();
    let (tell, told) = channel();
    std::thread::spawn(move || {
        while asked.recv().is_ok() {
            while asked.try_recv().is_ok() {}
            if tell.send(line(&places)).is_err() {
                break;
            }
            there();
        }
    });
    (ask, told)
}

/// The local time as `HH:MM`, and the seconds left in this minute.
pub fn clock() -> (String, u64) {
    // SAFETY: time and localtime_r fill what they are given.
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed::<libc::tm>();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    (format!("{:02}:{:02}", tm.tm_hour, tm.tm_min), (60 - tm.tm_sec.clamp(0, 59)) as u64)
}

/// What the files say, for the lines above the box: sanitised, empty lines left out. A file
/// that is not there says nothing.
pub fn notices(files: &[PathBuf]) -> Vec<String> {
    let text = |f: &PathBuf| fs::read(f).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let line = |l: &str| sanitize::line(l.trim_end());
    files.iter().flat_map(|f| text(f).lines().take(NOTICE_MAX).map(line).collect::<Vec<_>>()).filter(|l| !l.is_empty()).collect()
}

/// Calls `changed` each time a file of `dir` is written, made, renamed or removed: the
/// state files are watched, never read on a timer (D08.10, "Idle cost"). The watching is
/// a thread that sleeps in the kernel until then. `false` when the directory cannot be
/// watched (it is not there): the fields are then read when the clock is.
pub fn watch(dir: &Path, changed: impl Fn() + Send + 'static) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_CREATE | libc::IN_DELETE;
    // SAFETY: inotify calls with a valid C string; the descriptor is owned by the thread.
    let fd = unsafe {
        let fd = libc::inotify_init1(libc::IN_CLOEXEC);
        if fd < 0 {
            return false;
        }
        if libc::inotify_add_watch(fd, path.as_ptr(), mask) < 0 {
            libc::close(fd);
            return false;
        }
        fd
    };
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            // SAFETY: read into a buffer of this size.
            let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                changed();
            } else if n == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                break;
            }
        }
        // SAFETY: the descriptor is this thread's.
        unsafe { libc::close(fd) };
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("launcher-status-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("run")).unwrap();
        fs::create_dir_all(dir.join("power")).unwrap();
        dir
    }

    /// The line of the image's own `os-status`, on fixtures.
    fn shown(dir: &Path) -> String {
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cli/data/session/os-status");
        let mut command = Command::new(script);
        command.arg("--plain").env("OS_STATUS_RUN", dir.join("run")).env("OS_STATUS_POWER", dir.join("power"));
        first_line(&mut command).unwrap()
    }

    #[test]
    fn the_line_is_the_one_of_the_status_bar() {
        let dir = fixture("fields");
        assert!(shown(&dir).starts_with("agent:off  net:off  bat:n/a  "), "{}", shown(&dir));
        for (line, field) in [
            ("eth0 up", "net:eth"),
            ("off", "net:off"),
            ("portal", "net:portal"),
            ("Cafe #1 72%", "net:Cafe #1 72%"),
            ("wlan0 up", "net:wlan0"),
        ] {
            fs::write(dir.join("run/net.state"), format!("{line}\n")).unwrap();
            assert!(shown(&dir).contains(&format!("  {field}  ")), "{line}: {}", shown(&dir));
        }
        fs::create_dir_all(dir.join("power/BAT0")).unwrap();
        fs::write(dir.join("power/BAT0/capacity"), "87\n").unwrap();
        fs::write(dir.join("power/BAT0/status"), "Charging\n").unwrap();
        fs::write(dir.join("run/agent.state"), "one\nsecond line\n").unwrap();
        let line = shown(&dir);
        assert!(line.starts_with("agent:one  net:wlan0  bat:87%+  "), "{line}");
        let (clock, left) = clock();
        assert!(clock.len() == 5 && clock.as_bytes()[2] == b':' && (1..=60).contains(&left), "{clock} {left}");
        assert_eq!(line.len(), "agent:one  net:wlan0  bat:87%+  ".len() + 5, "it ends with the time: {line}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_notices_are_the_lines_of_the_files_that_are_there() {
        let dir = fixture("notices");
        let (a, b, gone) = (dir.join("a"), dir.join("b"), dir.join("gone"));
        fs::write(&a, "one\n\n\x1b[2Jtwo\n").unwrap();
        fs::write(&b, "n\n".repeat(100)).unwrap();
        let said = notices(&[gone, a, b]);
        assert_eq!(said[..2], ["one", "^[[2Jtwo"]);
        assert_eq!(said.len(), 2 + NOTICE_MAX);
        assert!(notices(&[]).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    /// What a state file holds is drawn: an escape sequence in it does not survive, and a
    /// long line is cut.
    #[test]
    fn a_state_file_is_sanitised_and_cut() {
        let dir = fixture("hostile");
        fs::write(dir.join("run/agent.state"), "\x1b]0;pwn\x07\x1b[2J\u{202e}x\n").unwrap();
        fs::write(dir.join("run/net.state"), "n".repeat(500)).unwrap();
        let line = shown(&dir);
        assert!(line.starts_with("agent:^[]0;pwn^G^[[2J\u{fffd}x  net:nnn"), "{line:?}");
        assert!(!line.chars().any(|c| c.is_control() || c == '\u{202e}'));
        assert_eq!(line.chars().count(), LINE_MAX);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_the_program_there_is_the_time() {
        let places = Places { program: PathBuf::from("/nonexistent/os-status"), state: PathBuf::from("/nonexistent") };
        assert_eq!(line(&places).len(), 5);
        // The same through the thread: each question has an answer, and is announced.
        let (tx, there) = mpsc::channel();
        let (ask, told) = reader(places, move || tx.send(()).unwrap());
        for _ in 0..2 {
            ask.send(()).unwrap();
            there.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(told.try_recv().unwrap().len(), 5);
        }
    }

    #[test]
    fn a_written_state_file_is_noticed_without_a_timer() {
        let dir = fixture("watch");
        let state = dir.join("run");
        let (tx, rx) = mpsc::channel();
        assert!(watch(&state, move || {
            let _ = tx.send(());
        }));
        // Nothing happens while nothing is written.
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        fs::write(state.join("agent.state"), "one\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        // Replaced by a rename, as a careful writer does it.
        while rx.try_recv().is_ok() {}
        fs::write(dir.join("new"), "smith\n").unwrap();
        fs::rename(dir.join("new"), state.join("agent.state")).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert!(shown(&dir).starts_with("agent:smith  net:off  bat:n/a  "));
        // A directory that is not there cannot be watched.
        assert!(!watch(&dir.join("nowhere"), || {}));
        let _ = fs::remove_dir_all(&dir);
    }
}
