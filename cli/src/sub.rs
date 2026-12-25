//! Running another program for its output, with a limit on how much of it is kept and on
//! how long it may take (`vendor`: the download of a signing key; `agent`: the agent's own
//! version and login state).
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Runs `c` to its end with no stdin, and returns whether it succeeded and the first `max`
/// bytes of its stdout (one more than `max` if there was more: the caller can tell). `None`
/// if it could not be started, or had not ended after `timeout` and was killed. Its stderr
/// goes where `c` says; set it before the call.
pub fn capture(c: &mut Command, max: usize, timeout: Duration) -> Option<(bool, Vec<u8>)> {
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(max as u64 + 1).read_to_end(&mut buf);
        // The rest is read and dropped, so that the program never waits on a full pipe.
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    status.map(|s| (s.success(), out))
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
}
