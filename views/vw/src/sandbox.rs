// SPDX-License-Identifier: Apache-2.0
//! The sandbox in which the catalogue builder runs `<command> --help` (D07.5). The rule,
//! all of it enforced here:
//!
//! - the only argument a program ever gets is `--help`;
//! - no network: a new network namespace, which has only a loopback interface that is down;
//! - a new user namespace, in which the program holds no capability;
//! - a read-only file system: a new mount namespace with every mount made read-only;
//! - at most 2 s ([`TIMEOUT`]), then SIGKILL to its whole session;
//! - at most 64 KiB ([`OUTPUT_CAP`]) of stdout and of stderr are kept, the rest is dropped;
//! - no stdin (`/dev/null`), no controlling terminal (a session of its own), a fixed
//!   environment, the working directory `/`;
//! - as the calling user, or as `nobody` (65534) when the caller is root.
//!
//! Which programs are run at all (those an apk package owns) is the builder's part
//! (catalog.rs). Whether the kernel lets this process build the sandbox is found out by
//! [`probe`], which runs this binary inside it and has it look at its own confinement. If
//! any part cannot be set up nothing is run: there is no weaker fallback.
use std::ffi::CStr;
use std::io::{self, Read};
use std::os::raw::{c_char, c_int, c_long, c_ulong, c_void};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TIMEOUT: Duration = Duration::from_secs(2);
pub const OUTPUT_CAP: usize = 64 * 1024;
/// How long the output is still read after the program has exited.
const LINGER: Duration = Duration::from_millis(250);
/// The hidden arguments with which `vw` checks the sandbox from the inside.
pub const PROBE_ARGS: [&str; 2] = ["catalog", "sandbox-probe"];

const NOBODY: u32 = 65534;
const SIGKILL: c_int = 9;
const CLONE_NEWNS: c_int = 0x0002_0000;
const CLONE_NEWUTS: c_int = 0x0400_0000;
const CLONE_NEWIPC: c_int = 0x0800_0000;
const CLONE_NEWUSER: c_int = 0x1000_0000;
const CLONE_NEWNET: c_int = 0x4000_0000;
const PR_SET_DUMPABLE: c_int = 4;
const PR_SET_NO_NEW_PRIVS: c_int = 38;
/// `mount_setattr(2)`: the same number on every architecture (Linux 5.12).
const SYS_MOUNT_SETATTR: c_long = 442;
const AT_FDCWD: c_int = -100;
const AT_RECURSIVE: c_int = 0x8000;
const MOUNT_ATTR_RDONLY: u64 = 1;
const O_WRONLY: c_int = 1;
const EROFS: i32 = 30;

#[repr(C)]
struct MountAttr {
    attr_set: u64,
    attr_clr: u64,
    propagation: u64,
    userns_fd: u64,
}

