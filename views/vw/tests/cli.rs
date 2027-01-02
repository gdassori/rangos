//! `vw run` from the outside: exit codes (D07.2) and the `--once` snapshot. The TUI itself
//! needs a terminal: its drawing is tested with `TestBackend` in src/tui.rs and end to end
//! in a pseudo-terminal by test/vw-run.sh.
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn vw(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vw")).args(args).stdin(Stdio::null()).output().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn scratch(name: &str, content: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vw-cli-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

#[test]
fn a_broken_view_prints_the_check_lines_and_exits_1() {
    let broken = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/broken/unknown-id.view");
    let o = vw(&["run", broken]);
    assert_eq!(o.status.code(), Some(1));
    let (out, check) = (text(&o.stdout), text(&vw(&["check", broken]).stdout));
    assert!(out.contains(": error: ") && out.starts_with(broken), "{out}");
    // The same lines `vw check` prints for the errors, and no terminal escape at all.
    assert_eq!(out, check);
    assert!(!out.contains('\x1b') && o.stderr.is_empty());
    // `--once` checks first too.
    assert_eq!(vw(&["run", "--once", broken]).status.code(), Some(1));
    // A parse error (not only a check error) is reported the same way.
    let p = scratch("parse.view", "view \"P\"\ntabela t <- ls\n");
    let o = vw(&["run", p.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stdout).contains(":2:1: error: unknown keyword"), "{}", text(&o.stdout));
    // What a message quotes from the file cannot carry an escape sequence to the terminal.
    let p = scratch("esc.view", "view \"E\"\nta\x1b]0;x\x07ble t <- ls\n");
    let o = vw(&["run", p.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o.stdout).contains("unknown keyword `ta^[]0;x^Gble`"), "{}", text(&o.stdout));
}

#[test]
fn usage_missing_file_no_terminal_and_unknown_name() {
    for args in [
        &["run"][..],
        &["run", "--bogus", "x.view"],
        &["run", "a.view", "b.view"],
        &["run", "--until"],
        &["run", "--once", "--until", "p", "x.view"],
    ] {
        let o = vw(args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(
            text(&o.stderr).contains("usage: vw check")
                && text(&o.stderr).contains("vw run [--once] [--until <path>]")
        );
    }
    let o = vw(&["run", "/nonexistent/x.view"]);
    assert_eq!(
        (o.status.code(), text(&o.stderr).as_str()),
        (Some(2), "vw run: /nonexistent/x.view: no such file\n")
    );
    // A good view, but stdin and stdout are not a terminal: 3, and nothing is drawn.
    let ok = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/disk.view");
    let o = vw(&["run", ok]);
    assert_eq!(o.status.code(), Some(3));
    assert!(o.stdout.is_empty() && text(&o.stderr).contains("not a terminal"), "{}", text(&o.stderr));
    // A bare name is looked up among the saved and shipped views.
    let o = vw(&["run", "no-such-view-zz9"]);
    assert_eq!(
        (o.status.code(), text(&o.stderr).as_str()),
        (Some(4), "vw run: no view named 'no-such-view-zz9'\n")
    );
}

#[test]
fn once_prints_a_sanitised_snapshot_and_exits_0_or_5() {
    let p = scratch(
        "once.view",
        "view \"Once\"\ntext \"Hello\"\ntable t \"Rows\" <- printf '1:a b\\n2:\\033]0;x\\007\\n' | sep : | cols n,what\nbutton \"B\" -> touch /nonexistent/never\nlog l <- printf 'l1\\nl2\\n'\n",
    );
    let o = vw(&["run", "--once", p.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    assert_eq!(
        text(&o.stdout),
        "view Once\ntext Hello\ntable Rows\n  n\twhat\n  1\ta b\n  2\t^[]0;x^G\nbutton B\nlog l [ended (ok)]\n  l1\n  l2\n"
    );
    // A source that fails: the snapshot says so and the exit code is 5.
    let p = scratch(
        "fail.view",
        "view \"F\"\ntable t <- sh -c 'echo no >&2; exit 3'\ntext x <- /nonexistent/vw-test-cmd\n",
    );
    let o = vw(&["run", "--once", p.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(5));
    let out = text(&o.stdout);
    assert!(
        out.contains("table t [stale (exit 3, 0s ago): no]")
            && out.contains("text x [stale (not found, 0s ago)]"),
        "{out}"
    );
}

/// With the `ps` that is here: busybox's where the images are built, a full one elsewhere (F65).
#[test]
fn the_view_of_the_processes_lists_all_of_them() {
    let o = vw(&["run", "--once", concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/processes.view")]);
    let out = text(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{out}");
    // This process has no terminal in common with the first one, which a bare `ps -o` may leave out.
    let row = |pid: u32| out.lines().any(|l| l.trim_start().starts_with(&format!("{pid}\t")) && l.split('\t').count() == 4);
    assert!(row(1) && row(std::process::id()), "{out}");
}

#[test]
fn at_most_eight_sources_run_at_once() {
    let dir = std::env::temp_dir().join(format!("vw-cli-{}-many", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("log");
    let mut src = String::from("view \"Many\"\n");
    for i in 0..20 {
        src.push_str(&format!(
            "text s{i} <- sh -c 'echo s >> {0}; sleep 0.3; echo e >> {0}'\n",
            log.display()
        ));
    }
    let p = dir.join("many.view");
    std::fs::write(&p, src).unwrap();
    assert_eq!(vw(&["run", "--once", p.to_str().unwrap()]).status.code(), Some(0));
    let (mut now, mut peak, mut starts) = (0i32, 0, 0);
    for l in std::fs::read_to_string(&log).unwrap().lines() {
        now += if l == "s" { 1 } else { -1 };
        starts += i32::from(l == "s");
        peak = peak.max(now);
    }
    assert_eq!((starts, now, peak), (20, 0, 8));
    let _ = std::fs::remove_dir_all(&dir);
}
