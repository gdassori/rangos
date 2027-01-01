//! Running another program for its output, with a limit on how much of it is kept and on
//! how long the whole of it may take (`vendor`: the download of a signing key; `agent`: the
//! agent's own version and login state, and its answer to one prompt; `pkg`: the start
//! check after an install), or for its status alone, with the same limit on its time
//! (`mise`: a download into a file).
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// After the program has ended, the end of its output is waited for this long at most.
/// What the program itself wrote is in the pipe by then and takes no time to read; only
/// another process that still holds the pipe open can keep it from ending.
const DRAIN: Duration = Duration::from_secs(1);

/// `c` gets a SIGTERM when this process ends, however it ends.
pub fn ends_with_us(c: &mut Command) {
    extern "C" {
        fn prctl(option: std::ffi::c_int, ...) -> std::ffi::c_int;
    }
    const PR_SET_PDEATHSIG: std::ffi::c_int = 1;
    const SIGTERM: std::ffi::c_ulong = 15;
    // SAFETY: prctl is a plain system call, safe between fork and exec.
    unsafe {
        c.pre_exec(|| {
            prctl(PR_SET_PDEATHSIG, SIGTERM);
            Ok(())
        });
    }
}

/// How long the start of a program whose file is busy is tried again.
const BUSY: Duration = Duration::from_secs(2);

/// Starts `c`. A program file that any process holds open for writing cannot be started
/// ("Text file busy"), and a file this process has written and closed can still be held
/// for a moment by a child another thread is starting: until that child runs its own
/// program it has every file this process had open. That start is tried again, for `BUSY`
/// at most and never past `deadline`; any other failure is final.
fn spawn(c: &mut Command, deadline: Instant) -> Option<Child> {
    const ETXTBSY: i32 = 26;
    let give_up = deadline.min(Instant::now() + BUSY);
    loop {
        match c.spawn() {
            Ok(child) => return Some(child),
            Err(e) if e.raw_os_error() == Some(ETXTBSY) && Instant::now() < give_up => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => return None,
        }
    }
}

/// Runs `c` with no stdin, and returns whether it succeeded and the first `max` bytes of
/// its stdout (one more than `max` if there was more: the caller can tell). `None` if it
/// could not be started, or if the whole of this - the program's run and the reading of
/// its output to the end - was not over after `timeout`: the call never lasts longer.
/// Its stderr goes where `c` says; set it before the call.
///
/// A program still running at that time is killed. A process it started and left behind
/// is not: when such a one keeps stdout open after the program has ended, the output read
/// until then (`DRAIN` at most after the end) is returned with the program's own status,
/// and that process is left to itself. It holds nothing of the caller's but the pipe.
pub fn capture(c: &mut Command, max: usize, timeout: Duration) -> Option<(bool, Vec<u8>)> {
    capture_fed(c, None, max, timeout)
}

/// `capture`, with `input` as the program's stdin: all of it is written, then the pipe is
/// closed (`rang agent ask` with a prompt that goes to the agent that way). The writing
/// is never waited for: a program that does not read its input ends as any other, and
/// the rest of the input goes nowhere.
pub fn capture_fed(c: &mut Command, input: Option<Vec<u8>>, max: usize, timeout: Duration) -> Option<(bool, Vec<u8>)> {
    capture_exit(c, input, max, timeout).map(|(status, out)| (status.success(), out))
}

