//! No key is left unread (F110): the event source both terminal programs use, on a terminal of
//! its own. A process that reads events as they do is at work for a moment, as when it draws,
//! while a signal and then a key come; each key has to be read without the help of the next one.
//! crossterm's other event source loses nearly every one of them.
mod pty;

use pty::Terminal;
use ratatui::crossterm::event::{self, Event, KeyCode};
use std::io::Write;
use std::time::{Duration, Instant};

const KEYS: usize = 200;
/// What the process does between two looks at the terminal.
const WORK: Duration = Duration::from_millis(6);
/// A key that comes is there in a few milliseconds; one that is stuck does not come at all.
const LOST: Duration = Duration::from_secs(5);
/// Waits of the length `vw run` has, with nothing to read. What they cost is compared with as many
/// of crossterm's own, which spin for the rest of a millisecond, in turns: a limit in milliseconds
/// would measure the machine. Measured, 40 waits: 1.4 to 3.3 ms of the processor with
/// `tui_kit::poll`, 31 to 38 ms with `event::poll`, on four cores, also with sixteen busy
/// processes on them. At most half is asked for. The spin lasts as long on a slow machine: the
/// work of a wait, some 0.05 ms here, reaches it on one about sixteen times slower.
const WAITS: u32 = 40;
const WAIT: Duration = Duration::from_millis(50);

fn cpu_us() -> i64 {
    // SAFETY: getrusage fills what it is given.
    let u = unsafe {
        let mut u = std::mem::zeroed::<libc::rusage>();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    (u.ru_utime.tv_sec + u.ru_stime.tv_sec) as i64 * 1_000_000 + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) as i64
}

/// The process on the terminal: says `(keys)` for what it read in one go, until `.`; after `i`
/// what its waits cost, and crossterm's.
fn child() {
    ratatui::crossterm::terminal::enable_raw_mode().unwrap();
    let say = |s: String| {
        print!("{s}");
        std::io::stdout().flush().unwrap();
    };
    let _ = tui_kit::poll(Duration::ZERO);
    say("(ready)".into());
    loop {
        let (mut wait, mut keys) = (Duration::from_millis(50), String::new());
        while tui_kit::poll(wait).unwrap() {
            if let Event::Key(k) = event::read().unwrap() {
                if let KeyCode::Char(c) = k.code {
                    keys.push(c);
                }
            }
            wait = Duration::ZERO;
        }
        match keys.as_str() {
            "" => {}
            "." => return,
            "i" => {
                let (mut ours, mut theirs) = (0, 0);
                for _ in 0..WAITS {
                    let (start, began) = (cpu_us(), Instant::now());
                    assert!(!tui_kit::poll(WAIT).unwrap());
                    assert!(began.elapsed() >= WAIT, "a wait was shorter than asked for");
                    let between = cpu_us();
                    assert!(!event::poll(WAIT).unwrap());
                    ours += between - start;
                    theirs += cpu_us() - between;
                }
                say(format!("(idle {ours} {theirs})"));
            }
            _ => {
                say(format!("({keys})"));
                let began = Instant::now();
                while began.elapsed() < WORK {}
            }
        }
    }
}

/// What the process says next, in brackets; `None` when nothing comes.
fn next(t: &mut Terminal, within: Duration) -> Option<String> {
    t.until(")", within).map(|s| s.trim_start_matches(['(', '\r', '\n']).to_string())
}

/// A program that waits with crossterm's own `poll` would be told that nothing is there each time
/// it does not want to wait: no source of the programs has it.
fn all_wait_with_tui_kit() {
    for program in ["launcher", "vw"] {
        let dir = format!("{}/../{program}/src", env!("CARGO_MANIFEST_DIR"));
        let mut asked = 0;
        for file in std::fs::read_dir(&dir).unwrap().map(|f| f.unwrap().path()) {
            if !file.is_file() { continue; }
            let text = std::fs::read_to_string(&file).unwrap();
            asked += text.matches("tui_kit::poll(").count();
            assert!(!text.contains("event::poll("), "{}: event::poll, not tui_kit::poll", file.display());
        }
        assert!(asked > 0, "{dir}: no tui_kit::poll");
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("child") {
        return child();
    }
    all_wait_with_tui_kit();
    let exe = std::env::current_exe().unwrap();
    let mut t = Terminal::start(&[exe.to_str().unwrap(), "child"], 80, 24);
    assert_eq!(next(&mut t, LOST).as_deref(), Some("ready"));

    let mut lost = 0;
    for n in 0..KEYS {
        let key = char::from(b'a' + (n % 8) as u8).to_string();
        // It has just said the key before, and is at work.
        t.signal(libc::SIGWINCH);
        std::thread::sleep(Duration::from_millis(1));
        t.write(&key);
        let got = next(&mut t, if lost == 0 { LOST } else { LOST / 50 });
        if got.as_deref() != Some(&key) {
            assert_eq!(got, None, "key {n}: {key}");
            lost += 1;
            t.write("z");
            assert_eq!(next(&mut t, LOST), Some(format!("{key}z")), "key {n}: it comes with the next one");
        }
    }
    assert_eq!(lost, 0, "of {KEYS} keys, each after a signal, were unread until the next one");

    // What is there is taken in one go, and nothing of it is left for later.
    t.write("abcde");
    assert_eq!(next(&mut t, LOST).as_deref(), Some("abcde"));

    t.write("i");
    let idle = next(&mut t, Duration::from_secs(30)).unwrap_or_default();
    let (ours, theirs) = idle.strip_prefix("idle ").and_then(|s| s.split_once(' ')).expect("what the waits cost");
    let (ours, theirs): (i64, i64) = (ours.parse().unwrap(), theirs.parse().unwrap());
    assert!(ours * 2 <= theirs, "{WAITS} waits for nothing took {ours} us of the processor, crossterm's own {theirs}");
    t.write(".");
    println!("keys: {KEYS} keys after a signal, none unread; {WAITS} idle waits took {ours} us, crossterm's own {theirs}");
}
