//! The machine from inside: its keyboard, its consoles, and programs of the account.
//!
//! The keyboard is the real one of the machine, not a device made here: QEMU's monitor listens on
//! the other side of the network card (`GUEST_CHECK` of test/qemu.py) and presses its keys. A
//! machine without a network card has it on its second serial port instead (`KEYS_BY_SERIAL`).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// QEMU's own network gives the host this address.
const MONITOR: &str = "10.0.2.2:4445";
const SERIAL: &str = "/dev/ttyS1";

pub struct Machine {
    pub account: String,
    slow: f64,
    /// QEMU's monitor, once a key was pressed.
    monitor: Option<Monitor>,
}

/// How a program of the account ended.
pub struct Ended {
    /// `None`: by a signal.
    pub code: Option<i32>,
    pub said: String,
}

impl Ended {
    fn of(out: &Output) -> Ended {
        Ended { code: out.status.code(), said: format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)) }
    }

    pub fn told(&self) -> String {
        let code = self.code.map_or("by a signal".to_string(), |c| c.to_string());
        format!("exit status: {code}\n{}", self.said)
    }

    /// It was told no, or was killed: in no case did the request run.
    pub fn refused(&self) -> bool {
        self.code != Some(0) && !self.said.contains("uid=0")
    }
}

/// What a console shows.
pub struct Screen {
    /// Whether the text that was waited for is there.
    pub came: bool,
    /// The console in front, like `tty12`.
    pub front: String,
    pub text: String,
}

impl Screen {
    pub fn told(&self) -> String {
        format!("in front: {}\n{}", self.front, self.text)
    }
}

pub fn front() -> String {
    std::fs::read_to_string("/sys/class/tty/tty0/active").unwrap_or_default().trim().to_string()
}

/// The lines of /dev/vcsa<n>: the rows, the columns and the two numbers of the cursor, then a
/// character and its colour for each place.
fn lines(vcsa: &[u8]) -> String {
    let (Some(&cols), Some(cells)) = (vcsa.get(1), vcsa.get(4..)) else { return String::new() };
    let chars: Vec<char> = cells.iter().step_by(2).map(|&c| if (b' '..=b'~').contains(&c) { c.into() } else { ' ' }).collect();
    let rows: Vec<String> = chars.chunks(usize::from(cols).max(1)).map(|r| r.iter().collect::<String>().trim_end().to_string()).collect();
    rows.join("\n").trim_end().to_string()
}

pub fn shown(console: u8) -> String {
    lines(&std::fs::read(format!("/dev/vcsa{console}")).unwrap_or_default())
}

/// QEMU's names of the keys that make one character.
fn keys(c: char) -> Result<Vec<String>, String> {
    let named = match c {
        'a'..='z' | '0'..='9' => return Ok(vec![c.to_string()]),
        'A'..='Z' => return Ok(vec!["shift".into(), c.to_ascii_lowercase().to_string()]),
        ' ' => "spc",
        '\n' => "ret",
        '\t' => "tab",
        '\x1b' => "esc",
        '-' => "minus",
        '/' => "slash",
        '\u{2191}' => "up",
        // Not which one: it can be of a password.
        _ => return Err("a character that has no key here".into()),
    };
    Ok(vec![named.into()])
}

fn press(keys: &[String]) -> String {
    let list: Vec<String> = keys.iter().map(|k| format!("{{\"type\":\"qcode\",\"data\":\"{k}\"}}")).collect();
    format!("{{\"execute\":\"send-key\",\"arguments\":{{\"hold-time\":40,\"keys\":[{}]}}}}", list.join(","))
}

/// What is said to it, and what it says.
struct Monitor {
    to: Box<dyn Write>,
    from: Box<dyn BufRead>,
    /// The number of the last question.
    asked: usize,
}

impl Monitor {
    fn new(patience: Duration) -> Result<Monitor, String> {
        let mut there = Self::by_network(patience).or_else(|net| Self::by_serial().map_err(|serial| format!("{MONITOR}: {net}; {serial}")))?;
        // The firmware writes on every serial port, and the monitor took that for commands: a byte
        // that is in no text ends whatever it still waits for the rest of.
        there.to.write_all(b"\xff").map_err(|e| format!("the monitor: {e}"))?;
        // On the serial port there is one connection for the life of the machine: an earlier run of
        // this program may have said it already.
        match tell(&mut there.to, &mut there.from, 0, "{\"execute\":\"qmp_capabilities\"}") {
            Err(said) if !said.contains("negotiation is already complete") => return Err(said),
            _ => {}
        }
        Ok(there)
    }

