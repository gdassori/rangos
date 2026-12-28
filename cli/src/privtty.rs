//! `os-priv-prompt` (T06.2, D06.8): asks the person at the machine one question, on console 12.
//! The daemon (`privd`) starts one for each question and gives it the text; it answers with one
//! word on its stdout. It alone has that console, and it alone ever has the password.
//!
//! What a program of the account could do to the question, and what is done about it:
//! - switch the console away in the middle of the password (whoever has the first console as its
//!   terminal may): switching is locked for everybody as long as the question stands;
//! - show a picture of its own while this console has the keyboard (the account may open the
//!   graphics card): this process is the master of every card, or there is no question;
//! - make the console smaller, so that a part is cut off: any change of its size is a no;
//! - send the console something to act on: `clean` lets printable ASCII through, nothing else;
//! - let the person type into it by surprise: what is typed in its first second is thrown away.
//!
//! The daemon's end of stdin closes when the client is gone or the daemon is: that is a no. The
//! console is given back (`release`) by this process, by the daemon when this process has ended,
//! however it did, and by the service at its start and its stop.
use std::ffi::{c_char, c_int, c_ulong};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const NAME: &str = "os-priv-prompt";
const VT: u16 = 12;
const CONSOLE: &str = "/dev/tty12";
/// The console the person came from, while the question stands.
const CAME_FROM: &str = "/run/os/priv.vt";
/// linux-pam's own check of the password of an account: the name and `nonull` as arguments, the
/// password and a NUL on stdin, the answer is the exit status. (A static program cannot load PAM.)
const CHECK: &str = "/usr/sbin/unix_chkpwd";
/// Resets the console and empties it, with what was scrolled off.
const CLEAR: &[u8] = b"\x1bc\x1b[3J";
const TRIES: u32 = 3;
/// In place of a passphrase to show: one is to be typed. (No passphrase that is made is so short.)
pub const READ: &str = "?";
/// The seconds there are to write a passphrase down and type it.
pub const WRITING: u64 = 600;
/// The smallest console there is a question on, columns and rows.
const LEAST: (usize, usize) = (80, 24);

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
/// The kernel's `struct termios`, which its ioctls take.
#[repr(C)]
#[derive(Default)]
struct Termios {
    iflag: u32,
    oflag: u32,
    cflag: u32,
    lflag: u32,
    line: u8,
    cc: [u8; 19],
}
extern "C" {
    fn ioctl(fd: c_int, request: c_int, ...) -> c_int;
    fn poll(fds: *mut PollFd, n: c_ulong, timeout: c_int) -> c_int;
    fn setsid() -> c_int;
    fn signal(sig: c_int, handler: usize) -> usize;
}
const O_NOCTTY: i32 = 0o400;
const SIGWINCH: c_int = 28;
const POLLIN: i16 = 1;
const TCGETS: c_int = 0x5401;
const TCSETS: c_int = 0x5402;
const TIOCGWINSZ: c_int = 0x5413;
const VT_GETSTATE: c_int = 0x5603;
const VT_ACTIVATE: c_int = 0x5606;
const VT_LOCKSWITCH: c_int = 0x560B;
const VT_UNLOCKSWITCH: c_int = 0x560C;
const KDSETMODE: c_int = 0x4B3A;
const DRM_SET_MASTER: c_int = 0x641E;

static RESIZED: AtomicBool = AtomicBool::new(false);
extern "C" fn on_resize(_: c_int) {
    RESIZED.store(true, Ordering::SeqCst);
}

