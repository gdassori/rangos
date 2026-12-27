//! The status fields (D08.2), drawn on the last row of the screen under the box:
//! `agent:<id|off>  net:<...|off>  bat:<87%+|23%-|n/a>  HH:MM`. They are read from the
//! files the system's services write (`/run/os/agent.state`, `/run/os/net.state`) and
//! from the battery's files; nothing is started and nothing is asked of a service. A file
//! that is not there gives `off` (`n/a` for the battery), as the status line of the
//! session does. What a file holds is shown, so it is sanitised and cut short.
use std::fs;
use std::path::{Path, PathBuf};
use view_core::sanitize;

/// A field is never longer than this many characters.
const FIELD_MAX: usize = 32;

/// No more lines than this are taken from one file of a notice.
const NOTICE_MAX: usize = 8;

/// Where the status is read from. `standard` is the running system; tests point it at
/// fixtures.
#[derive(Debug, Clone)]
pub struct Places {
    /// The directory of the state files (`agent.state`, `net.state`).
    pub state: PathBuf,
    /// The directory of the power supplies (`BAT*/capacity`, `BAT*/status`).
    pub power: PathBuf,
}

impl Places {
    pub fn standard() -> Places {
        Places { state: PathBuf::from("/run/os"), power: PathBuf::from("/sys/class/power_supply") }
    }
}

/// The first line of a file, for display: sanitised, at most `FIELD_MAX` characters.
fn field(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let line = sanitize::line(text.lines().next()?.trim());
    (!line.is_empty()).then(|| line.chars().take(FIELD_MAX).collect())
}

fn battery(power: &Path) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(power).ok()?.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with("BAT")).collect();
    names.sort();
    names.iter().find_map(|n| {
        let capacity = field(&power.join(n).join("capacity"))?;
        let charging = field(&power.join(n).join("status")).as_deref() == Some("Charging");
        Some(format!("{capacity}%{}", if charging { '+' } else { '-' }))
    })
}

/// The fields without the clock.
pub fn fields(places: &Places) -> String {
    let agent = field(&places.state.join("agent.state")).unwrap_or_else(|| "off".to_string());
    let net = field(&places.state.join("net.state")).unwrap_or_else(|| "off".to_string());
    let bat = battery(&places.power).unwrap_or_else(|| "n/a".to_string());
    format!("agent:{agent}  net:{net}  bat:{bat}")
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

/// The whole line.
pub fn line(places: &Places) -> String {
    format!("{}  {}", fields(places), clock().0)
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

    fn fixture(name: &str) -> (PathBuf, Places) {
        let dir = std::env::temp_dir().join(format!("launcher-status-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("run")).unwrap();
        fs::create_dir_all(dir.join("power")).unwrap();
        let places = Places { state: dir.join("run"), power: dir.join("power") };
        (dir, places)
    }

    #[test]
    fn the_fields_and_their_defaults() {
        let (dir, places) = fixture("fields");
        assert_eq!(fields(&places), "agent:off  net:off  bat:n/a");
        fs::write(places.state.join("agent.state"), "one\nsecond line\n").unwrap();
        fs::write(places.state.join("net.state"), "wifi home 72%\n").unwrap();
        fs::create_dir_all(places.power.join("BAT1")).unwrap();
        fs::create_dir_all(places.power.join("BAT0")).unwrap();
        fs::create_dir_all(places.power.join("AC")).unwrap();
        fs::write(places.power.join("BAT0/capacity"), "87\n").unwrap();
        fs::write(places.power.join("BAT0/status"), "Charging\n").unwrap();
        fs::write(places.power.join("BAT1/capacity"), "23\n").unwrap();
        assert_eq!(fields(&places), "agent:one  net:wifi home 72%  bat:87%+");
        fs::write(places.power.join("BAT0/status"), "Discharging\n").unwrap();
        assert_eq!(fields(&places), "agent:one  net:wifi home 72%  bat:87%-");
        // An empty file is a missing one.
        fs::write(places.state.join("agent.state"), "\n").unwrap();
        assert!(fields(&places).starts_with("agent:off  "));
        let (clock, left) = clock();
        assert!(clock.len() == 5 && clock.as_bytes()[2] == b':' && (1..=60).contains(&left), "{clock} {left}");
        assert_eq!(line(&places).len(), fields(&places).len() + 7);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_notices_are_the_lines_of_the_files_that_are_there() {
        let (dir, _) = fixture("notices");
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
        let (dir, places) = fixture("hostile");
        fs::write(places.state.join("agent.state"), "\x1b]0;pwn\x07\x1b[2J\u{202e}x\n").unwrap();
        fs::write(places.state.join("net.state"), "n".repeat(500)).unwrap();
        let line = fields(&places);
        assert!(line.starts_with("agent:^[]0;pwn^G^[[2J\u{fffd}x  net:nnn"), "{line:?}");
        assert!(!line.chars().any(|c| c.is_control() || c == '\u{202e}'));
        assert_eq!(line.chars().count(), "agent:^[]0;pwn^G^[[2J\u{fffd}x  net:".len() - 2 + FIELD_MAX + "  bat:n/a".len());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_written_state_file_is_noticed_without_a_timer() {
        let (dir, places) = fixture("watch");
        let (tx, rx) = mpsc::channel();
        assert!(watch(&places.state, move || {
            let _ = tx.send(());
        }));
        // Nothing happens while nothing is written.
        assert!(rx.recv_timeout(Duration::from_millis(200)).is_err());
        fs::write(places.state.join("agent.state"), "one\n").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        // Replaced by a rename, as a careful writer does it.
        while rx.try_recv().is_ok() {}
        fs::write(dir.join("new"), "smith\n").unwrap();
        fs::rename(dir.join("new"), places.state.join("agent.state")).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(5)).is_ok());
        assert_eq!(fields(&places), "agent:smith  net:off  bat:n/a");
        // A directory that is not there cannot be watched.
        assert!(!watch(&dir.join("nowhere"), || {}));
        let _ = fs::remove_dir_all(&dir);
    }
}