/// `capture_fed`, with the status as it is: for a program that says something by it.
pub fn capture_exit(c: &mut Command, input: Option<Vec<u8>>, max: usize, timeout: Duration) -> Option<(ExitStatus, Vec<u8>)> {
    let deadline = Instant::now() + timeout;
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = spawn(c.stdin(stdin).stdout(Stdio::piped()), deadline)?;
    if let (Some(input), Some(mut to)) = (input, child.stdin.take()) {
        // Dropping the pipe at the end is what the program reads as the end of its input.
        std::thread::spawn(move || {
            let _ = to.write_all(&input);
        });
    }
    let mut stdout = child.stdout.take()?;
    let kept = Arc::new(Mutex::new(Vec::new()));
    let (ended, end) = mpsc::channel::<()>();
    let into = Arc::clone(&kept);
    // The reader is never waited for without a limit: if the pipe stays open it is left
    // behind, blocked in its read, and ends with this process.
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) => break,
                // More than is kept is read and dropped: the program never waits on a full pipe.
                Ok(n) => {
                    if let Ok(mut kept) = into.lock() {
                        let room = (max + 1).saturating_sub(kept.len());
                        kept.extend_from_slice(&buf[..n.min(room)]);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = ended.send(());
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if end.recv_timeout(left.min(DRAIN)).is_err() && left < DRAIN {
        // The time was up before the output could be known to be whole.
        return None;
    }
    let out = kept.lock().map(|mut k| std::mem::take(&mut *k)).unwrap_or_default();
    Some((status, out))
}

/// Runs `c` with no stdin and returns whether it succeeded. Its stdout and stderr go where
/// `c` says; set them before the call. `None` if it could not be started or was not over
/// after `timeout`: it is killed then, and the call never lasts longer.
pub fn status(c: &mut Command, timeout: Duration) -> Option<bool> {
    status_while(c, timeout, &mut |_| true)
}

/// `status`, for a program that may take long as long as it gets on: `goes_on` is asked again
/// and again, with the program's process id, and the program is killed when it says no.
pub fn status_while(c: &mut Command, timeout: Duration, goes_on: &mut dyn FnMut(u32) -> bool) -> Option<bool> {
    let deadline = Instant::now() + timeout;
    let mut child = spawn(c.stdin(Stdio::null()), deadline)?;
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return Some(s.success()),
            Ok(None) if Instant::now() < deadline && goes_on(child.id()) => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.args(["-c", script]).stderr(Stdio::null());
        c
    }

    #[test]
    fn output_and_status_are_returned() {
        assert_eq!(capture(&mut sh("printf abc"), 16, Duration::from_secs(20)), Some((true, b"abc".to_vec())));
        assert_eq!(capture(&mut sh("printf abc; exit 3"), 16, Duration::from_secs(20)), Some((false, b"abc".to_vec())));
        assert_eq!(capture(&mut sh("cat"), 16, Duration::from_secs(20)), Some((true, Vec::new())));
    }

    #[test]
    fn input_is_written_to_the_program_and_then_ended() {
        let fed = |script: &str, input: &[u8]| capture_fed(&mut sh(script), Some(input.to_vec()), 1 << 20, Duration::from_secs(20));
        assert_eq!(fed("cat", b"a b\n-c $(d)\n"), Some((true, b"a b\n-c $(d)\n".to_vec())));
        assert_eq!(fed("cat", b""), Some((true, Vec::new())));
        // more than a pipe holds, to a program that reads all of it
        let big = vec![b'x'; 300_000];
        assert_eq!(fed("wc -c | tr -d ' '", &big), Some((true, b"300000\n".to_vec())));
        // and to one that reads none of it: it ends, and so does the call
        let t = Instant::now();
        assert_eq!(fed("printf done", &big), Some((true, b"done".to_vec())));
        assert!(t.elapsed() < Duration::from_secs(10), "took {:?}", t.elapsed());
    }

    #[test]
    fn more_output_than_the_limit_is_cut_one_byte_past_it() {
        let got = capture(&mut sh("head -c 300000 /dev/zero"), 100, Duration::from_secs(20));
        assert_eq!(got.map(|(ok, out)| (ok, out.len())), Some((true, 101)));
    }

    #[test]
    fn a_program_that_does_not_end_is_killed() {
        let start = Instant::now();
        assert_eq!(capture(&mut sh("exec sleep 30"), 16, Duration::from_millis(200)), None);
        assert!(start.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_program_that_is_not_there_gives_nothing() {
        assert_eq!(capture(&mut Command::new("/nonexistent/program"), 16, Duration::from_secs(1)), None);
    }

    #[test]
    fn a_process_left_behind_with_the_pipe_open_does_not_hold_the_call() {
        // The program ends at once; the sleeper it started keeps stdout open for 5 s.
        let t = Instant::now();
        let got = capture(&mut sh("printf abc; sleep 5 & exit 0"), 16, Duration::from_secs(3));
        assert_eq!(got, Some((true, b"abc".to_vec())));
        assert!(t.elapsed() < Duration::from_secs(3), "took {:?}", t.elapsed());
        // The program's own status is the one returned.
        let got = capture(&mut sh("sleep 5 & exit 4"), 16, Duration::from_secs(3));
        assert_eq!(got, Some((false, Vec::new())));
        // With less time than the wait for the end of the output takes, the call fails,
        // within its time: it does not return output it cannot know to be whole.
        let t = Instant::now();
        assert_eq!(capture(&mut sh("printf abc; sleep 5 & exit 0"), 16, Duration::from_millis(400)), None);
        assert!(t.elapsed() < Duration::from_secs(1), "took {:?}", t.elapsed());
    }

    #[test]
    fn a_program_that_ends_late_is_killed_at_the_time_limit_whoever_holds_the_pipe() {
        let t = Instant::now();
        assert_eq!(capture(&mut sh("sleep 5 & sleep 5"), 16, Duration::from_millis(300)), None);
        assert!(t.elapsed() < Duration::from_secs(2), "took {:?}", t.elapsed());
    }

    #[test]
    fn the_status_alone_is_returned_within_the_time_limit() {
        let quiet = |script: &str| {
            let mut c = sh(script);
            c.stdout(Stdio::null());
            c
        };
        assert_eq!(status(&mut quiet("exit 0"), Duration::from_secs(20)), Some(true));
        assert_eq!(status(&mut quiet("exit 3"), Duration::from_secs(20)), Some(false));
        assert_eq!(status(Command::new("/nonexistent/program").stdout(Stdio::null()), Duration::from_secs(1)), None);
        let t = Instant::now();
        assert_eq!(status(&mut quiet("exec sleep 30"), Duration::from_millis(200)), None);
        // ... or when it does not get on any more.
        let mut asked = 0;
        assert_eq!(status_while(&mut quiet("exec sleep 30"), Duration::from_secs(20), &mut |pid| { asked += 1; pid > 0 && asked < 5 }), None);
        assert!(t.elapsed() < Duration::from_secs(10), "took {:?}", t.elapsed());
    }

    #[test]
    fn a_program_whose_file_is_busy_for_a_moment_is_started_all_the_same() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("sub-busy-test-{}", std::process::id()));
        std::fs::write(&path, "#!/bin/sh\nprintf started\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Held open for writing for a moment, as a child being started by another thread
        // holds it.
        let held = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        // A kernel that starts such a file all the same has nothing to try again.
        match Command::new(&path).stdout(Stdio::null()).spawn() {
            Err(e) if e.raw_os_error() == Some(26) => {}
            other => {
                if let Ok(mut child) = other {
                    let _ = child.wait();
                }
                let _ = std::fs::remove_file(&path);
                eprintln!("this kernel does not refuse to start a file that is open for writing: nothing to test");
                return;
            }
        }
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let t = Instant::now();
        assert_eq!(capture(&mut Command::new(&path), 16, Duration::from_secs(20)), Some((true, b"started".to_vec())));
        assert!(t.elapsed() >= Duration::from_millis(250), "started while the file was held: {:?}", t.elapsed());
        release.join().unwrap();
        // Held for good: the start is given up, well within the time limit of the call.
        let held = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        let t = Instant::now();
        assert_eq!(status(Command::new(&path).stdout(Stdio::null()), Duration::from_secs(20)), None);
        assert!(t.elapsed() < Duration::from_secs(10), "took {:?}", t.elapsed());
        // ... and at the limit of the call when that comes first.
        let t = Instant::now();
        assert_eq!(capture(&mut Command::new(&path), 16, Duration::from_millis(100)), None);
        assert!(t.elapsed() < Duration::from_secs(1), "took {:?}", t.elapsed());
        drop(held);
        let _ = std::fs::remove_file(&path);
    }
}
