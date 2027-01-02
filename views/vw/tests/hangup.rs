//! `vw run` ends when its terminal is gone (F65): a closed window, a lost connection and a killed
//! pane of tmux are the same for it, a terminal that is hung up. Its commands end with it.
#[path = "../../tui-kit/tests/pty/mod.rs"]
mod pty;

use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(10);

/// One that has ended and that nobody has waited for (`Z`) is none.
fn alive(pid: &str) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z'))
}

/// The exit status of `script`, a line of shell that has `"$0" run "$1"`, after its terminal was
/// closed; `None` when it does not end.
fn closed(name: &str, script: &str) -> Option<i32> {
    let dir = std::env::temp_dir().join(format!("vw-hangup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (view, source) = (dir.join("v.view"), dir.join("source"));
    let command = format!("sh -c 'echo $$ > {}; echo Here; exec sleep 600'", source.display());
    std::fs::write(&view, format!("view \"H\"\nlog l <- {command}\n")).unwrap();
    let mut t = pty::Terminal::start(&["/bin/sh", "-c", script, env!("CARGO_BIN_EXE_vw"), view.to_str().unwrap()], 80, 20);
    assert!(t.until("Here", SOON).is_some(), "{name}: the view opens");
    let source = std::fs::read_to_string(&source).unwrap().trim().to_string();
    assert!(alive(&source), "{name}: its command runs");
    t.close();
    let status = t.ended(SOON);
    let end = Instant::now() + SOON;
    while alive(&source) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!alive(&source), "{name}: its command ended");
    let _ = std::fs::remove_dir_all(&dir);
    status.map(|s| if libc::WIFEXITED(s) { libc::WEXITSTATUS(s) } else { -libc::WTERMSIG(s) })
}

#[test]
fn a_view_ends_when_its_terminal_is_gone() {
    // The kernel tells the first process of the terminal, SIGHUP: here the view itself.
    let status = closed("told", r#"exec "$0" run "$1""#);
    assert!(matches!(status, Some(129 | 3)), "told: {status:?}");
    // One that keeps the signal to itself: the view sees that it cannot draw any more.
    assert_eq!(closed("untold", r#"trap "" HUP; "$0" run "$1"; exit $?"#), Some(3));
}