extern "C" {
    fn unshare(flags: c_int) -> c_int;
    fn setsid() -> c_int;
    fn geteuid() -> u32;
    fn getegid() -> u32;
    fn setgroups(n: usize, list: *const u32) -> c_int;
    fn setgid(gid: u32) -> c_int;
    fn setuid(uid: u32) -> c_int;
    fn prctl(option: c_int, ...) -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn write(fd: c_int, buf: *const c_void, n: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

/// The steps of [`confine`], so that a failure can say which one it was: the child can
/// hand its parent one number only, so it is `step * STEP + errno`.
const STEPS: [&str; 7] = [
    "start the program",
    "start a new session",
    "drop root for the user nobody",
    "create the user, mount and network namespaces",
    "write the user and group maps",
    "make every mount read-only",
    "set no_new_privs",
];
const STEP: i32 = 1000;

fn step(n: i32, rc: c_long) -> io::Result<()> {
    if rc < 0 {
        let errno = io::Error::last_os_error().raw_os_error().unwrap_or(0);
        return Err(io::Error::from_raw_os_error(n * STEP + errno));
    }
    Ok(())
}

/// Why a spawn failed, in words: the step of [`confine`] and the system's message.
fn explain(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(code) if code >= STEP && ((code / STEP) as usize) < STEPS.len() => {
            format!("cannot {}: {}", STEPS[(code / STEP) as usize], io::Error::from_raw_os_error(code % STEP))
        }
        _ => format!("cannot {}: {e}", STEPS[0]),
    }
}

/// Write `text` to a file of /proc. No allocation: this runs between fork and exec.
unsafe fn put(n: i32, path: &CStr, text: &[u8]) -> io::Result<()> {
    let fd = open(path.as_ptr(), O_WRONLY);
    step(n, fd as c_long)?;
    let done = write(fd, text.as_ptr().cast(), text.len());
    let result = step(n, if done == text.len() as isize { 0 } else { -1 });
    close(fd);
    result
}

/// `"<id> <id> 1"`: this one id, under its own number, and no other.
fn id_map(id: u32, buf: &mut [u8; 32]) -> &[u8] {
    let mut digits = [0u8; 10];
    let (mut n, mut len) = (id, 0);
    loop {
        digits[len] = b'0' + (n % 10) as u8;
        len += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let mut at = 0;
    for _ in 0..2 {
        for i in (0..len).rev() {
            buf[at] = digits[i];
            at += 1;
        }
        buf[at] = b' ';
        at += 1;
    }
    buf[at] = b'1';
    &buf[..at + 1]
}

/// Runs in the forked child, before exec: build the sandbox around this process or fail.
/// Only system calls, no allocation and no lock.
fn confine() -> io::Result<()> {
    // SAFETY: plain system calls on this (single-threaded, just forked) process; the
    // pointers are to constants and to locals that outlive the calls.
    unsafe {
        step(1, setsid() as c_long)?;
        if geteuid() == 0 {
            step(2, setgroups(0, std::ptr::null()) as c_long)?;
            step(2, setgid(NOBODY) as c_long)?;
            step(2, setuid(NOBODY) as c_long)?;
            // A process that changed its ids is no longer "dumpable", and with that it
            // loses the right to write its own id maps below.
            step(2, prctl(PR_SET_DUMPABLE, 1 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) as c_long)?;
        }
        let (uid, gid) = (geteuid(), getegid());
        step(3, unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWNET | CLONE_NEWIPC | CLONE_NEWUTS) as c_long)?;
        let mut buf = [0u8; 32];
        put(4, c"/proc/self/setgroups", b"deny")?;
        put(4, c"/proc/self/uid_map", id_map(uid, &mut buf))?;
        put(4, c"/proc/self/gid_map", id_map(gid, &mut buf))?;
        let attr = MountAttr { attr_set: MOUNT_ATTR_RDONLY, attr_clr: 0, propagation: 0, userns_fd: 0 };
        let size = std::mem::size_of::<MountAttr>();
        // Every argument as a `long`: that is how the C library reads them.
        step(5, syscall(SYS_MOUNT_SETATTR, AT_FDCWD as c_long, c"/".as_ptr(), AT_RECURSIVE as c_long, &attr as *const MountAttr, size as c_long))?;
        step(6, prctl(PR_SET_NO_NEW_PRIVS, 1 as c_ulong, 0 as c_ulong, 0 as c_ulong, 0 as c_ulong) as c_long)?;
    }
    Ok(())
}

struct Sink {
    data: Mutex<Vec<u8>>,
    done: AtomicBool,
}

/// Read a stream to its end on a thread, keeping the first `OUTPUT_CAP` bytes.
fn drain(mut r: impl Read + Send + 'static) -> Arc<Sink> {
    let sink = Arc::new(Sink { data: Mutex::new(Vec::new()), done: AtomicBool::new(false) });
    let s = sink.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut d = s.data.lock().unwrap_or_else(|e| e.into_inner());
                    let room = OUTPUT_CAP.saturating_sub(d.len());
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

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// It ended by itself: its stdout and stderr, each cut at [`OUTPUT_CAP`].
    Ended { stdout: Vec<u8>, stderr: Vec<u8> },
    /// Still running after [`TIMEOUT`]: killed, its output dropped.
    TimedOut,
    /// It was not started; the text says why.
    NotRun(String),
}

/// Start `program` with the arguments `args` inside the sandbox and wait for it.
fn run(program: &Path, args: &[&str]) -> Outcome {
    let mut c = Command::new(program);
    c.args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .env("HOME", "/")
        .env("LANG", "C")
        .env("LC_ALL", "C")
        .env("TERM", "dumb")
        .env("NO_COLOR", "1")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // SAFETY: `confine` makes system calls only (see there). If it fails the program is
    // not executed and `spawn` returns the error.
    unsafe {
        c.pre_exec(confine);
    }
    let mut child: Child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return Outcome::NotRun(explain(&e)),
    };
    let out = drain(child.stdout.take().expect("piped"));
    let err = drain(child.stderr.take().expect("piped"));
    let deadline = Instant::now() + TIMEOUT;
    let mut pause = Duration::from_micros(200);
    let mut exited: Option<Instant> = None;
    loop {
        if exited.is_none() {
            match child.try_wait() {
                Ok(None) => {}
                // Reaped, or lost: either way it is not ours to signal any more.
                Ok(Some(_)) | Err(_) => exited = Some(Instant::now()),
            }
        }
        if let Some(at) = exited {
            // The streams normally end with the program. If something it started keeps
            // a pipe open, a short wait is enough: keep what was read.
            let read = out.done.load(Ordering::SeqCst) && err.done.load(Ordering::SeqCst);
            if read || at.elapsed() >= LINGER {
                return Outcome::Ended { stdout: take(&out), stderr: take(&err) };
            }
        } else if Instant::now() >= deadline {
            // Its session is its process group (`setsid` in `confine`), and it is not
            // reaped yet, so the pid is still its own.
            // SAFETY: plain system call.
            unsafe { kill(-(child.id() as c_int), SIGKILL) };
            let _ = child.wait();
            return Outcome::TimedOut;
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(5));
    }
}

