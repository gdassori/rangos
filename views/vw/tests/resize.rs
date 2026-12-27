//! `vw run` on a terminal of its own: no key acts on a view that is not on screen, also when
//! the key and the change of size come together and the key is read first (F110).
#[path = "../../tui-kit/tests/pty/mod.rs"]
mod pty;

use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);

#[test]
fn a_key_that_comes_with_a_change_of_size_answers_nothing() {
    let dir = std::env::temp_dir().join(format!("vw-resize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (view, marked) = (dir.join("v.view"), dir.join("marked"));
    std::fs::write(&view, format!("view \"R\"\nbutton \"Mark\" -> touch {} confirm\n", marked.display())).unwrap();
    let mut t = pty::Terminal::start(&[env!("CARGO_BIN_EXE_vw"), "run", view.to_str().unwrap()], 80, 20);
    assert!(t.until("Mark", SOON).is_some(), "the view opens");
    t.write("\r");
    assert!(t.until("Confirm", SOON).is_some(), "Enter asks first");

    // Both are there when it looks again: the terminal is too small now, and the key.
    for _ in 0..5 {
        std::thread::sleep(Duration::from_millis(60));
        t.signal(libc::SIGSTOP);
        t.resize(30, 20);
        t.write("y");
        t.signal(libc::SIGCONT);
        // One word: a blank that is there already is not written again.
        assert!(t.until("small", SOON).is_some(), "the view says that it is not shown");
        std::thread::sleep(Duration::from_millis(200));
        assert!(!marked.exists(), "the key answered a question that was not on screen");
        t.resize(80, 20);
        assert!(t.until("Confirm", SOON).is_some(), "back at its size, the question is still there");
    }

    // The same key at the question answers it.
    t.write("y");
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        if marked.exists() {
            break;
        }
    }
    assert!(marked.exists(), "y runs the action");
    let _ = std::fs::remove_dir_all(&dir);
}
