//! The launcher on a terminal of its own: the terminal is asked to mark a paste while the box
//! is on it, and no more when a program has it or the launcher is gone.
#[path = "../../tui-kit/tests/pty/mod.rs"]
mod pty;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);
const ON: &str = "\x1b[?2004h";
const OFF: &str = "\x1b[?2004l";

#[test]
fn a_paste_is_marked_while_the_box_is_on_the_terminal_and_only_then() {
    let home = std::env::temp_dir().join(format!("launcher-paste-{}", std::process::id()));
    let (bin, ran) = (home.join(".local/bin"), home.join("ran"));
    std::fs::create_dir_all(&bin).unwrap();
    let program = bin.join("fx-paste");
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s|' \"$@\" >> {}\necho it-ran\n", ran.display())).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = format!("HOME={}", home.display());
    let start = || pty::Terminal::start(&["/usr/bin/env", "-u", "XDG_CACHE_HOME", &env, env!("CARGO_BIN_EXE_os-launcher")], 100, 30);

    let mut t = start();
    assert!(t.until(ON, SOON).is_some(), "the box asks for the mark");
    t.write("\x1b[200~fx-paste a\r\nb\tc\r\x1b[201~");
    assert!(t.until("fx-paste", SOON).is_some(), "the text is in the line");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!ran.exists(), "a line end in it ran the row");
    t.write("\r");
    let before = t.until("it-ran", SOON).expect("Enter runs it");
    assert!(before.contains(OFF) && !before.contains(ON), "the mark is taken back before the program starts: {before:?}");
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "a|b|c|");

    // Its output is held, and a pasted text is no key there: the rest of it would go into the box.
    assert!(t.until(ON, SOON).is_some() && t.until("press a key", SOON).is_some());
    t.write("\x1b[200~fx-paste d\r\x1b[201~");
    assert!(t.until(OFF, Duration::from_millis(500)).is_none(), "the paste was taken for a key");
    t.write("q");
    assert!(t.until(OFF, SOON).is_some() && t.until(ON, SOON).is_some(), "the box is back, and asks again");
    assert_eq!(std::fs::read_to_string(&ran).unwrap(), "a|b|c|");
    t.write("\x03");
    assert!(t.until(OFF, SOON).is_some(), "taken back on leaving");

    let mut t = start();
    assert!(t.until(ON, SOON).is_some());
    std::thread::sleep(Duration::from_millis(200));
    // To the launcher: env has become it.
    t.signal(libc::SIGTERM);
    assert!(t.until(OFF, SOON).is_some(), "taken back when a signal ends it");
    let _ = std::fs::remove_dir_all(&home);
}