/// An ioctl whose argument is a number.
fn set(f: &File, request: c_int, value: c_int) -> io::Result<()> {
    // SAFETY: only used with requests that take no pointer.
    if unsafe { ioctl(f.as_raw_fd(), request, value as c_ulong) } < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Opens console 12 without making it the terminal of this process.
pub fn console() -> io::Result<File> {
    OpenOptions::new().read(true).write(true).custom_flags(O_NOCTTY).open(CONSOLE)
}

/// The console that is on the screen.
fn active(tty: &File) -> u16 {
    let mut state = [0u16; 3];
    // SAFETY: VT_GETSTATE writes the three u16 of `struct vt_stat`.
    unsafe { ioctl(tty.as_raw_fd(), VT_GETSTATE, state.as_mut_ptr()) };
    state[0]
}

/// Whether console `n` is on the screen within `limit`.
fn switched(tty: &File, n: u16, limit: Duration) -> bool {
    let end = Instant::now() + limit;
    let _ = set(tty, VT_ACTIVATE, n.into());
    while active(tty) != n {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Gives the console back: switching is allowed again, console 12 is empty, and the person is
/// where they were. Can be called at any time, by any of the three.
pub fn release() {
    let Ok(mut tty) = console() else { return };
    let _ = set(&tty, VT_UNLOCKSWITCH, 0);
    let _ = tty.write_all(CLEAR);
    if active(&tty) == VT {
        let from = std::fs::read_to_string(CAME_FROM).ok().and_then(|s| s.parse().ok()).unwrap_or(1);
        if from != VT {
            let _ = set(&tty, VT_ACTIVATE, from.into());
        }
    }
    let _ = std::fs::remove_file(CAME_FROM);
}

/// The last `event<n>` in what inotify says of a directory: each is a watch, a mask, a cookie, the
/// length of the name, and the name with NULs after it.
fn last_opened(mut said: &[u8]) -> Option<String> {
    let mut last = None;
    while let Some((head, rest)) = said.split_at_checked(16) {
        let len = u32::from_ne_bytes([head[12], head[13], head[14], head[15]]) as usize;
        let Some((name, more)) = rest.split_at_checked(len) else { break };
        let name = String::from_utf8_lossy(name).trim_end_matches('\0').to_string();
        if name.strip_prefix("event").is_some_and(|n| n.parse::<u32>().is_ok()) {
            last = Some(name);
        }
        said = more;
    }
    last
}

/// For as long as the daemon runs: whoever opens an input device is followed by a uevent of one,
/// which changes nothing (F149). After a change of console sway opens its keyboards and mice again,
/// but its library, wlroots 0.20, takes them only when libinput has something to read: until the
/// next key there is no keyboard, and that key, with those right behind it, reaches no window. A
/// uevent of the subsystem is something to read too, and libinput listens for them before it opens
/// the first device.
pub fn wake_inputs() -> io::Result<()> {
    extern "C" {
        fn inotify_init1(flags: c_int) -> c_int;
        fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    }
    const IN_OPEN: u32 = 0x20;
    // SAFETY: a new descriptor (IN_CLOEXEC), which gets one owner; the path is a C string.
    let mut opened = unsafe {
        let fd = inotify_init1(0o2000000);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let opened = File::from_raw_fd(fd);
        if inotify_add_watch(fd, c"/dev/input".as_ptr(), IN_OPEN) < 0 {
            return Err(io::Error::last_os_error());
        }
        opened
    };
    let mut said = [0; 4096];
    loop {
        let n = opened.read(&mut said)?;
        if let Some(name) = last_opened(&said[..n]) {
            let _ = std::fs::write(format!("/sys/class/input/{name}/device/uevent"), "change");
        }
    }
}

struct Release;
impl Drop for Release {
    fn drop(&mut self) {
        release();
    }
}

/// Every graphics card, with this process as the only one that may change the picture, or see it:
/// the console is empty before it lets go of them.
struct Cards(Vec<File>, File);
impl Drop for Cards {
    fn drop(&mut self) {
        let _ = self.1.write_all(CLEAR);
    }
}

fn cards(tty: File) -> Result<Cards, String> {
    let mut held = Cards(Vec::new(), tty);
    for entry in std::fs::read_dir("/dev/dri").into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("card") {
            continue;
        }
        let card = OpenOptions::new().read(true).write(true).open(entry.path()).map_err(|e| format!("{name}: {e}"))?;
        // A compositor lets go of it a moment after the switch.
        let end = Instant::now() + Duration::from_secs(3);
        while let Err(e) = set(&card, DRM_SET_MASTER, 0) {
            if Instant::now() > end {
                return Err(format!("another program holds the screen and could draw over the question ({name}: {e})"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        held.0.push(card);
    }
    Ok(held)
}

/// What may reach the console: printable ASCII and the end of a line. The daemon has written
/// everything else out already (`privd::quote`); this is the last place it could get through.
fn clean(text: &str) -> String {
    text.chars().map(|c| if matches!(c, ' '..='~' | '\n') { c } else { '?' }).collect()
}

/// The lines of `text` as they stand on a console of `cols` columns: a longer one goes on below
/// itself, moved in, so that no part of it looks like a line of its own.
fn wrap(text: &str, cols: usize) -> Vec<String> {
    let mut rows = Vec::new();
    for line in clean(text).split('\n') {
        let (first, mut rest) = line.split_at(line.len().min(cols - 1));
        rows.push(first.to_string());
        while !rest.is_empty() {
            let (part, more) = rest.split_at(rest.len().min(cols - 7));
            rows.push(format!("    > {part}"));
            rest = more;
        }
    }
    rows
}

/// Overwrites a password.
fn wipe(secret: &mut Vec<u8>) {
    secret.resize(secret.capacity(), 0);
    for b in secret.iter_mut() {
        // SAFETY: a valid, aligned byte; volatile, so that the write is not left out.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
    secret.clear();
}

fn right(account: &str, password: &mut Vec<u8>) -> io::Result<bool> {
    password.push(0);
    let mut child = Command::new(CHECK).args([account, "nonull"]).env_clear().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let written = child.stdin.take().map(|mut to| to.write_all(password));
    wipe(password);
    written.transpose()?;
    Ok(child.wait()?.success())
}

/// The one thing that is waited for: a key, or a reason to stop.
struct Keys<'a> {
    tty: &'a File,
    end: Instant,
    /// The clock that goes on while the machine sleeps, less the one that does not.
    ahead: f64,
}

fn clocks() -> f64 {
    let up = std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split(' ').next()?.parse().ok()).unwrap_or(f64::MAX);
    // Any fixed point does: only the change of the difference counts.
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    up - START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

impl Keys<'_> {
    fn next(&mut self) -> Result<u8, String> {
        loop {
            let mut fds = [PollFd { fd: self.tty.as_raw_fd(), events: POLLIN, revents: 0 }, PollFd { fd: 0, events: POLLIN, revents: 0 }];
            // SAFETY: two valid entries. A signal ends it early, which is looked at below.
            let n = unsafe { poll(fds.as_mut_ptr(), 2, 200) };
            if fds[1].revents != 0 && n > 0 {
                return Err("gone".into());
            }
            if RESIZED.load(Ordering::SeqCst) {
                return Err("refused: the size of the console was changed".into());
            }
            if (clocks() - self.ahead).abs() > 2.0 {
                return Err("refused: the machine was asleep".into());
            }
            if Instant::now() > self.end {
                return Err("timeout".into());
            }
            if n > 0 && fds[0].revents != 0 {
                let mut key = [0u8];
                let mut tty = self.tty;
                return match tty.read(&mut key) {
                    Ok(1) => Ok(key[0]),
                    _ => Err("refused: the console cannot be read".into()),
                };
            }
        }
    }
}

/// Reads a line into `typed`; `false` if it ended with a no. With `shown` it is seen on the console.
fn line(keys: &mut Keys, typed: &mut Vec<u8>, shown: bool) -> Result<bool, String> {
    let mut tty = keys.tty;
    let mut show = |s: &[u8]| {
        if shown {
            let _ = tty.write_all(s);
        }
    };
    loop {
        let key = keys.next().inspect_err(|_| wipe(typed))?;
        match key {
            b'\r' | b'\n' => return Ok(true),
            0x1b | 3 => {
                wipe(typed);
                return Ok(false);
            }
            8 | 127 => {
                if !typed.is_empty() {
                    show(b"\x08 \x08");
                }
                while typed.pop().is_some_and(|b| b & 0xC0 == 0x80) {}
            }
            21 => {
                show(&b"\x08 \x08".repeat(typed.len()));
                wipe(typed);
            }
            _ if typed.len() < 510 && (!shown || matches!(key, b' '..=b'~')) => {
                typed.push(key);
                show(&[key]);
            }
            _ => {}
        }
    }
}

/// After the yes: shows the passphrase that was made until it was typed back, unseen on the
/// console, so that it stands on paper; or reads one. `None`: the person has changed their mind.
fn passphrase(made: &str, words: &str, keys: &mut Keys) -> Result<Option<String>, String> {
    let mut tty = keys.tty;
    let mut page = |s: &str| tty.write_all(&[CLEAR, clean(&format!("The words of this machine: {words}\n\n{s}")).replace('\n', "\r\n").as_bytes()].concat()).map_err(|e| format!("refused: {e}"));
    let mut typed = Vec::with_capacity(512);
    let mut wrong = "";
    loop {
        if made != READ {
            page(&format!("{wrong}Write this passphrase down on paper. It opens the copy of the key; the copy is\nworth nothing without it, and it is not shown again.\n\n    {made}\n\nEnter: it goes away, and you type it from the paper.   Escape: no, leave it all."))?;
            if !line(keys, &mut typed, false)? {
                return Ok(None);
            }
            wipe(&mut typed);
        }
        page("The passphrase of the copy, as it stands on the paper (Escape: no, leave it all):\n\n    ")?;
        if !line(keys, &mut typed, true)? {
            return Ok(None);
        }
        if made == READ || typed == made.as_bytes() {
            return Ok(Some(String::from_utf8_lossy(&typed).into_owned()));
        }
        wipe(&mut typed);
        wrong = "That was not it. Here it is again.\n\n";
    }
}

/// The question from its first line to the answer: `once`, `always`, `denied`, `never`, or `Err`
/// with the reason there is none (`timeout`, `gone`, `refused: ...`). When `pass` is not empty,
/// `passphrase` follows the yes, and what was typed is a second line.
fn question(account: &str, seconds: u64, words: &str, text: &str, can_always: bool, pass: &str) -> Result<String, String> {
    let refused = |e: &str| format!("refused: {e}");
    let ahead = clocks();
    // SAFETY: a process the daemon has just started leads no session: it gets one of its own, and
    // the console it opens becomes its terminal, so that the kernel tells it of a new size. The
    // handler stores into an atomic.
    unsafe {
        setsid();
        signal(SIGWINCH, on_resize as extern "C" fn(c_int) as usize);
    }
    let mut tty = OpenOptions::new().read(true).write(true).open(CONSOLE).map_err(|e| refused(&format!("{CONSOLE}: {e}")))?;
    let from = active(&tty);
    std::fs::write(CAME_FROM, from.to_string()).map_err(|e| refused(&format!("{CAME_FROM}: {e}")))?;
    let _release = Release;
    if !switched(&tty, VT, Duration::from_secs(5)) || set(&tty, VT_LOCKSWITCH, 0).is_err() || active(&tty) != VT {
        return Err(refused("the screen could not be switched to console 12"));
    }
    let _cards = tty.try_clone().map_err(|e| e.to_string()).and_then(cards).map_err(|e| refused(&e))?;
    // To graphics and back: the kernel draws the console again, over what a card still shows.
    for mode in [1, 0] {
        set(&tty, KDSETMODE, mode).map_err(|e| refused(&format!("{CONSOLE}: {e}")))?;
    }
    let mut t = Termios::default();
    let mut size = [0u16; 4];
    // SAFETY: TCGETS and TCSETS take the kernel's termios, TIOCGWINSZ writes four u16.
    let bad = unsafe {
        let got = ioctl(tty.as_raw_fd(), TCGETS, &mut t as *mut Termios);
        (t.iflag, t.lflag) = (0, 0); // no echo, no lines, no signals: each key as it is
        (t.cc[5], t.cc[6]) = (0, 1); // VTIME, VMIN
        got < 0 || ioctl(tty.as_raw_fd(), TCSETS, &t as *const Termios) < 0 || ioctl(tty.as_raw_fd(), TIOCGWINSZ, size.as_mut_ptr()) < 0
    };
    let (rows, cols) = (usize::from(size[0]), usize::from(size[1]));
    if bad || cols < LEAST.0 || rows < LEAST.1 {
        return Err(refused("console 12 is too small, or none"));
    }
    let shown = wrap(&format!("The words of this machine: {words}\nA question without them is not from this system: type no password there.\n\n{text}\n"), cols);
    // Below it, the lines about the password.
    if shown.len() + 2 * TRIES as usize > rows {
        return Err(refused("the request is too long to be shown as a whole on this console"));
    }
    let console = tty.try_clone().map_err(|e| refused(&e.to_string()))?;
    let mut say = |s: &str| tty.write_all(clean(s).replace('\n', "\r\n").as_bytes()).map_err(|e| refused(&e.to_string()));
    say(&shown.join("\n"))?;

    let start = Instant::now();
    let mut keys = Keys { tty: &console, end: start + Duration::from_secs(1), ahead };
    // What was typed before, or without having read it, does not count.
    let early = loop {
        if let Err(why) = keys.next() {
            break why;
        }
    };
    if early != "timeout" {
        return Err(early);
    }
    keys.end = start + Duration::from_secs(seconds);
    let answer = loop {
        match keys.next()? {
            b'a' => break "once",
            b'A' if can_always => break "always",
            b'd' | 0x1b | 3 => return Ok("denied".into()),
            b'D' => return Ok("never".into()),
            _ => {}
        }
    };
    let mut password = Vec::with_capacity(512);
    for _ in 0..TRIES {
        say(&format!("\n{}. Password of {account} (not shown; Escape: no): ", if answer == "once" { "Once" } else { "Always" }))?;
        if !line(&mut keys, &mut password, false)? {
            return Ok("denied".into());
        }
        if right(account, &mut password).map_err(|e| refused(&format!("{CHECK}: {e}")))? {
            if pass.is_empty() {
                return Ok(answer.into());
            }
            keys.end = Instant::now() + Duration::from_secs(WRITING);
            let typed = passphrase(pass, words, &mut keys).map_err(|why| if why == "timeout" { format!("the passphrase was not typed in {WRITING} s") } else { why })?;
            return Ok(typed.map_or("denied".into(), |typed| format!("{answer}\n{typed}")));
        }
        say("\nThat is not the password.")?;
    }
    Err(refused("three wrong passwords"))
}

/// Reads the question from stdin: the account, the seconds, the three words, `yes` when it can be
/// answered for always, the text, and nothing, a passphrase or `READ`. The answer is one line on
/// stdout, or two.
pub fn run(err: &mut dyn Write) -> u8 {
    let Ok(parts) = crate::privd::receive(&mut io::stdin().lock()) else { return 2 };
    let [account, seconds, words, always, text, pass] = parts.as_slice() else {
        let _ = writeln!(err, "{NAME}: it is started by {}", crate::privd::NAME);
        return 2;
    };
    match question(account, seconds.parse().unwrap_or(0), words, text, always == "yes", pass) {
        Ok(answer) => println!("{answer}"),
        Err(why) => println!("{why}"),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_but_printable_ascii_reaches_the_console() {
        let all: String = (0..=0x2fff).chain([0x1F600, 0xE0001]).filter_map(char::from_u32).collect();
        assert!(clean(&all).bytes().all(|b| (b' '..=b'~').contains(&b) || b == b'\n'));
        assert_eq!(clean("a\x1b[2Jb\u{202e}c\u{9b}d\r\te"), "a?[2Jb?c?d??e");
    }

    #[test]
    fn of_what_is_opened_only_an_input_device_counts() {
        let event = |name: &str, room: usize| {
            let mut e = [1u32, 0x20, 0, room as u32].map(u32::to_ne_bytes).concat();
            e.extend(name.bytes().chain(std::iter::repeat(0)).take(room));
            e
        };
        let all = [event("event1", 16), event("", 0), event("event12", 16), event("mice", 16), event("eventful", 16)].concat();
        assert_eq!(last_opened(&all).as_deref(), Some("event12"));
        assert_eq!(last_opened(&all[..40]).as_deref(), Some("event1"));
        assert_eq!(last_opened(&[event("", 0), event("mouse0", 16), event("event../..", 16)].concat()), None);
    }

    #[test]
    fn a_long_line_goes_on_below_itself_and_nothing_of_it_is_lost() {
        let long: String = ('a'..='z').cycle().take(1000).collect();
        let rows = wrap(&format!("x\n{long}\ny"), 80);
        assert!(rows.iter().all(|r| r.len() < 80));
        assert_eq!((rows[0].as_str(), rows.last().unwrap().as_str()), ("x", "y"));
        let whole: String = rows[1..rows.len() - 1].iter().map(|r| r.strip_prefix("    > ").unwrap_or(r)).collect();
        assert_eq!(whole, long);
        assert!(rows[2..rows.len() - 1].iter().all(|r| r.starts_with("    > ")));
    }

    #[test]
    fn a_wiped_password_leaves_nothing_in_its_memory() {
        let mut p = Vec::with_capacity(64);
        p.extend_from_slice(b"correct horse");
        let at = p.as_ptr();
        wipe(&mut p);
        assert!(p.is_empty() && p.capacity() == 64);
        // SAFETY: the vector still owns its 64 initialised bytes.
        assert!(unsafe { std::slice::from_raw_parts(at, 64) }.iter().all(|b| *b == 0));
    }
}
