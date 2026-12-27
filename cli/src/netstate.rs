//! `os-netstate` (T08.2, D08.2): writes `/run/os/net.state`, one line that says how this
//! machine is connected, for the status line. It is this binary under a second name (the
//! link in `/usr/libexec/os`), a service that sleeps in the kernel until something changes.
//!
//! The line, whose last word says how to read it:
//!   off           no network
//!   eth0 up       that interface has a link and an address
//!   <SSID> 72%    Wi-Fi: the network and its strength, both as NetworkManager has them
//!   portal        connected, and NetworkManager says a captive portal is in the way
//!
//! Two sources, one loop:
//! - the kernel (a netlink socket): the links and the addresses. It alone decides between
//!   `off` and connected, on every variant: NetworkManager goes on saying "connected" for
//!   six seconds after a cable is pulled, and says nothing while it restarts;
//! - NetworkManager, where it is installed: what it signals on D-Bus, read as events through
//!   `dbus-monitor` (`nmcli monitor` has no event for the strength of the signal). An event
//!   only leads to a question to `nmcli`; its content is not used. The bus outlives a restart
//!   of NetworkManager, and so does the watching. What it signals while nobody listens is
//!   lost, so each time `dbus-monitor` listens again there is one question without a signal.
//!
//! A question without an answer is asked again, a few times (`AGAIN`). A name, a strength or a
//! `portal` stays that long, half a minute, and no longer: then the line says what the kernel
//! knows, `<interface> up`, until NetworkManager answers again.
//!
//! Only network cards count (an interface with a `device` in sysfs): not `lo`, a VPN, or a
//! bridge. With a cable and Wi-Fi, the cable is shown, which is where NetworkManager sends
//! the traffic.
//!
//! The name of a Wi-Fi network is chosen by whoever is near: it is asked for in hexadecimal,
//! so that nothing in it can be read as a field, and `ssid_text` leaves one line without
//! control characters. What tmux would expand is escaped by `os-status`, which writes for tmux.
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The name this runs under: a link to `/usr/bin/rang` in `/usr/libexec/os`.
pub const NAME: &str = "os-netstate";
const FILE: &str = "net.state";

/// Letters of an SSID that are shown: with ` 100%` it fits in a field of the launcher (32)
/// and leaves room on a line of 80 columns.
const SSID_MAX: usize = 20;

/// After a signal of NetworkManager, the question waits this long: signals come in bursts,
/// and `nmcli` is what this service costs.
const SETTLE: Duration = Duration::from_secs(1);
/// And no two questions that signals lead to are closer than this.
const ASK_EVERY: Duration = Duration::from_secs(2);
/// Signals of the radio (the strength, mostly) lead to a question this often.
const RADIO_EVERY: Duration = Duration::from_secs(30);
/// An `nmcli` that has not answered by then is stopped.
const ANSWER_WITHIN: Duration = Duration::from_secs(5);
/// The pauses before a question that had no answer is asked again. After the last one the
/// line falls back, and the next question needs a reason: a signal, or a new subscription.
const AGAIN: [Duration; 4] = [Duration::from_secs(2), Duration::from_secs(4), Duration::from_secs(8), Duration::from_secs(16)];
/// How long until `dbus-monitor` is started again after it ended, doubled each time up to
/// the second: it only ends with the bus itself. One that lived as long as the second starts
/// the row again; its first signs do not, or a bus that comes and goes would cost a program
/// and a question every second.
const RETRY: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(60));

const NM_SIGNALS: [&str; 4] = [
    "type='signal',path='/org/freedesktop/NetworkManager',interface='org.freedesktop.DBus.Properties'",
    "type='signal',path_namespace='/org/freedesktop/NetworkManager/Devices',interface='org.freedesktop.DBus.Properties'",
    "type='signal',path_namespace='/org/freedesktop/NetworkManager/AccessPoint',interface='org.freedesktop.DBus.Properties'",
    "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.NetworkManager'",
];
const NM_FIELDS: &str = "GENERAL.IP4-CONNECTIVITY,GENERAL.IP6-CONNECTIVITY,AP.IN-USE,AP.SSID-HEX,AP.SIGNAL";

/// Where things are. `standard` is the running system; the options are for the tests.
#[derive(Debug, Clone, PartialEq)]
struct Places {
    out: PathBuf,
    sys: PathBuf,
    nmcli: PathBuf,
    monitor: PathBuf,
}

impl Places {
    fn standard() -> Places {
        Places {
            out: "/run/os".into(),
            sys: "/sys/class/net".into(),
            nmcli: "/usr/bin/nmcli".into(),
            monitor: "/usr/bin/dbus-monitor".into(),
        }
    }

    fn from_args(args: &[String]) -> Option<Places> {
        let mut p = Places::standard();
        let mut words = args.iter();
        while let Some(option) = words.next() {
            let place = match option.as_str() {
                "--out" => &mut p.out,
                "--sys" => &mut p.sys,
                "--nmcli" => &mut p.nmcli,
                "--monitor" => &mut p.monitor,
                _ => return None,
            };
            *place = words.next()?.into();
        }
        Some(p)
    }
}

