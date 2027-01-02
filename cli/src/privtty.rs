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
//! - let the person type into it by surprise: what is typed in its first second is thrown away;
//! - let it end in the middle of the password, whose rest then goes to the window in front: a
//!   question that ends by itself keeps the console until the person leaves it (`over`).
//!
//! The daemon's end of stdin closes when the client is gone or the daemon is: that is a no. The
//! console is given back by this process, and, when this process has ended without that (`release`),
//! by the daemon and by the service at its start and its stop.
use std::ffi::{c_char, c_int, c_ulong, CStr};
use std::fs::{File, OpenOptions, TryLockError};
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
/// How long a question that is over is still seen by who has typed nothing.
const SEEN: Duration = Duration::from_secs(2);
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
#[derive(Default, Clone, Copy)]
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
const ISIG: u32 = 1;
const ICANON: u32 = 2;
const TCGETS: c_int = 0x5401;
/// Sets it, and drops what was typed until then.
const TCSETSF: c_int = 0x5404;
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

/// Whether no question holds the console. Each has a lock on the device for as long as it lives,
/// also one whose daemon was killed.
pub fn free() -> bool {
    console().map_or(true, |tty| !matches!(tty.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Gives the console back if there is no question any more that does it: can be called at any time.
pub fn release() {
    if let Ok(tty) = console() {
        if tty.try_lock().is_ok() {
            give_back(&tty);
        }
    }
}

/// Switching is allowed again, console 12 is empty, and the person is where they were.
fn give_back(mut tty: &File) {
    let _ = set(tty, VT_UNLOCKSWITCH, 0);
    let _ = tty.write_all(CLEAR);
    if active(tty) == VT {
        let from = std::fs::read_to_string(CAME_FROM).ok().and_then(|s| s.parse().ok()).unwrap_or(1);
        if from != VT {
            let _ = set(tty, VT_ACTIVATE, from.into());
        }
    }
    let _ = std::fs::remove_file(CAME_FROM);
}

/// Whether there is something to read, or the other end is closed, within `limit`.
pub fn ready(from: &impl AsRawFd, limit: Duration) -> bool {
    let mut fd = PollFd { fd: from.as_raw_fd(), events: POLLIN, revents: 0 };
    // SAFETY: one valid entry.
    unsafe { poll(&mut fd, 1, limit.as_millis() as c_int) > 0 }
}

/// What inotify says of a directory: the last `event<n>` that was opened, and whether the watch has
/// ended, as it does with the directory. Each record is a watch, a mask, a cookie, the length of the
/// name, and the name with NULs after it.
fn last_opened(mut said: &[u8]) -> (Option<String>, bool) {
    let (mut last, mut ended) = (None, false);
    while let Some((head, rest)) = said.split_at_checked(16) {
        let word = |at: usize| u32::from_ne_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let Some((name, more)) = rest.split_at_checked(word(12) as usize) else { break };
        ended |= word(4) & IN_IGNORED != 0;
        let name = String::from_utf8_lossy(name).trim_end_matches('\0').to_string();
        if name.strip_prefix("event").is_some_and(|n| n.parse::<u32>().is_ok()) {
            last = Some(name);
        }
        said = more;
    }
    (last, ended)
}

const IN_OPEN: u32 = 0x20;
const IN_IGNORED: u32 = 0x8000;
const INPUTS: &CStr = c"/dev/input";

/// What is opened in `dir` from now on can be read from it.
fn watch(dir: &CStr) -> io::Result<File> {
    extern "C" {
        fn inotify_init1(flags: c_int) -> c_int;
        fn inotify_add_watch(fd: c_int, path: *const c_char, mask: u32) -> c_int;
    }
    // SAFETY: a new descriptor (IN_CLOEXEC), which gets one owner; the path is a C string.
    unsafe {
        let fd = inotify_init1(0o2000000);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let opened = File::from_raw_fd(fd);
        if inotify_add_watch(fd, dir.as_ptr(), IN_OPEN) < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(opened)
    }
}

/// Calls `wake` for what is opened, until the watch ends. That is always an error: there is no
/// other way out.
fn follow(mut opened: File, mut wake: impl FnMut(&str)) -> io::Error {
    let mut said = [0; 4096];
    loop {
        let n = match opened.read(&mut said) {
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return e,
        };
        let (last, ended) = last_opened(&said[..n]);
        if let Some(name) = last {
            wake(&name);
        }
        if ended || n == 0 {
            return io::Error::new(io::ErrorKind::NotFound, "the directory is gone");
        }
    }
}

const SHORTEST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(60);

/// Runs `once` again each time it ends, after a pause that doubles up to `LONGEST`; it is the
/// shortest again after a run that held at least that long. `once` calls what it is given when it
/// has begun to work. `say` is told of a failure, once for as long as it stays the same, and of the
/// end of it. `pause` waits, and says whether to go on.
fn keep(mut once: impl FnMut(&mut dyn FnMut()) -> io::Error, mut say: impl FnMut(&str), mut pause: impl FnMut(Duration) -> bool) {
    let (mut failed, mut wait) = (None, SHORTEST);
    loop {
        let mut since = None;
        let e = once(&mut || {
            since = Some(Instant::now());
            if failed.take().is_some() {
                say("the input devices are watched again");
            }
        });
        if since.is_some_and(|t: Instant| t.elapsed() >= LONGEST) {
            wait = SHORTEST;
        }
        let e = format!("the input devices are not watched, so the first keys after a change of console may be lost: {e}");
        if failed.as_ref() != Some(&e) {
            say(&e);
            failed = Some(e);
        }
        if !pause(wait) {
            return;
        }
        wait = (wait * 2).min(LONGEST);
    }
}

/// For as long as the daemon runs: whoever opens an input device is followed by a uevent of one,
/// which changes nothing (F149). After a change of console sway opens its keyboards and mice again,
/// but its library, wlroots 0.20, takes them only when libinput has something to read: until the
/// next key there is no keyboard, and that key, with those right behind it, reaches no window. A
/// uevent of the subsystem is something to read too, and libinput listens for them before it opens
/// the first device. The directory is not there on a machine without an input device, and goes with
/// the last one: then it is tried again (`keep`). Questions and answers do not depend on this.
pub fn wake_inputs(say: impl FnMut(&str)) {
    let once = |works: &mut dyn FnMut()| match watch(INPUTS) {
        Ok(opened) => {
            works();
            // A device that is gone again by now needs nothing.
            follow(opened, |name| drop(std::fs::write(format!("/sys/class/input/{name}/device/uevent"), "change")))
        }
        Err(e) => e,
    };
    keep(once, say, |wait| {
        std::thread::sleep(wait);
        true
    });
}

struct Release(File);
impl Drop for Release {
    fn drop(&mut self) {
        give_back(&self.0);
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
pub(crate) fn wipe(secret: &mut Vec<u8>) {
    secret.resize(secret.capacity(), 0);
    for b in secret.iter_mut() {
        // SAFETY: a valid, aligned byte; volatile, so that the write is not left out.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
    secret.clear();
}

/// The terminal of a program that asks for a secret: it shows nothing of what is typed until this is
/// dropped. Then it is as it was, and what was typed and not read by then is gone.
pub(crate) struct Unseen {
    tty: File,
    was: Termios,
    quiet: Termios,
}

impl Unseen {
    /// `None`: this is no terminal.
    pub(crate) fn new(tty: File) -> Option<Unseen> {
        const ICRNL: u32 = 0o400;
        const ECHO_ECHONL: u32 = 0o110;
        let mut was = Termios::default();
        // SAFETY: TCGETS writes the kernel's termios.
        if unsafe { ioctl(tty.as_raw_fd(), TCGETS, &mut was as *mut Termios) } < 0 {
            return None;
        }
        let quiet = Termios { iflag: was.iflag | ICRNL, lflag: (was.lflag | ISIG | ICANON) & !ECHO_ECHONL, ..was };
        let unseen = Unseen { tty, was, quiet };
        unseen.set(&quiet).then_some(unseen)
    }

    /// Also drops what was typed and not read.
    fn set(&self, to: &Termios) -> bool {
        // SAFETY: TCSETSF reads the kernel's termios.
        unsafe { ioctl(self.tty.as_raw_fd(), TCSETSF, to as *const Termios) == 0 }
    }

    /// Asks `question` on stderr and reads a line, without its end. `None`: an empty one, Ctrl-C, the
    /// end of the terminal, or `stopped`. What was typed before the question is no answer to it.
    pub(crate) fn line(&self, question: &str, stopped: impl Fn() -> bool) -> Option<Vec<u8>> {
        // Here Ctrl-C is a key that ends the line: as a signal it would end the programs around this
        // one too, or, where they ignore it, do nothing.
        const VEOL: usize = 11;
        const CTRL_C: u8 = 3;
        let mut asking = Termios { lflag: self.quiet.lflag & !ISIG, ..self.quiet };
        asking.cc[VEOL] = CTRL_C;
        self.set(&asking);
        let _ = io::stderr().write_all(question.as_bytes());
        let mut line = Vec::with_capacity(512);
        loop {
            // A signal ends the wait early.
            while !stopped() && !ready(&self.tty, Duration::from_millis(200)) {}
            let mut key = [0];
            if stopped() || !(&self.tty).read(&mut key).is_ok_and(|n| n == 1) {
                key[0] = CTRL_C;
            }
            match key[0] {
                b'\n' => break,
                CTRL_C => {
                    wipe(&mut line);
                    break;
                }
                // Of a longer one the rest is left out: no network has such a password.
                key if line.len() < line.capacity() => line.push(key),
                _ => {}
            }
        }
        self.set(&self.quiet);
        let _ = io::stderr().write_all(b"\n");
        (!line.is_empty()).then_some(line)
    }
}

impl Drop for Unseen {
    fn drop(&mut self) {
        self.set(&self.was);
    }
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
    /// Whether any key came, also in the first second.
    typed: bool,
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
                let key = pressed(self.tty).ok_or("refused: the console cannot be read")?;
                self.typed = true;
                if let Some(key) = key {
                    return Ok(key);
                }
            }
        }
    }
}

/// Reads one key of the console. `Some(None)` for one that has no meaning here: an arrow, a function
/// key, or a key with Alt. Each is more than one byte, and the first is the one of Escape; it was
/// taken for the no of the person, whose password then went to the window in front (F168). The
/// kernel writes all of them at once, so what comes later is another key. `None`: no console.
fn pressed(tty: &File) -> Option<Option<u8>> {
    const ESC: u8 = 0x1b;
    let byte = || {
        let (mut from, mut b) = (tty, [0u8]);
        (from.read(&mut b).ok()? == 1).then_some(b[0])
    };
    let more = || ready(tty, Duration::from_millis(50));
    let first = byte()?;
    if first != ESC || !more() {
        return Some(Some(first));
    }
    match byte()? {
        // Escape twice, quickly.
        ESC => return Some(Some(ESC)),
        // ESC [ 3 ~, ESC O P, and ESC [ [ A of the function keys: up to the letter or the ~ at the end.
        b'[' | b'O' => {
            let mut start = true;
            while more() {
                let b = byte()?;
                if matches!(b, b'@'..=b'~') && !(start && b == b'[') {
                    break;
                }
                start = false;
            }
        }
        _ => {}
    }
    Some(None)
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

/// The question is over, and it was not the person who ended it. They may be in the middle of the
/// password: its rest would go to the window in front, which can be one of the program that asked
/// (F161). So the console stays until Escape, or until there was no key for five times as long as
/// a question stands. No program can type here, so none can make that longer. Who has typed nothing
/// sees for a moment that it is over, and is back: a key in that moment counts as well.
fn over(mut tty: &File, why: &str, typed: bool, seconds: u64) {
    let why = match why {
        "timeout" => format!("no answer in {seconds} s"),
        "gone" => "who asked is gone, or the service was stopped".into(),
        why => why.trim_start_matches("refused: ").into(),
    };
    let text = format!("The question is over: {why}.\nNothing was done. If it is still wanted, it has to be asked for again.\n\nWhat you type now goes nowhere: this console stays, so that nothing of a password\nreaches the window you came from.\n\nEscape: back to where you were.\n");
    let _ = tty.write_all(&[CLEAR, clean(&text).replace('\n', "\r\n").as_bytes()].concat());
    let mut end = Instant::now() + if typed { Duration::from_secs(5 * seconds) } else { SEEN };
    let mut keys = Vec::with_capacity(64);
    while Instant::now() < end {
        if !ready(tty, Duration::from_millis(200)) {
            continue;
        }
        keys.resize(64, 0);
        // The key of an arrow begins with the byte of Escape; only Escape ends with it.
        let back = tty.read(&mut keys).map_or(true, |n| n == 0 || keys[..n].ends_with(b"\x1b"));
        wipe(&mut keys);
        if back {
            return;
        }
        end = Instant::now() + Duration::from_secs(5 * seconds);
    }
}

/// The question from its first line to the answer: `once`, `always`, `denied`, `never`, or `Err`
/// with the reason there is none (`timeout`, `gone`, `refused: ...`). When `pass` is not empty,
/// `passphrase` follows the yes, and what was typed is a second line. An `Err` after the question
/// was shown is on its way to the daemon before the console is given back.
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
    // The daemon has seen that no question holds it; whoever gives it back now is done in a moment.
    tty.lock().map_err(|e| refused(&format!("{CONSOLE}: {e}")))?;
    let from = active(&tty);
    std::fs::write(CAME_FROM, from.to_string()).map_err(|e| refused(&format!("{CAME_FROM}: {e}")))?;
    let _release = Release(tty.try_clone().map_err(|e| refused(&e.to_string()))?);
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
    // SAFETY: TCGETS and TCSETSF take the kernel's termios, TIOCGWINSZ writes four u16.
    let bad = unsafe {
        let got = ioctl(tty.as_raw_fd(), TCGETS, &mut t as *mut Termios);
        (t.iflag, t.lflag) = (0, 0); // no echo, no lines, no signals: each key as it is
        (t.cc[5], t.cc[6]) = (0, 1); // VTIME, VMIN
        got < 0 || ioctl(tty.as_raw_fd(), TCSETSF, &t as *const Termios) < 0 || ioctl(tty.as_raw_fd(), TIOCGWINSZ, size.as_mut_ptr()) < 0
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
    tty.write_all(shown.join("\r\n").as_bytes()).map_err(|e| refused(&e.to_string()))?;

    let mut keys = Keys { tty: &tty, end: Instant::now() + Duration::from_secs(1), ahead, typed: false };
    let answer = answer(account, seconds, words, can_always, pass, &mut keys);
    if let Err(why) = &answer {
        tell(why);
        over(&tty, why, keys.typed, seconds);
    }
    answer
}

/// What the person answers to the question that is on the console.
fn answer(account: &str, seconds: u64, words: &str, can_always: bool, pass: &str, keys: &mut Keys) -> Result<String, String> {
    let refused = |e: &str| format!("refused: {e}");
    let mut tty = keys.tty;
    let mut say = |s: &str| tty.write_all(clean(s).replace('\n', "\r\n").as_bytes()).map_err(|e| refused(&e.to_string()));
    let start = Instant::now();
    // What was typed without having read it does not count.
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
        if !line(keys, &mut password, false)? {
            return Ok("denied".into());
        }
        if right(account, &mut password).map_err(|e| refused(&format!("{CHECK}: {e}")))? {
            if pass.is_empty() {
                return Ok(answer.into());
            }
            keys.end = Instant::now() + Duration::from_secs(WRITING);
            let typed = passphrase(pass, words, keys).map_err(|why| if why == "timeout" { format!("the passphrase was not typed in {WRITING} s") } else { why })?;
            return Ok(typed.map_or("denied".into(), |typed| format!("{answer}\n{typed}")));
        }
        say("\nThat is not the password.")?;
    }
    Err(refused("three wrong passwords"))
}

/// Reads the question from stdin: the account, the seconds, the three words, `yes` when it can be
/// answered for always, the text, and nothing, a passphrase or `READ`. The answer is a message on
/// stdout, of one line or two.
pub fn run(err: &mut dyn Write) -> u8 {
    let Ok(parts) = crate::privd::receive(&mut io::stdin().lock()) else { return 2 };
    let [account, seconds, words, always, text, pass] = parts.as_slice() else {
        let _ = writeln!(err, "{NAME}: it is started by {}", crate::privd::NAME);
        return 2;
    };
    match question(account, seconds.parse().unwrap_or(0), words, text, always == "yes", pass) {
        Ok(answer) | Err(answer) => tell(&answer),
    }
    0
}

/// The daemon reads one answer; a second one, of a question that `over` had, it does not hear.
fn tell(answer: &str) {
    let _ = crate::privd::send(&mut io::stdout(), &[answer]).and_then(|()| io::stdout().flush());
}

/// The two ends of a new terminal: the keyboard and the screen of the person, and that of the program.
#[cfg(test)]
pub(crate) fn terminal() -> (File, File) {
    const TIOCSPTLCK: i32 = 0x4004_5431;
    const TIOCGPTPEER: i32 = 0x5441;
    let person = File::options().read(true).write(true).open("/dev/ptmx").unwrap();
    // SAFETY: the first request reads one int, the second gives a new descriptor, which is ours.
    let program = unsafe {
        assert_eq!(ioctl(person.as_raw_fd(), TIOCSPTLCK, &0i32), 0);
        let fd = ioctl(person.as_raw_fd(), TIOCGPTPEER, 0o402); // O_RDWR | O_NOCTTY
        assert!(fd >= 0);
        File::from_raw_fd(fd)
    };
    (person, program)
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
        assert_eq!(last_opened(&all), (Some("event12".into()), false));
        assert_eq!(last_opened(&all[..40]), (Some("event1".into()), false));
        assert_eq!(last_opened(&[event("", 0), event("mouse0", 16), event("event../..", 16)].concat()), (None, false));
    }

    #[test]
    fn the_watch_of_the_inputs_ends_with_their_directory() {
        let dir = std::env::temp_dir().join(format!("privtty-inputs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = std::ffi::CString::new(dir.to_str().unwrap()).unwrap();
        assert_eq!(watch(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
        std::fs::create_dir(&dir).unwrap();
        let opened = watch(&path).unwrap();
        File::create(dir.join("event7")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let mut woken = Vec::new();
        assert_eq!(follow(opened, |name| woken.push(name.to_string())).kind(), io::ErrorKind::NotFound);
        assert_eq!(woken, ["event7"]);
    }

    #[test]
    fn a_watch_that_fails_is_told_once_and_tried_again() {
        let (mut said, mut waits, mut run) = (Vec::new(), Vec::new(), 0);
        keep(
            |works| {
                run += 1;
                if run == 9 {
                    works();
                }
                io::Error::other(if run < 9 { "no directory" } else { "it is gone" })
            },
            |what| said.push(what.rsplit(": ").next().unwrap().to_string()),
            |wait| {
                waits.push(wait.as_secs());
                waits.len() < 10
            },
        );
        assert_eq!(said, ["no directory", "the input devices are watched again", "it is gone"]);
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60, 60]);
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
    fn an_arrow_is_not_the_escape_it_begins_with_and_nothing_of_it_is_a_key() {
        let (mut person, console) = std::os::unix::net::UnixStream::pair().unwrap();
        let console = File::from(std::os::fd::OwnedFd::from(console));
        let mut read = |keys: &[u8]| {
            person.write_all(keys).unwrap();
            let mut got = Vec::new();
            while ready(&console, Duration::ZERO) {
                got.push(pressed(&console).unwrap());
            }
            got
        };
        let word = [Some(b'w'), None, Some(b'd'), Some(b'\r')];
        // Up, Delete, F1 of the console, F1 of others, F12, Shift and an arrow, Alt+x.
        for key in ["\x1b[A", "\x1b[3~", "\x1b[[A", "\x1bOP", "\x1b[24~", "\x1b[1;2C", "\x1bx"] {
            assert_eq!(read(format!("w{key}d\r").as_bytes()), word, "{key:?}");
        }
        assert_eq!(read(b"w\x1b"), [Some(b'w'), Some(0x1b)]);
        assert_eq!(read(b"\x1b\x1b"), [Some(0x1b)]);
        // A key after an Escape is one of its own.
        assert_eq!((read(b"\x1b"), read(b"a")), (vec![Some(0x1b)], vec![Some(b'a')]));
        drop(person);
        assert_eq!(pressed(&console), None);
    }

    #[test]
    fn a_question_that_is_over_stays_for_who_has_typed_until_escape() {
        let run = |typed: bool, keys: &[&[u8]]| {
            let (mut person, console) = std::os::unix::net::UnixStream::pair().unwrap();
            let console = File::from(std::os::fd::OwnedFd::from(console));
            let start = Instant::now();
            let over = std::thread::spawn(move || over(&console, "gone", typed, 1));
            for key in keys {
                std::thread::sleep(Duration::from_millis(500));
                assert!(!over.is_finished());
                person.write_all(key).unwrap();
            }
            over.join().unwrap();
            start.elapsed().as_secs_f32()
        };
        // Neither a word with its Enter nor an arrow is a way out; Escape is, also behind other keys.
        assert!((1.5..5.0).contains(&run(true, &[b"word\r", b"\x1b[A", b"x\x1b"])));
        // No key any more: five times the time of a question, from the last one on.
        assert!((5.4..9.0).contains(&run(false, &[b"w"])));
        // Nothing typed at all.
        assert!((2.0..5.0).contains(&run(false, &[])));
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
