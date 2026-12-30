//! Fixed-point checks for the T08.19 launcher surface skin, in Rust (no test frameworks).
//!
//!   launcher_surface_check card <file.ppm> <r> <g> <b> <min-matches>
//!   launcher_surface_check tree <sway-tree.json>
//!   launcher_surface_check bench <rang-launcher-bench-show.txt>
//!   launcher_surface_check budgets <binary-bytes> <rss-kb>
//!
//! Exits 0 on pass, 1 on a failed check, 2 on bad arguments/input.
use std::env;
use std::fs;
use std::process::ExitCode;

fn ppm_card(path: &str, want: [u8; 3], need: usize) -> ExitCode {
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("launcher_surface_check: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let mut at = 0;
    let mut tokens = Vec::new();
    while tokens.len() < 4 && at < bytes.len() {
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at < bytes.len() && bytes[at] == b'#' {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        let start = at;
        while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        tokens.push(&bytes[start..at]);
    }
    if tokens.len() < 4 || tokens[0] != b"P6" {
        eprintln!("launcher_surface_check: not a P6 ppm");
        return ExitCode::from(2);
    }
    let num = |t: &[u8]| std::str::from_utf8(t).unwrap().parse::<usize>().unwrap();
    let (w, h, max) = (num(tokens[1]), num(tokens[2]), num(tokens[3]));
    if max != 255 {
        eprintln!("launcher_surface_check: maxval {max} is not 255");
        return ExitCode::from(2);
    }
    at += 1; // the single whitespace byte after maxval
    let px = &bytes[at..];
    let mut hits = 0;
    let mut other = 0;
    for i in 0..w * h {
        let at = i * 3;
        if let Some(rgb) = px.get(at..at + 3) {
            if rgb == want {
                hits += 1;
            } else {
                other += 1;
            }
        }
    }
    println!("card pixels {hits} of {} equal #{:02x}{:02x}{:02x}, {other} other", w * h, want[0], want[1], want[2]);
    ExitCode::from(u8::from(hits < need))
}

/// No toplevel window node of the launcher: it is a layer surface, not an xdg_toplevel.
fn tree(path: &str) -> ExitCode {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("launcher_surface_check: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let windows = text.matches("\"shell\": \"xdg_shell\"").count() + text.matches("\"shell\":\"xdg_shell\"").count();
    let launcher_windows = text.matches(".launcher\"").count();
    println!("sway tree: {windows} xdg_shell windows, {launcher_windows} launcher app_id occurrences");
    // A layer surface creates no xdg_shell window node: the foot-hosted fallback would leave
    // one with app_id <id>.launcher. The fullscreen foot must still be there.
    ExitCode::from(u8::from(launcher_windows > 0 || windows == 0))
}

fn bench(path: &str) -> ExitCode {
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("launcher_surface_check: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    let value = |key: &str| -> Option<f64> {
        text.lines().find_map(|l| l.strip_prefix(key)?.trim().parse().ok())
    };
    let Some(ms) = value("key_to_first_frame_ms ") else {
        eprintln!("launcher_surface_check: no key_to_first_frame_ms in bench output");
        return ExitCode::from(1);
    };
    let budget = value("key_to_first_frame_budget_ms ").unwrap_or(50.0);
    println!("key to first frame: {ms:.2} ms (budget {budget:.0} ms)");
    ExitCode::from(u8::from(ms > budget || !text.contains("within_budget true")))
}

fn budgets(size: &str, rss: &str) -> ExitCode {
    let (Ok(size), Ok(rss)) = (size.parse::<u64>(), rss.parse::<u64>()) else {
        eprintln!("launcher_surface_check: usage: budgets <binary-bytes> <rss-kb>");
        return ExitCode::from(2);
    };
    println!("binary {size} bytes (<= 6291456), RSS {rss} kB (<= 40000)");
    ExitCode::from(u8::from(size > 6_291_456 || rss > 40_000))
}

fn main() -> ExitCode {
    let a: Vec<String> = env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: {} card|tree|bench|budgets ...", a[0]);
        return ExitCode::from(2);
    }
    match a[1].as_str() {
        "card" if a.len() == 7 => {
            let [r, g, b] = [a[3].parse::<u8>(), a[4].parse::<u8>(), a[5].parse::<u8>()];
            let (Ok(r), Ok(g), Ok(b), Ok(n)) = (r, g, b, a[6].parse::<usize>()) else { return ExitCode::from(2) };
            ppm_card(&a[2], [r, g, b], n)
        }
        "tree" if a.len() == 3 => tree(&a[2]),
        "bench" if a.len() == 3 => bench(&a[2]),
        "budgets" if a.len() == 4 => budgets(&a[2], &a[3]),
        _ => {
            eprintln!("usage: {} card <ppm> <r> <g> <b> <min> | tree <json> | bench <txt> | budgets <bytes> <kb>", a[0]);
            ExitCode::from(2)
        }
    }
}