/// Run `<program> --help` in the sandbox. `program` is an absolute path.
pub fn help(program: &Path) -> Outcome {
    run(program, &["--help"])
}

/// Can this process build the sandbox, and does it hold? This binary is started inside it
/// and reports what it sees ([`probe_inside`]). `Err` is the reason, in words.
pub fn probe() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    match run(&exe, &PROBE_ARGS) {
        Outcome::Ended { stdout, .. } if stdout == b"ok\n" => Ok(()),
        Outcome::Ended { stdout, stderr } => {
            let said = String::from_utf8_lossy(if stdout.is_empty() { &stderr } else { &stdout }).trim().to_string();
            Err(format!("the sandbox does not hold: {}", if said.is_empty() { "the check printed nothing" } else { &said }))
        }
        Outcome::TimedOut => Err("the sandbox check did not end".into()),
        Outcome::NotRun(why) => Err(why),
    }
}

/// What a process inside the sandbox must see. Prints `ok`, or what is wrong, and returns
/// the exit code. Run by [`probe`] through the hidden arguments [`PROBE_ARGS`].
pub fn probe_inside() -> u8 {
    match inside() {
        Ok(()) => {
            println!("ok");
            0
        }
        Err(why) => {
            println!("{why}");
            1
        }
    }
}

fn inside() -> Result<(), String> {
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("cannot read {p}: {e}"));
    // SAFETY: plain system call.
    let uid = unsafe { geteuid() };
    if uid == 0 {
        return Err("running as root".into());
    }
    // One id is mapped, the caller's: no other user of the system exists in here.
    let map = read("/proc/self/uid_map")?;
    let rows: Vec<Vec<&str>> = map.lines().map(|l| l.split_whitespace().collect()).collect();
    if rows.len() != 1 || rows[0].len() != 3 || rows[0][2] != "1" {
        return Err(format!("not in a user namespace of one id (uid_map: {})", map.trim()));
    }
    // No capability is left after the exec.
    let status = read("/proc/self/status")?;
    for set in ["CapEff:", "CapPrm:"] {
        let value = status.lines().find_map(|l| l.strip_prefix(set)).map(str::trim).unwrap_or("");
        if value.is_empty() || value.chars().any(|c| c != '0') {
            return Err(format!("capabilities are held ({set} {value})"));
        }
    }
    // Only the loopback interface.
    let net = read("/proc/self/net/dev")?;
    let other: Vec<&str> = net.lines().filter_map(|l| l.split_once(':')).map(|(name, _)| name.trim()).filter(|n| *n != "lo").collect();
    if !other.is_empty() {
        return Err(format!("network interfaces are visible: {}", other.join(" ")));
    }
    // Every mount is read-only (the sixth field of mountinfo holds the mount's own options).
    let mounts = read("/proc/self/mountinfo")?;
    for line in mounts.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        if fields.len() < 6 || !fields[5].split(',').any(|o| o == "ro") {
            return Err(format!("a mount is writable: {}", fields.get(4).unwrap_or(&"?")));
        }
    }
    // And the kernel agrees when a file is to be created.
    for dir in ["/tmp", "/dev/shm", "/run"] {
        let p = format!("{dir}/.vw-sandbox-probe-{}", std::process::id());
        match std::fs::File::create(&p) {
            Ok(_) => {
                let _ = std::fs::remove_file(&p);
                return Err(format!("a file could be created in {dir}"));
            }
            Err(e) if e.raw_os_error() == Some(EROFS) || e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("creating a file in {dir} failed with something else than a read-only file system: {e}")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_map_maps_one_id_to_itself() {
        let mut buf = [0u8; 32];
        assert_eq!(id_map(0, &mut buf), b"0 0 1");
        assert_eq!(id_map(1000, &mut buf), b"1000 1000 1");
        assert_eq!(id_map(u32::MAX, &mut buf), b"4294967295 4294967295 1");
    }

    #[test]
    fn a_failed_step_is_named() {
        let e = io::Error::from_raw_os_error(3 * STEP + 1);
        assert!(explain(&e).starts_with("cannot create the user, mount and network namespaces: "), "{}", explain(&e));
        let e = io::Error::from_raw_os_error(2);
        assert!(explain(&e).starts_with("cannot start the program: "), "{}", explain(&e));
    }
}
