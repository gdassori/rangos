//! The view model from the outside: what must hold when a view stops.
use std::time::{Duration, Instant};
use view_core::model::Model;

/// Processes whose command line is `sleep <mark>`.
fn sleeping(mark: &str) -> usize {
    let want = format!("sleep\0{mark}\0");
    std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| std::fs::read(e.ok()?.path().join("cmdline")).ok())
        .filter(|c| c == want.as_bytes())
        .count()
}

#[test]
fn stop_right_after_start_leaves_no_child() {
    // `sleep 20.<pid>`: a command line no other process has.
    let mark = format!("20.{}", std::process::id());
    let mut src = String::from("view \"S\"\n");
    for i in 0..8 {
        src.push_str(&format!("text s{i} <- sleep {mark}\n"));
    }
    src.push_str(&format!("log l <- sleep {mark}\n"));
    for round in 0..30 {
        let (view, diags) = view_core::load(&src);
        assert!(diags.is_empty(), "{diags:?}");
        let mut m = Model::new(view);
        let now = Instant::now();
        m.start(now);
        // Every source is handed to its worker, and the view stops at once: a worker
        // that holds its job but has not started the command yet must not start it.
        m.tick(now);
        m.stop();
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(sleeping(&mark), 0, "round {round}: a command outlived the view");
    }
}
