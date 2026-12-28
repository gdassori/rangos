//! The client of the approval broker (D07.9, D06.8): an action with the modifier `root` is not
//! run by the view. It goes to `os-privd` as `exec` with the argv it has, the person answers on
//! console 12, and the daemon runs it. Nothing here is trusted by the other side.
use crate::exec::{Output, Status};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

pub const SOCKET: &str = "/run/os/priv.sock";

/// Hands `argv` to the broker and waits for the end, without a limit of its own: the broker has
/// one for the question, and what runs as root is not stopped by leaving. `from` is what the
/// question shows as the asker's own words. `said` gets each line on how far it is. Of each
/// stream the first `cap` bytes are kept. `Status::Refused` only when it is certain that it was not
/// run, `Lost` and `Unknown` when the broker ended before it said how it ended.
pub fn run(socket: &Path, from: &str, argv: &[String], cap: usize, said: &mut dyn FnMut(String)) -> Output {
    let mut out = Output { status: Status::Timeout, stdout: vec![], stderr: vec![] };
    out.status = ask(socket, from, argv, cap, said, &mut out).unwrap_or_else(Status::Refused);
    out
}

fn ask(
    socket: &Path,
    from: &str,
    argv: &[String],
    cap: usize,
    said: &mut dyn FnMut(String),
    out: &mut Output,
) -> Result<Status, String> {
    // The parts of a message end with NUL: one inside would make two arguments of one.
    if argv.iter().any(|a| a.contains('\0')) {
        return Err("an argument contains NUL".into());
    }
    let mut broker = UnixStream::connect(socket).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => "no broker".to_string(),
        ErrorKind::PermissionDenied => "only an account of the group wheel can ask".into(),
        _ => format!("no broker: {e}"),
    })?;
    let body: String = ["exec", from].into_iter().chain(argv.iter().map(String::as_str)).flat_map(|p| [p, "\0"]).collect();
    // Of a message that is too long the broker does not read all, and says so: read on. It never
    // runs one that it has not whole.
    let sent = broker.write_all(&[&(body.len() as u32).to_be_bytes(), body.as_bytes()].concat()).is_ok();
    // It starts the command before it says so: with the request there and no word of a start, a
    // refusal is only what it says itself, to the end.
    let (mut started, mut why) = (false, None);
    loop {
        let (mut head, mut bytes) = ([0u8; 5], vec![]);
        let whole = broker.read_exact(&mut head).and_then(|()| {
            bytes.resize(u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize, 0);
            broker.read_exact(&mut bytes)
        });
        match (whole, head[0]) {
            (Err(_), _) if !sent => return Err("the broker went away".into()),
            (Err(_), _) => return Ok(if started { Status::Lost } else { Status::Unknown }),
            (_, b'm') => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                why = Some(text.clone());
                said(text);
            }
            (_, b'r') => {
                started = true;
                said("running as root".into());
            }
            (_, kind @ (b'o' | b'e')) => {
                let to = if kind == b'o' { &mut out.stdout } else { &mut out.stderr };
                to.extend_from_slice(&bytes[..bytes.len().min(cap.saturating_sub(to.len()))]);
            }
            (_, b'x') => match (bytes[..].first(), why) {
                (Some(code), _) if started => return Ok(Status::Exit(i32::from(*code))),
                (Some(_), Some(why)) => return Err(why),
                _ => return Ok(if started { Status::Lost } else { Status::Unknown }),
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::thread::JoinHandle;

    /// A broker for one request: answers with `frames` and returns the parts it was sent.
    fn broker(name: &str, frames: &[(u8, &str)]) -> (PathBuf, JoinHandle<Vec<String>>) {
        answers(name, frames.iter().flat_map(|(k, t)| [&[*k][..], &(t.len() as u32).to_be_bytes(), t.as_bytes()].concat()).collect())
    }

    /// The same, with an answer that may be cut.
    fn answers(name: &str, answer: Vec<u8>) -> (PathBuf, JoinHandle<Vec<String>>) {
        let path = std::env::temp_dir().join(format!("vw-broker-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || {
            let mut c = l.accept().unwrap().0;
            let mut len = [0; 4];
            c.read_exact(&mut len).unwrap();
            let mut body = vec![0; u32::from_be_bytes(len) as usize];
            c.read_exact(&mut body).unwrap();
            c.write_all(&answer).unwrap();
            String::from_utf8(body).unwrap().strip_suffix('\0').unwrap().split('\0').map(String::from).collect()
        });
        (path, t)
    }

    fn words(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_argv_goes_as_it_is_and_the_end_comes_back() {
        let argv = words(&["rc-service", "--", "x; touch /tmp/pwn", "", "--now"]);
        let (path, t) = broker("ends", &[(b'm', "waiting"), (b'r', ""), (b'o', "0123456789"), (b'o', "x"), (b'e', "no\n"), (b'x', "\u{3}")]);
        let mut said = vec![];
        let o = run(&path, "view sha256=00 /x.view", &argv, 8, &mut |s| said.push(s));
        // 3 from the command is its own status, not the broker's no.
        assert_eq!(o, Output { status: Status::Exit(3), stdout: b"01234567".to_vec(), stderr: b"no\n".to_vec() });
        assert_eq!(said, ["waiting", "running as root"]);
        assert_eq!(t.join().unwrap(), [words(&["exec", "view sha256=00 /x.view"]), argv].concat());
    }

    /// It is started before the broker says so: without its whole word nobody knows, and "not run"
    /// would have the person do it a second time.
    #[test]
    fn not_run_is_only_what_is_certain() {
        const UNKNOWN: &str = "not known whether it ran: look before you do it again";
        const LOST: &str = "the broker went away, the command may still run";
        let mut wrong = vec![];
        for (name, sent, want) in [
            ("nothing", &b""[..], UNKNOWN),
            ("waiting", b"m\0\0\0\x07waiting", UNKNOWN),
            ("cut-head", b"m\0\0\0\x06deniedx\0\0", UNKNOWN),
            ("cut-refusal", b"m\0\0\0\x06den", UNKNOWN),
            ("cut-end", b"m\0\0\0\x06deniedx\0\0\0\x01", UNKNOWN),
            ("empty-end", b"m\0\0\0\x06deniedx\0\0\0\0", UNKNOWN),
            ("end-alone", b"x\0\0\0\x01\x03", UNKNOWN),
            ("cut-start", b"m\0\0\0\x07waitingr\0\0", UNKNOWN),
            ("started", b"r\0\0\0\0", LOST),
            ("started-cut-end", b"r\0\0\0\0x\0\0\0\x01", LOST),
            ("started-empty-end", b"r\0\0\0\0x\0\0\0\0", LOST),
            ("refused", b"m\0\0\0\x06deniedx\0\0\0\x01\x03", "not run: denied"),
        ] {
            let (path, t) = answers(name, sent.to_vec());
            let is = run(&path, "", &words(&["id"]), 9, &mut |_| {}).status.to_string();
            if is != want {
                wrong.push(format!("{name}: {is}"));
            }
            t.join().unwrap();
            std::fs::remove_file(&path).unwrap();
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A request that is not there whole is never run (`receive` in cli/src/privd.rs).
    #[test]
    fn a_request_that_was_cut_was_not_run() {
        let path = std::env::temp_dir().join(format!("vw-broker-{}-cut", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        let t = std::thread::spawn(move || drop(l.accept().unwrap()));
        let long = "x".repeat(8 << 20); // more than a socket holds
        assert_eq!(run(&path, "", &words(&["id", &long]), 9, &mut |_| {}).status.to_string(), "not run: the broker went away");
        t.join().unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn what_was_not_run_says_why() {
        for (name, frames, want) in [
            ("denied", &[(b'm', "waiting"), (b'm', "denied"), (b'x', "\u{3}")][..], "not run: denied"),
            ("silence", &[(b'm', "waiting"), (b'm', "no answer in 120 s"), (b'x', "\u{3}")], "not run: no answer in 120 s"),
        ] {
            let (path, t) = broker(name, frames);
            assert_eq!(run(&path, "", &words(&["id"]), 9, &mut |_| {}).status.to_string(), want);
            // Its end closes the socket and leaves the name: nobody listens there any more, once a
            // child that another test starts at this moment has let go of its copy of it.
            t.join().unwrap();
            while UnixStream::connect(&path).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(run(&path, "", &words(&["id"]), 9, &mut |_| {}).status.to_string(), "not run: no broker");
            std::fs::remove_file(&path).unwrap();
            assert_eq!(run(&path, "", &words(&["id"]), 9, &mut |_| {}).status.to_string(), "not run: no broker");
        }
        let o = run(Path::new("/nonexistent"), "", &words(&["id", "a\0b"]), 9, &mut |_| {});
        assert_eq!(o.status, Status::Refused("an argument contains NUL".into()));
    }
}