    fn by_network(patience: Duration) -> std::io::Result<Monitor> {
        let stream = TcpStream::connect(MONITOR)?;
        stream.set_read_timeout(Some(patience))?;
        Ok(Monitor { to: Box::new(stream.try_clone()?), from: Box::new(BufReader::new(stream)), asked: 0 })
    }

    /// What the monitor said before the port was open is lost, and nobody needs it: its greeting.
    fn by_serial() -> Result<Monitor, String> {
        let port = std::fs::File::options().read(true).write(true).open(SERIAL).map_err(|e| format!("{SERIAL}: {e}"))?;
        root(&["stty", "-F", SERIAL, "115200", "raw", "-echo"])?;
        let to = port.try_clone().map_err(|e| format!("{SERIAL}: {e}"))?;
        Ok(Monitor { to: Box::new(to), from: Box::new(BufReader::new(port)), asked: 0 })
    }
}

/// Says one thing to the monitor and waits for its answer, which has the number of the question;
/// events come in between, and errors about what was no question of ours.
fn tell(to: &mut impl Write, from: &mut impl BufRead, id: usize, command: &str) -> Result<(), String> {
    let rest = command.strip_prefix('{').ok_or("no command")?;
    to.write_all(format!("{{\"id\":{id},{rest}\n").as_bytes()).map_err(|e| format!("the monitor: {e}"))?;
    loop {
        let mut said = Vec::new();
        if from.read_until(b'\n', &mut said).map_err(|e| format!("the monitor: {e}"))? == 0 {
            return Err("the monitor has closed".into());
        }
        let said = String::from_utf8_lossy(&said);
        if !answers(&said, id) {
            continue;
        }
        return if said.contains("\"error\"") { Err(format!("the monitor: {said}")) } else { Ok(()) };
    }
}

fn answers(said: &str, id: usize) -> bool {
    ["}", ","].iter().any(|end| said.contains(&format!("\"id\": {id}{end}")))
}

/// Runs a command as root, without a terminal.
pub fn run(argv: &[&str]) -> Result<Ended, String> {
    let out = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", argv[0]))?;
    Ok(Ended::of(&out))
}

/// Runs a command as root, without a terminal, that has to succeed. What it printed on its standard output.
pub fn root(argv: &[&str]) -> Result<String, String> {
    let out = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", argv[0]))?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    Err(format!("{argv:?}: {}", Ended::of(&out).told()))
}

/// Switches the console, as long as nobody has locked it.
pub fn change(console: u8) -> Result<(), String> {
    root(&["timeout", "10", "chvt", &console.to_string()]).map(drop)
}

/// A program that reads a console, as the one of a window in front does: it counts what arrives,
/// and keeps none of it.
pub struct Reader(Arc<AtomicUsize>);

impl Reader {
    /// It reads until this program ends.
    pub fn on(console: u8) -> Result<Reader, String> {
        let path = format!("/dev/tty{console}");
        root(&["stty", "-F", &path, "raw", "-echo"])?;
        let mut tty = std::fs::File::open(&path).map_err(|e| format!("{path}: {e}"))?;
        // The settings of a console last only while it is open.
        root(&["stty", "-F", &path, "raw", "-echo"])?;
        let count = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&count);
        std::thread::spawn(move || {
            let mut key = [0];
            while tty.read(&mut key).is_ok_and(|n| n > 0) {
                counted.fetch_add(1, Ordering::SeqCst);
            }
        });
        Ok(Reader(count))
    }
}

impl Machine {
    pub fn new(account: &str, slow: f64) -> Machine {
        Machine { account: account.into(), slow, monitor: None }
    }

    /// So many seconds, or longer on a slow machine.
    pub fn secs(&self, n: f64) -> Duration {
        Duration::from_secs_f64(n * self.slow)
    }