/// The service. It returns only when it cannot do its work.
pub fn run(args: &[String], err: &mut dyn Write) -> u8 {
    let Some(places) = Places::from_args(args) else {
        let _ = writeln!(err, "usage: os-netstate [--out <dir>] [--sys <dir>] [--nmcli <file>] [--monitor <file>]");
        return 2;
    };
    let e = match Service::new(places) {
        Ok(mut service) => service.serve(),
        Err(e) => e,
    };
    let _ = writeln!(err, "os-netstate: {e}");
    1
}

/// The interface the kernel says the machine is connected with.
#[derive(Debug, Clone, PartialEq)]
struct Link {
    name: String,
    wifi: bool,
}

/// What NetworkManager answered about an interface.
#[derive(Debug, PartialEq)]
enum Answer {
    Text(String),
    /// Nothing better than what the kernel says.
    Nothing,
    /// The link changed while it was asked.
    Changed,
}

struct Service {
    places: Places,
    netlink: OwnedFd,
    /// NetworkManager is installed.
    managed: bool,
    monitor: Option<Monitor>,
    /// When `dbus-monitor` is started again, and how long the wait after that one is.
    retry: Instant,
    wait: Duration,
    link: Option<Link>,
    /// When NetworkManager is asked next; nothing is pending without it.
    due: Option<Instant>,
    asked: Option<Instant>,
    /// Questions in a row that had no answer.
    unanswered: usize,
    written: String,
}

struct Monitor {
    child: Child,
    lines: Lines,
    since: Instant,
    /// It has written something: it listens. `dbus-monitor` writes its first line (the names
    /// of the columns, then what the bus says to it) only after the bus has answered that it is
    /// a monitor now (seen in a trace of 1.16).
    listens: bool,
}

impl Service {
    fn new(places: Places) -> io::Result<Service> {
        std::fs::create_dir_all(&places.out).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", places.out.display())))?;
        let managed = places.nmcli.exists() && places.monitor.exists();
        // The socket is there before the first look at the interfaces: no change is missed.
        let netlink = netlink()?;
        Ok(Service {
            places,
            netlink,
            managed,
            monitor: None,
            retry: Instant::now(),
            wait: RETRY.0,
            link: None,
            due: None,
            asked: None,
            unanswered: 0,
            written: String::new(),
        })
    }

    fn serve(&mut self) -> io::Error {
        self.write("off");
        loop {
            if let Err(e) = self.turn() {
                return e;
            }
        }
    }

    /// Looks at the kernel, asks NetworkManager if that is due, and sleeps until the next event.
    fn turn(&mut self) -> io::Result<()> {
        let link = connected(&self.places.sys)?;
        if link != self.link {
            self.link = link;
            self.due = None;
            self.unanswered = 0;
            match &self.link {
                None => self.write("off"),
                Some(l) => {
                    // At once, and NetworkManager may have more to say about it: the name of
                    // a Wi-Fi network, which is waited for, or a portal, which is rare.
                    let (text, pause) = (up(l), if l.wifi { Duration::ZERO } else { SETTLE });
                    self.write(&text);
                    self.due = self.managed.then(|| Instant::now() + pause);
                }
            }
        }
        if self.managed && self.monitor.is_none() && Instant::now() >= self.retry {
            self.start_monitor();
        }
        if let (Some(link), Some(due)) = (self.link.clone(), self.due) {
            if Instant::now() >= due {
                self.due = None;
                self.asked = Some(Instant::now());
                match self.ask(&link)? {
                    Answer::Text(t) => {
                        self.unanswered = 0;
                        self.write(&t);
                    }
                    Answer::Nothing => self.no_answer(&link),
                    Answer::Changed => return Ok(()),
                }
            }
        }
        let retry = (self.managed && self.monitor.is_none()).then_some(self.retry);
        let until = [self.due, retry].into_iter().flatten().min();
        let ready = wait_for([Some(self.netlink.as_raw_fd()), self.monitor.as_ref().map(Monitor::fd)], until)?;
        if ready[0] {
            drain(&self.netlink);
        }
        if ready[1] {
            self.signals();
        }
        Ok(())
    }

    fn ask_by(&mut self, when: Instant) {
        self.due = Some(self.due.map_or(when, |due| due.min(when)));
    }

    /// Asks again later; after the last time, says only what is known without an answer.
    fn no_answer(&mut self, link: &Link) {
        match AGAIN.get(self.unanswered) {
            Some(pause) => {
                self.unanswered += 1;
                self.ask_by(Instant::now() + *pause);
            }
            None => {
                self.unanswered = 0;
                self.write(&up(link));
            }
        }
    }

