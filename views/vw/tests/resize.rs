//! `vw run` on a terminal of its own: no key acts on a view that is not on screen, also when
//! the key and the change of size come together and the key is read first (F110).
#[path = "../../tui-kit/tests/pty/mod.rs"]
mod pty;

use std::time::Duration;

const SOON: Duration = Duration::from_secs(10);

/// Waits until the frame that holds the words read last is over, and one more. A frame can take
/// a new size before the event of the change is read, and a key that comes just after the event
/// answers nothing: that is what `vw run` promises, until the next frame (F127). Every frame
/// hides the cursor when it has drawn, and between two of them everything that is there is read.
fn next_frame(t: &mut pty::Terminal) {
    for _ in 0..2 {
        assert!(t.until("\x1b[?25l", SOON).is_some(), "the view draws again");
    }
}

#[test]
fn a_key_that_comes_with_a_change_of_size_answers_nothing() {
    let dir = std::env::temp_dir().join(format!("vw-resize-{}", std::process::id()));
    // What a run that failed left under the same number would answer for this one.
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (view, marked) = (dir.join("v.view"), dir.join("marked"));
    std::fs::write(&view, format!("view \"R\"\nbutton \"Mark\" -> touch {} confirm\n", marked.display())).unwrap();
    let mut t = pty::Terminal::start(&[env!("CARGO_BIN_EXE_vw"), "run", view.to_str().unwrap()], 80, 20);
    assert!(t.until("Mark", SOON).is_some(), "the view opens");
    t.write("\r");
    assert!(t.until("Confirm", SOON).is_some(), "Enter asks first");

    // Both are there when it looks again: the terminal is too small now, and the key.
    for _ in 0..5 {
        // With no event of an earlier change left: only the size itself tells it.
        next_frame(&mut t);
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

    // The same key at the question answers it, the first time.
    next_frame(&mut t);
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