    pub fn rest(&self, n: f64) {
        std::thread::sleep(self.secs(n));
    }

    /// Whether it holds within so many seconds.
    pub fn until(&self, secs: f64, mut holds: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + self.secs(secs);
        loop {
            if holds() {
                return true;
            }
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Types on the keyboard of the machine: into whatever is in front.
    pub fn types(&mut self, text: &str) -> Result<(), String> {
        for c in text.chars() {
            self.keys(&keys(c)?)?;
        }
        Ok(())
    }

    /// Keys at once, by QEMU's names.
    pub fn press(&mut self, names: &[&str]) -> Result<(), String> {
        self.keys(&names.iter().map(|n| n.to_string()).collect::<Vec<_>>())
    }

    fn keys(&mut self, together: &[String]) -> Result<(), String> {
        let monitor = match &mut self.monitor {
            Some(there) => there,
            none => none.insert(Monitor::new(Duration::from_secs_f64(20.0 * self.slow))?),
        };
        monitor.asked += 1;
        tell(&mut monitor.to, &mut monitor.from, monitor.asked, &press(together))?;
        self.rest(0.12);
        Ok(())
    }

    /// The keys that have arrived at the reader, once they had the time to.
    pub fn arrived(&self, reader: &Reader) -> usize {
        self.rest(1.0);
        reader.0.load(Ordering::SeqCst)
    }

    /// A console once `text` is on it.
    pub fn screen(&self, console: u8, text: &str, secs: f64) -> Screen {
        let came = self.until(secs, || shown(console).contains(text));
        Screen { came, front: front(), text: shown(console) }
    }

    /// Starts a program of the account that has no terminal.
    pub fn start(&self, command: &str) -> Result<Child, String> {
        Command::new("su")
            .args([&self.account, "-s", "/bin/sh", "-c", &format!("exec setsid {command}")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("su: {e}"))
    }

    /// Waits for its end. Longer than so many seconds is an error, and the end of it.
    pub fn end(&self, mut child: Child, secs: f64) -> Result<Ended, String> {
        let (out, err) = (Said::by(child.stdout.take()), Said::by(child.stderr.take()));
        if self.until(secs, || child.try_wait().is_ok_and(|s| s.is_some())) {
            let status = child.wait().map_err(|e| e.to_string())?;
            return Ok(Ended::of(&Output { status, stdout: out.all(), stderr: err.all() }));
        }
        let _ = child.kill();
        let _ = child.wait();
        let said = [out.so_far(), err.so_far()].concat();
        Err(format!("a program of the account does not end:\n{}", String::from_utf8_lossy(&said)))
    }
}

/// What a program says, read while it runs: a pipe takes 64 KiB, and then the program waits for a
/// reader instead of coming to its end (F170).
struct Said {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

impl Said {
    fn by(pipe: Option<impl Read + Send + 'static>) -> Said {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let to = Arc::clone(&bytes);
        let reader = std::thread::spawn(move || {
            let Some(mut pipe) = pipe else { return };
            let mut part = [0; 8192];
            while let Ok(n @ 1..) = pipe.read(&mut part) {
                to.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(&part[..n]);
            }
        });
        Said { bytes, reader }
    }

    /// Up to the end of the pipe.
    fn all(self) -> Vec<u8> {
        let Said { bytes, reader } = self;
        let _ = reader.join();
        let all = std::mem::take(&mut *bytes.lock().unwrap_or_else(PoisonError::into_inner));
        all
    }

    /// Without waiting: what the program has started can still hold the pipe.
    fn so_far(&self) -> Vec<u8> {
        self.bytes.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The password of the account, from the terminal. The question has the form of the one of doas,
/// which test/qemu.py answers: so the password is on no command line and in no file.
pub fn password() -> Result<String, String> {
    let tty = "/dev/tty";
    let open = std::fs::File::options().read(true).write(true).open(tty).map_err(|e| format!("{tty}: {e}"))?;
    root(&["stty", "-F", tty, "-echo"])?;
    let mut line = String::new();
    let read = (&open).write_all(b"doas (guest-check) password: ").and_then(|()| BufReader::new(&open).read_line(&mut line));
    root(&["stty", "-F", tty, "echo"])?;
    let _ = (&open).write_all(b"\n");
    read.map_err(|e| format!("{tty}: {e}"))?;
    let password = line.trim_end_matches('\n');
    // It is typed in two parts.
    if password.len() < 8 || !password.is_ascii() { Err("no password came that can be typed in two parts".into()) } else { Ok(password.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piped(script: &str) -> Child {
        Command::new("sh").args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
    }

    #[test]
    fn a_program_that_says_more_than_a_pipe_takes_comes_to_its_end() {
        let ended = Machine::new("nobody", 1.0).end(piped("head -c 300000 /dev/zero; head -c 200000 /dev/zero >&2; exit 3"), 20.0).unwrap();
        assert_eq!((ended.code, ended.said.len()), (Some(3), 500_000));
    }

    #[test]
    fn one_that_does_not_end_is_told_with_what_it_has_said() {
        let begun = Instant::now();
        let told = Machine::new("nobody", 1.0).end(piped("echo so far; sleep 20 & wait"), 1.0).map(|e| e.said).unwrap_err();
        assert!(told.contains("does not end") && told.contains("so far"), "{told}");
        assert!(begun.elapsed() < Duration::from_secs(15));
    }

    #[test]
    fn a_console_is_read_in_its_own_width() {
        let mut vcsa = vec![3, 4, 0, 0];
        for c in b"ab  \x01cd \0\0\0\0" {
            vcsa.extend([*c, 7]);
        }
        assert_eq!(lines(&vcsa), "ab\n cd");
        assert_eq!(lines(&[]), "");
        assert_eq!(lines(&[0, 0, 0, 0]), "");
    }

    #[test]
    fn every_key_has_its_name_and_an_unknown_one_is_not_told() {
        assert_eq!(keys('a').unwrap(), ["a"]);
        assert_eq!(keys('Q').unwrap(), ["shift", "q"]);
        assert_eq!(keys('\n').unwrap(), ["ret"]);
        assert!(!keys('~').unwrap_err().contains('~'));
        assert_eq!(
            press(&keys('Q').unwrap()),
            r#"{"execute":"send-key","arguments":{"hold-time":40,"keys":[{"type":"qcode","data":"shift"},{"type":"qcode","data":"q"}]}}"#
        );
    }

    #[test]
    fn the_answer_of_the_monitor_is_waited_for_past_its_events() {
        let mut from = "{\"QMP\": {}}\r\n{\"event\": \"RESUME\", \"data\": {\"return\": 1}}\r\n{\"error\": {\"desc\": \"stray\"}}\r\n{\"return\": {}, \"id\": 3}\r\nrest\r\n".as_bytes();
        let mut to = Vec::new();
        tell(&mut to, &mut from, 3, "{\"execute\":\"stop\"}").unwrap();
        assert_eq!(to, b"{\"id\":3,\"execute\":\"stop\"}\n");
        assert_eq!(from, b"rest\r\n", "no more is read than the answer");
        let mut error = "{\"error\": {\"class\": \"GenericError\"}, \"id\": 4}\r\n".as_bytes();
        assert!(tell(&mut to, &mut error, 4, "{}").unwrap_err().contains("GenericError"));
        assert!(tell(&mut to, &mut "{\"event\": \"RESUME\"}\r\n".as_bytes(), 5, "{}").is_err(), "it closed without an answer");
    }

    #[test]
    fn only_the_answer_to_a_question_is_one() {
        assert!(answers("{\"return\": {}, \"id\": 7}\r\n", 7) && answers("{\"id\": 7, \"error\": {}}", 7));
        for other in ["{\"return\": {}, \"id\": 77}", "{\"error\": {\"desc\": \"1:61: JSON parse error\"}}", "{\"event\": \"RTC_CHANGE\"}", ""] {
            assert!(!answers(other, 7), "{other}");
        }
    }

    #[test]
    fn a_program_that_ran_as_root_was_not_refused() {
        let ended = |code, said: &str| Ended { code, said: said.into() }.refused();
        assert!(ended(Some(3), "rang priv: no answer in 15 s"));
        assert!(ended(None, ""));
        assert!(!ended(Some(0), ""));
        assert!(!ended(Some(1), "uid=0(root)"));
    }
}