    fn write(&mut self, text: &str) {
        if self.written == text {
            return;
        }
        // The file is replaced, never written in place: a reader finds the old line or the new.
        let new = self.places.out.join(".net.state.new");
        let done = std::fs::write(&new, format!("{text}\n")).and_then(|()| std::fs::rename(&new, self.places.out.join(FILE)));
        // After a failure (no space left) the next change writes again, even the same line.
        self.written = if done.is_ok() { text.to_string() } else { String::new() };
    }

    fn start_monitor(&mut self) {
        let mut command = Command::new(&self.places.monitor);
        command.args(["--system", "--profile"]).args(NM_SIGNALS).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        // It ends with this process, however this one ends.
        // SAFETY: prctl is a plain system call, safe between fork and exec.
        unsafe {
            command.pre_exec(|| {
                prctl(PR_SET_PDEATHSIG, SIGTERM);
                Ok(())
            });
        }
        match command.spawn() {
            Ok(child) => self.monitor = Some(Monitor { child, lines: Lines::default(), since: Instant::now(), listens: false }),
            Err(_) => self.retry_later(),
        }
    }

    fn retry_later(&mut self) {
        self.retry = Instant::now() + self.wait;
        self.wait = (self.wait * 2).min(RETRY.1);
    }

    /// Reads what `dbus-monitor` has written, and plans a question.
    fn signals(&mut self) {
        let Some(m) = &mut self.monitor else { return };
        let mut buf = [0u8; 4096];
        let n = match m.child.stdout.as_mut().map(|s| s.read(&mut buf)) {
            Some(Ok(n)) => n,
            Some(Err(e)) if e.kind() == io::ErrorKind::Interrupted => return,
            _ => 0,
        };
        if n == 0 {
            let _ = m.child.kill();
            let _ = m.child.wait();
            if m.since.elapsed() >= RETRY.1 {
                self.wait = RETRY.0;
            }
            let listened = m.listens;
            self.monitor = None;
            self.retry_later();
            // From now on nobody says it when what the line has from NetworkManager is no longer
            // true, and the bus may be gone for good, with what would answer.
            if listened && self.link.as_ref().is_some_and(|link| self.written != up(link)) {
                self.ask_by(Instant::now() + SETTLE);
            }
            return;
        }
        let first = !std::mem::replace(&mut m.listens, true);
        // What came while nobody listened is not known, so a new subscription always leads to a
        // question, whatever else is in its first piece: a signal of the radio alone may not.
        let said = m.lines.push(&buf[..n]);
        let signal = if first { Some(Signal::Manager) } else { said };
        let (Some(signal), Some(link)) = (signal, &self.link) else { return };
        let named = self.written != up(link);
        if let Some(when) = plan(signal, link.wifi, named, Instant::now(), self.asked) {
            self.ask_by(when);
        }
    }

    /// Asks `nmcli` about `link`, unless the link changes meanwhile.
    fn ask(&mut self, link: &Link) -> io::Result<Answer> {
        let child = Command::new(&self.places.nmcli)
            .args(["-t", "-f", NM_FIELDS, "device", "show", &link.name])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let Ok(mut child) = child else { return Ok(Answer::Nothing) };
        let answer = self.answer(link, &mut child);
        // It has ended by itself, unless it was given up; either way nothing is left of it.
        let _ = child.kill();
        let _ = child.wait();
        answer
    }

    fn answer(&self, link: &Link, child: &mut Child) -> io::Result<Answer> {
        let Some(mut stdout) = child.stdout.take() else { return Ok(Answer::Nothing) };
        let end = Instant::now() + ANSWER_WITHIN;
        let mut said = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let ready = wait_for([Some(self.netlink.as_raw_fd()), Some(stdout.as_raw_fd())], Some(end))?;
            if ready[0] {
                drain(&self.netlink);
                if connected(&self.places.sys)?.as_ref() != Some(link) {
                    return Ok(Answer::Changed);
                }
            }
            if ready[1] {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => said.extend_from_slice(&buf[..n]),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return Ok(Answer::Nothing),
                }
            }
            // Hundreds of access points are 50 bytes each: more than this is no answer.
            if said.len() > 1 << 20 || Instant::now() >= end {
                return Ok(Answer::Nothing);
            }
        }
        Ok(understand(&String::from_utf8_lossy(&said), link))
    }
}

impl Monitor {
    fn fd(&self) -> RawFd {
        self.child.stdout.as_ref().map_or(-1, |s| s.as_raw_fd())
    }
}

/// What a line of `dbus-monitor --profile` is about.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum Signal {
    /// A device or an access point.
    Radio,
    /// NetworkManager itself: its connectivity, or that it came or went.
    Manager,
}

/// The lines of `dbus-monitor --profile`, as they come in pieces.
#[derive(Default)]
struct Lines {
    rest: Vec<u8>,
}

