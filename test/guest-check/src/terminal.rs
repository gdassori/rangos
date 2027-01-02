//! A program at a terminal of its own, and a person who answers what it asks.
use crate::machine::Ended;
use std::ffi::{c_char, c_int, c_ulong, CStr};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::Command;

extern "C" {
    fn posix_openpt(flags: c_int) -> c_int;
    fn grantpt(fd: c_int) -> c_int;
    fn unlockpt(fd: c_int) -> c_int;
    fn ptsname(fd: c_int) -> *const c_char;
    fn setsid() -> c_int;
    fn ioctl(fd: c_int, request: c_int, ...) -> c_int;
}
const O_RDWR: c_int = 2;
const O_NOCTTY: c_int = 0o400;
const TIOCSCTTY: c_int = 0x540E;

/// The two ends of a new terminal: the person's, and the one of the program.
fn pair() -> std::io::Result<(File, File)> {
    // SAFETY: a new descriptor gets one owner; the name is copied before another call changes it.
    unsafe {
        let fd = posix_openpt(O_RDWR | O_NOCTTY);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let person = File::from_raw_fd(fd);
        if grantpt(fd) < 0 || unlockpt(fd) < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let name = ptsname(fd);
        if name.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
        Ok((person, File::options().read(true).write(true).open(name)?))
    }
}

/// Runs it to its end. Each question is waited for in turn, and answered once; what the terminal
/// showed is `said`.
pub fn talk(argv: &[&str], answers: &[(&str, &str)]) -> Result<Ended, String> {
    let told = |e: std::io::Error| format!("{}: {e}", argv[0]);
    let (mut person, program) = pair().map_err(told)?;
    let end = || program.try_clone().map_err(told);
    let mut command = Command::new(argv[0]);
    command.args(&argv[1..]).stdin(end()?).stdout(end()?).stderr(end()?);
    let own = end()?;
    // SAFETY: two system calls between fork and exec, on a descriptor the child has.
    unsafe {
        command.pre_exec(move || {
            if setsid() < 0 || ioctl(own.as_raw_fd(), TIOCSCTTY, 0 as c_ulong) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(told)?;
    // The program has the last of its ends now: when it is gone there is nothing more to read.
    drop((command, program));
    let (mut said, mut from, mut part) = (Vec::new(), 0, [0; 4096]);
    let mut answers = answers.iter();
    let mut next = answers.next();
    while let Ok(n @ 1..) = person.read(&mut part) {
        said.extend_from_slice(&part[..n]);
        while let Some((asks, answer)) = next {
            // The whole question: a name can stand between its first words and its end.
            let new = &said[from..];
            if !new.ends_with(b": ") || !new.windows(asks.len()).any(|w| w == asks.as_bytes()) {
                break;
            }
            from = said.len();
            person.write_all(format!("{answer}\n").as_bytes()).map_err(told)?;
            next = answers.next();
        }
    }
    let status = child.wait().map_err(told)?;
    let code = if status.signal().is_some() { None } else { status.code() };
    Ok(Ended { code, said: String::from_utf8_lossy(&said).replace('\r', "") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_question_gets_its_answer_and_a_hidden_one_is_not_shown() {
        let script = "test -t 0 || exit 9; printf 'Username for x: '; read -r a < /dev/tty; stty -echo; printf 'Password for x: '; read -r b; stty echo; echo; printf 'Type yes: '; read -r c; echo \"[$a ${#b} $c]\"; exit 4";
        let ended = talk(&["sh", "-c", script], &[("Username for ", "me"), ("Password for ", "hidden"), ("Type yes: ", "y")]).unwrap();
        assert_eq!(ended.code, Some(4), "{}", ended.said);
        assert!(ended.said.ends_with("[me 6 y]\n"), "{}", ended.said);
        assert!(!ended.said.contains("hidden"));
    }
}