impl Lines {
    /// The most important signal of the lines that `piece` completes.
    fn push(&mut self, piece: &[u8]) -> Option<Signal> {
        self.rest.extend_from_slice(piece);
        let mut most = None;
        if let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') {
            for line in self.rest[..end].split(|b| *b == b'\n') {
                most = signal(&String::from_utf8_lossy(line)).filter(|s| Some(*s) > most).or(most);
            }
            self.rest.drain(..=end);
        }
        // No line is this long; it is not kept.
        if self.rest.len() > 4096 {
            self.rest = Vec::new();
        }
        most
    }
}

/// Type, time, serial, sender, destination, path, interface, member, with tabs between them.
fn signal(line: &str) -> Option<Signal> {
    let mut fields = line.split('\t');
    let (kind, path) = (fields.next()?, fields.nth(4)?);
    match (kind, path.strip_prefix("/org/freedesktop/")?) {
        ("sig", "NetworkManager" | "DBus") => Some(Signal::Manager),
        ("sig", p) if p.starts_with("NetworkManager/Devices/") || p.starts_with("NetworkManager/AccessPoint/") => Some(Signal::Radio),
        _ => None,
    }
}

/// When a signal leads to a question. `named`: the line has the name of the Wi-Fi network;
/// until it does, any signal may bring it.
fn plan(signal: Signal, wifi: bool, named: bool, now: Instant, asked: Option<Instant>) -> Option<Instant> {
    let gap = match signal {
        Signal::Radio if !wifi => return None,
        Signal::Radio if named => RADIO_EVERY,
        _ => ASK_EVERY,
    };
    Some(asked.map_or(now + SETTLE, |t| (t + gap).max(now + SETTLE)))
}

/// Reads the answer of `nmcli -t -f NM_FIELDS device show <interface>`. The connectivity is
/// a number and its name (`2 (portal)`); each access point has its fields as `AP[3].SIGNAL:72`.
fn understand(said: &str, link: &Link) -> Answer {
    let state = |field: &str| said.lines().find_map(|l| l.strip_prefix(field)).and_then(|v| v.split(' ').next()).unwrap_or("0").to_string();
    let states = [state("GENERAL.IP4-CONNECTIVITY:"), state("GENERAL.IP6-CONNECTIVITY:")];
    const PORTAL: &str = "2";
    const FULL: &str = "4";
    if states.iter().any(|s| s == PORTAL) && !states.iter().any(|s| s == FULL) {
        return Answer::Text("portal".into());
    }
    if !link.wifi {
        // Also the way back from `portal`. Without NetworkManager (no answer) the line stays.
        return if said.is_empty() { Answer::Nothing } else { Answer::Text(up(link)) };
    }
    let fields: Vec<(&str, &str, &str)> = said
        .lines()
        .filter_map(|l| {
            let (index, rest) = l.strip_prefix("AP[")?.split_once("].")?;
            let (field, value) = rest.split_once(':')?;
            Some((index, field, value))
        })
        .collect();
    let used = fields.iter().find(|(_, f, v)| *f == "IN-USE" && *v == "*").map(|(i, _, _)| *i);
    let of = |field: &str| fields.iter().find(|(i, f, _)| Some(*i) == used && *f == field).map(|(_, _, v)| *v);
    let ssid = of("SSID-HEX").and_then(unhex);
    let strength = of("SIGNAL").and_then(|v| v.parse::<u8>().ok()).filter(|n| *n <= 100);
    match (ssid, strength) {
        (Some(ssid), Some(n)) => Answer::Text(format!("{} {n}%", ssid_text(&ssid))),
        _ => Answer::Nothing,
    }
}

fn up(link: &Link) -> String {
    format!("{} up", ssid_text(link.name.as_bytes()))
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.is_ascii() {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// A name for one line of a screen: what is not a character, what moves the cursor and what
/// is not seen becomes `?`, blanks at the ends go, and a long one is cut short with `~`.
fn ssid_text(name: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(name)
        .chars()
        .map(|c| match c {
            '\u{fffd}' | '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' => '?',
            '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}' => '?',
            c if c.is_control() => '?',
            c if c.is_whitespace() => ' ',
            c => c,
        })
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return "?".into();
    }
    if text.chars().count() <= SSID_MAX {
        return text.into();
    }
    text.chars().take(SSID_MAX - 1).chain(['~']).collect()
}

/// The connected interface that is shown, from all that have a link and an address.
fn connected(sys: &Path) -> io::Result<Option<Link>> {
    let mut links: Vec<Link> = with_address()?
        .into_iter()
        .filter(|name| sys.join(name).join("device").exists())
        .map(|name| Link { wifi: sys.join(&name).join("phy80211").exists(), name })
        .collect();
    links.sort_by(|a, b| (a.wifi, &a.name).cmp(&(b.wifi, &b.name)));
    Ok(links.into_iter().next())
}

/// An address a machine is reached at beyond its own cable.
fn usable(family: u16, bytes: &[u8]) -> bool {
    match family {
        AF_INET => !matches!(bytes, [127, ..] | [169, 254, ..] | [0, 0, 0, 0]),
        AF_INET6 => !(bytes[0] == 0xfe && bytes[1] & 0xc0 == 0x80) && bytes[..15] != [0; 15],
        _ => false,
    }
}

// The few calls of the C library std is linked with; the constants are Linux's.
#[repr(C)]
struct IfAddrs {
    next: *mut IfAddrs,
    name: *const c_char,
    flags: c_uint,
    addr: *const u8,
    netmask: *const u8,
    other: *const u8,
    data: *const c_void,
}
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
#[repr(C)]
struct SockaddrNl {
    family: u16,
    pad: u16,
    pid: u32,
    groups: u32,
}
extern "C" {
    fn getifaddrs(list: *mut *mut IfAddrs) -> c_int;
    fn freeifaddrs(list: *mut IfAddrs);
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn bind(fd: c_int, addr: *const SockaddrNl, len: c_uint) -> c_int;
    fn recv(fd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
    fn poll(fds: *mut PollFd, n: std::ffi::c_ulong, timeout: c_int) -> c_int;
    fn prctl(option: c_int, ...) -> c_int;
}
const AF_INET: u16 = 2;
const AF_INET6: u16 = 10;
const AF_NETLINK: u16 = 16;
const SOCK_RAW_CLOEXEC_NONBLOCK: c_int = 3 | 0o2000000 | 0o4000;
const NETLINK_ROUTE: c_int = 0;
/// RTMGRP_LINK, RTMGRP_IPV4_IFADDR, RTMGRP_IPV6_IFADDR.
const GROUPS: u32 = 0x1 | 0x10 | 0x100;
/// IFF_UP and IFF_RUNNING: switched on, and with a carrier.
const UP_RUNNING: c_uint = 0x1 | 0x40;
const POLLIN: i16 = 1;
const PR_SET_PDEATHSIG: c_int = 1;
const SIGTERM: std::ffi::c_ulong = 15;

/// The interfaces that are up, have a carrier and a usable address.
fn with_address() -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    let mut list = std::ptr::null_mut();
    // SAFETY: the list is the library's until freeifaddrs; an address has the length of its family.
    unsafe {
        if getifaddrs(&mut list) != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut at = list;
        while let Some(entry) = at.as_ref() {
            at = entry.next;
            if entry.flags & UP_RUNNING != UP_RUNNING || entry.addr.is_null() {
                continue;
            }
            let family = entry.addr.cast::<u16>().read_unaligned();
            let bytes = match family {
                AF_INET => std::slice::from_raw_parts(entry.addr.add(4), 4),
                AF_INET6 => std::slice::from_raw_parts(entry.addr.add(8), 16),
                _ => continue,
            };
            if usable(family, bytes) {
                names.push(CStr::from_ptr(entry.name).to_string_lossy().into_owned());
            }
        }
        freeifaddrs(list);
    }
    Ok(names)
}

/// A socket that is readable when a link or an address has changed.
fn netlink() -> io::Result<OwnedFd> {
    // SAFETY: plain calls; the descriptor is owned from here on.
    unsafe {
        let fd = socket(AF_NETLINK.into(), SOCK_RAW_CLOEXEC_NONBLOCK, NETLINK_ROUTE);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd = OwnedFd::from_raw_fd(fd);
        let addr = SockaddrNl { family: AF_NETLINK, pad: 0, pid: 0, groups: GROUPS };
        if bind(fd.as_raw_fd(), &addr, std::mem::size_of::<SockaddrNl>() as c_uint) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }
}

/// Empties the socket. The messages are not looked at, nor is an error (too many at once):
/// the interfaces are looked at afterwards in any case.
fn drain(fd: &OwnedFd) {
    let mut buf = [0u8; 8192];
    // SAFETY: a buffer of this size; the socket does not block.
    while unsafe { recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) } > 0 {}
}

/// Sleeps until one of the descriptors can be read (or has ended) or until `until`.
fn wait_for(fds: [Option<RawFd>; 2], until: Option<Instant>) -> io::Result<[bool; 2]> {
    // Rounded up: a wait that ends just too early would be followed by one of no time.
    let timeout = until.map_or(-1, |t| t.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(1 << 30) as c_int);
    let mut list = fds.map(|fd| PollFd { fd: fd.unwrap_or(-1), events: POLLIN, revents: 0 });
    // SAFETY: an array of this length.
    if unsafe { poll(list.as_mut_ptr(), list.len() as _, timeout) } < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::Interrupted { Ok([false; 2]) } else { Err(e) };
    }
    Ok(list.map(|f| f.revents != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wifi() -> Link {
        Link { name: "wlan0".into(), wifi: true }
    }
    fn wired() -> Link {
        Link { name: "eth0".into(), wifi: false }
    }
    fn hex(s: &[u8]) -> String {
        s.iter().map(|b| format!("{b:02X}")).collect()
    }
    /// What nmcli says with two access points, the second one in use.
    fn said(connectivity: u8, ssid: &[u8], strength: &str) -> String {
        format!(
            "GENERAL.IP4-CONNECTIVITY:{connectivity} (name)\nGENERAL.IP6-CONNECTIVITY:1 (none)\n\
             AP[1].IN-USE: \nAP[1].SSID-HEX:{}\nAP[1].SIGNAL:99\nAP[2].IN-USE:*\nAP[2].SSID-HEX:{}\nAP[2].SIGNAL:{strength}\n",
            hex(b"next door"),
            hex(ssid)
        )
    }
    /// Some places a test runs in forbid the calls to the kernel. CI may not (build.sh passes CI
    /// on), and test/netstate.sh makes them in a machine of its own.
    fn forbidden(e: &io::Error) -> bool {
        e.kind() == io::ErrorKind::PermissionDenied && std::env::var_os("CI").is_none()
    }
    /// Not with eprintln!, which cargo shows only for a test that fails.
    fn skipped(test: &str, e: &io::Error) {
        let _ = writeln!(io::stderr(), "SKIPPED {test}: the kernel's interfaces cannot be asked for here: {e}");
    }
    fn text(s: &str) -> Answer {
        Answer::Text(s.into())
    }

    #[test]
    fn the_answer_of_network_manager() {
        assert_eq!(understand(&said(4, b"home", "72"), &wifi()), text("home 72%"));
        assert_eq!(understand(&said(4, "caffè 日本".as_bytes(), "100"), &wifi()), text("caffè 日本 100%"));
        assert_eq!(understand(&said(3, b"home", "0"), &wifi()), text("home 0%"));
        // A captive portal, on both kinds.
        assert_eq!(understand(&said(2, b"hotel", "72"), &wifi()), text("portal"));
        assert_eq!(understand("GENERAL.IP4-CONNECTIVITY:2 (portal)\nGENERAL.IP6-CONNECTIVITY:1 (none)\n", &wired()), text("portal"));
        assert_eq!(understand("GENERAL.IP4-CONNECTIVITY:2 (portal)\nGENERAL.IP6-CONNECTIVITY:4 (full)\n", &wired()), text("eth0 up"));
        assert_eq!(understand("GENERAL.IP4-CONNECTIVITY:4 (full)\n", &wired()), text("eth0 up"));
        // Nothing that can be used: what the kernel says stays.
        assert_eq!(understand("", &wired()), Answer::Nothing);
        assert_eq!(understand("", &wifi()), Answer::Nothing);
        for bad in ["", "x", "-1", "101", "300"] {
            assert_eq!(understand(&said(4, b"home", bad), &wifi()), Answer::Nothing, "{bad}");
        }
        assert_eq!(understand(&said(4, b"home", "72").replace("IN-USE:*", "IN-USE: "), &wifi()), Answer::Nothing);
        for bad in ["zz", "abc", "é"] {
            assert_eq!(understand(&format!("AP[1].IN-USE:*\nAP[1].SSID-HEX:{bad}\nAP[1].SIGNAL:5\n"), &wifi()), Answer::Nothing, "{bad}");
        }
    }

    /// Whatever a network is called, the line stays one line and can be told apart from the
    /// others by its last word.
    #[test]
    fn a_hostile_name_stays_a_name() {
        let line = |ssid: &[u8]| match understand(&said(4, ssid, "72"), &wifi()) {
            Answer::Text(t) => t,
            other => panic!("{other:?}"),
        };
        assert_eq!(line(b"off"), "off 72%");
        assert_eq!(line(b"portal"), "portal 72%");
        assert_eq!(line(b"eth0 up"), "eth0 up 72%");
        assert_eq!(line(b"a\nAP[2].SIGNAL:1"), "a?AP[2].SIGNAL:1 72%");
        assert_eq!(line(b"\x1b]0;x\x07\x9b2J\xff\0"), "?]0;x??2J?? 72%");
        assert_eq!(line("a\u{202e}b\u{200b}c\u{2028}d\u{85}".as_bytes()), "a?b?c?d? 72%");
        assert_eq!(line(b"#(reboot)"), "#(reboot) 72%");
        assert_eq!(line(b"  \t "), "? 72%");
        assert_eq!(line(b""), "? 72%");
        assert_eq!(line(b"12345678901234567890"), "12345678901234567890 72%");
        assert_eq!(line(b"123456789012345678901"), "1234567890123456789~ 72%");
        assert_eq!(line("日".repeat(10).as_bytes()).chars().count(), 14);
        for c in (0..0x11_0000).filter_map(char::from_u32) {
            let shown = ssid_text(format!("x{c}x").as_bytes());
            assert!(shown.starts_with('x') && shown.ends_with('x') && !shown.chars().any(char::is_control), "{c:?}");
        }
    }

    #[test]
    fn the_signals_of_dbus_monitor() {
        let radio = "sig\t1.5\t9\t:1.4\t<none>\t/org/freedesktop/NetworkManager/AccessPoint/7\torg.freedesktop.DBus.Properties\tPropertiesChanged\n";
        let device = radio.replace("AccessPoint", "Devices");
        let manager = radio.replace("/AccessPoint/7", "");
        let config = radio.replace("AccessPoint", "IP4Config");
        let gone = "sig\t1.5\t24\torg.freedesktop.DBus\t<none>\t/org/freedesktop/DBus\torg.freedesktop.DBus\tNameOwnerChanged\n";
        let mut lines = Lines::default();
        assert_eq!(lines.push(b"#type\ttimestamp\tserial\tsender\tdestination\tpath\tinterface\tmember\n#\t\t\t\t\tin_reply_to\n"), None);
        assert_eq!(lines.push(radio.as_bytes()), Some(Signal::Radio));
        assert_eq!(lines.push(device.as_bytes()), Some(Signal::Radio));
        assert_eq!(lines.push(gone.as_bytes()), Some(Signal::Manager));
        assert_eq!(lines.push(format!("{radio}{manager}{config}{radio}").as_bytes()), Some(Signal::Manager));
        // The stronger one wins, whichever comes first.
        assert_eq!(lines.push(format!("{manager}{radio}").as_bytes()), Some(Signal::Manager));
        assert_eq!(lines.push(format!("{radio}{manager}").as_bytes()), Some(Signal::Manager));
        assert_eq!(lines.push(config.as_bytes()), None);
        assert_eq!(lines.push(&device.as_bytes()[..30]), None);
        assert_eq!(lines.push(&device.as_bytes()[30..]), Some(Signal::Radio));
        assert!(lines.rest.is_empty());
        // What never ends a line is not kept.
        for _ in 0..1000 {
            assert_eq!(lines.push(&[b'x'; 1000]), None);
            assert!(lines.rest.len() <= 4096);
        }
    }

    #[test]
    fn signals_lead_to_few_questions() {
        let now = Instant::now() + Duration::from_secs(100);
        let ago = |s| Some(now - Duration::from_secs(s));
        let after = |s| Some(now + Duration::from_secs(s));
        assert_eq!(plan(Signal::Manager, false, false, now, None), after(1));
        assert_eq!(plan(Signal::Manager, false, false, now, ago(0)), after(2));
        assert_eq!(plan(Signal::Manager, true, true, now, ago(50)), after(1));
        // A wired card has no radio; that of a named network can wait.
        assert_eq!(plan(Signal::Radio, false, false, now, ago(50)), None);
        assert_eq!(plan(Signal::Radio, true, true, now, ago(10)), after(20));
        assert_eq!(plan(Signal::Radio, true, true, now, ago(50)), after(1));
        assert_eq!(plan(Signal::Radio, true, false, now, ago(0)), after(2));
    }

    /// Each new subscription leads to a question soon, whatever is in the first piece that its
    /// dbus-monitor writes: here a real child process, asked about 0.1 s ago, so that a signal
    /// of the radio alone would wait for 30 s with a named Wi-Fi network, and for ever by cable.
    #[test]
    fn a_new_subscription_always_asks() {
        const HEADER: &str = "#type\ttimestamp\tserial\tsender\tdestination\tpath\tinterface\tmember\n#\t\t\t\t\tin_reply_to\n";
        const RADIO: &str = "sig\t1.5\t9\t:1.4\t<none>\t/org/freedesktop/NetworkManager/AccessPoint/7\torg.freedesktop.DBus.Properties\tPropertiesChanged\n";
        let manager = RADIO.replace("/AccessPoint/7", "");
        let out = std::env::temp_dir().join(format!("netstate-first-{}", std::process::id()));
        let mut service = match Service::new(Places { out: out.clone(), ..Places::standard() }) {
            Err(e) if forbidden(&e) => return skipped("a_new_subscription_always_asks", &e),
            service => service.unwrap(),
        };
        // The pieces come one by one: `cat` writes what it reads, and the next piece is written
        // only when the one before it has been read here.
        let mut pieces = |link: Link, line: &str, pieces: &[&str]| -> Vec<Option<Duration>> {
            let mut child = Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let mut to = child.stdin.take().unwrap();
            service.link = Some(link);
            service.written = line.into();
            service.monitor = Some(Monitor { child, lines: Lines::default(), since: Instant::now(), listens: false });
            let due = pieces
                .iter()
                .map(|piece| {
                    to.write_all(piece.as_bytes()).unwrap();
                    let now = Instant::now();
                    service.asked = Some(now - Duration::from_millis(100));
                    service.due = None;
                    service.signals();
                    service.due.map(|due| due - now)
                })
                .collect();
            let mut monitor = service.monitor.take().unwrap();
            assert!(monitor.listens);
            drop(to);
            monitor.child.wait().unwrap();
            due
        };
        let soon = |due: &Option<Duration>| due.is_some_and(|d| d <= ASK_EVERY);
        let (start, end) = HEADER.split_at(20);
        for (link, line, radio) in [(wired as fn() -> Link, "eth0 up", false), (wired, "portal", false), (wifi, "home 72%", true)] {
            for first in [HEADER.to_string(), format!("{HEADER}{RADIO}"), format!("{HEADER}{RADIO}{manager}"), RADIO.to_string()] {
                let due = pieces(link(), line, &[&first, RADIO, &format!("{RADIO}{manager}"), &format!("{manager}{RADIO}")]);
                assert!(soon(&due[0]), "{line}, {first:?}: {due:?}");
                // The control: the same signal later is one of the radio, and waits.
                assert_eq!(due[1].is_some(), radio, "{line}: {due:?}");
                assert!(!soon(&due[1]), "{line}: {due:?}");
                assert!(soon(&due[2]) && soon(&due[3]), "{line}: {due:?}");
            }
            // A header in two pieces: the first leads to the question; the second is whole lines
            // again, with the signal behind it.
            let due = pieces(link(), line, &[start, &format!("{end}{RADIO}")]);
            assert!(soon(&due[0]) && !soon(&due[1]), "{line}: {due:?}");
            assert_eq!(due[1].is_some(), radio, "{line}: {due:?}");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    /// A question without an answer: again after growing pauses, with an end, and then the
    /// line has nothing left that only NetworkManager could know.
    #[test]
    fn a_name_nobody_confirms_does_not_stay() {
        let out = std::env::temp_dir().join(format!("netstate-again-{}", std::process::id()));
        let places = Places { out: out.clone(), ..Places::standard() };
        let mut service = match Service::new(places) {
            Err(e) if forbidden(&e) => return skipped("a_name_nobody_confirms_does_not_stay", &e),
            service => service.unwrap(),
        };
        for line in ["home 72%", "portal"] {
            service.write(line);
            let mut last = Duration::ZERO;
            for _ in AGAIN {
                service.due = None;
                service.no_answer(&wifi());
                let pause = service.due.unwrap() - Instant::now();
                assert!(pause > last && pause <= Duration::from_secs(16), "{pause:?} after {last:?}");
                last = pause;
                assert_eq!(std::fs::read_to_string(out.join(FILE)).unwrap(), format!("{line}\n"));
            }
            service.due = None;
            service.no_answer(&wifi());
            assert_eq!(service.due, None);
            assert_eq!(std::fs::read_to_string(out.join(FILE)).unwrap(), "wlan0 up\n");
        }
        let _ = std::fs::remove_dir_all(&out);
    }

    #[test]
    fn addresses_that_lead_nowhere_do_not_count() {
        let six = |head: &[u8], last: u8| {
            let mut a = [0u8; 16];
            a[..head.len()].copy_from_slice(head);
            a[15] = last;
            a
        };
        for (yes, family, bytes) in [
            (true, AF_INET, &[10, 0, 2, 15][..]),
            (false, AF_INET, &[127, 0, 0, 1]),
            (false, AF_INET, &[169, 254, 3, 4]),
            (true, AF_INET, &[169, 253, 3, 4]),
            (false, AF_INET, &[0, 0, 0, 0]),
            (true, AF_INET6, &six(&[0xfd, 0], 1)),
            (true, AF_INET6, &six(&[0x20, 1], 1)),
            (false, AF_INET6, &six(&[0xfe, 0x80], 1)),
            (false, AF_INET6, &six(&[], 1)),
            (false, AF_INET6, &six(&[], 0)),
            (false, 17, &[1, 2, 3, 4]),
        ] {
            assert_eq!(usable(family, bytes), yes, "{family} {bytes:?}");
        }
    }

    #[test]
    fn the_options() {
        let args = |s: &str| Places::from_args(&s.split_whitespace().map(String::from).collect::<Vec<_>>());
        assert_eq!(args(""), Some(Places::standard()));
        assert_eq!(args("--out /tmp/x").map(|p| p.out), Some("/tmp/x".into()));
        assert_eq!(args("--sys /s --nmcli /n --monitor /m").map(|p| (p.sys, p.nmcli, p.monitor)), Some(("/s".into(), "/n".into(), "/m".into())));
        for bad in ["--out", "x", "--other x", "--help"] {
            assert_eq!(args(bad), None, "{bad}");
        }
    }

    /// The kernel's side on the machine the test runs on: the loopback interface never counts.
    #[test]
    fn the_loopback_interface_is_no_network() {
        let dir = std::env::temp_dir().join(format!("netstate-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("lo/device")).unwrap();
        let seen = connected(&dir).and_then(|c| netlink().map(|_| c));
        let _ = std::fs::remove_dir_all(&dir);
        match seen {
            Err(e) if forbidden(&e) => skipped("the_loopback_interface_is_no_network", &e),
            seen => assert_eq!(seen.unwrap(), None),
        }
    }
}
