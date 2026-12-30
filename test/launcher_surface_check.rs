//! Fixed-point checks for the T08.19 launcher surface skin (D08.10), in Rust. Used as a module
//! by `test/launcher_surface.rs`; no external crates.
use std::fs;
use std::path::Path;

pub type Rgb = [u8; 3];

/// Counts P6 PPM pixels equal to `want` (fixed-point colour check against a palette token).
pub fn ppm_exact(bytes: &[u8], want: Rgb) -> (usize, usize, String) {
    let mut at = 0;
    let mut tokens: Vec<&[u8]> = Vec::new();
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
    assert_eq!(tokens.first().copied(), Some(b"P6".as_slice()), "grim did not write a P6 ppm");
    let num = |t: &[u8]| std::str::from_utf8(t).unwrap().parse::<usize>().unwrap();
    let (w, h, max) = (num(tokens[1]), num(tokens[2]), num(tokens[3]));
    assert_eq!(max, 255, "ppm maxval is not 255");
    at += 1; // the single whitespace byte after maxval
    let px = &bytes[at..];
    let mut hits = 0;
    let mut other = 0;
    for i in 0..w * h {
        let off = i * 3;
        if let Some(rgb) = px.get(off..off + 3) {
            if rgb == want {
                hits += 1;
            } else {
                other += 1;
            }
        }
    }
    (hits, w * h, format!("{hits} of {} pixels equal #{:02x}{:02x}{:02x}, {other} other", w * h, want[0], want[1], want[2]))
}

pub fn json_number(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let at = json.find(&needle)? + needle.len();
    let rest = json[at..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest.find([',', '}', ' ', '\n', '\r']).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// A layer surface creates no xdg_shell window node: the fullscreen foot must be there, and
/// the launcher's foot-hosted fallback (`<id>.launcher`) must not be.
pub fn tree_ok(json: &str, product: &str) -> Result<String, String> {
    let launcher = format!("{product}.launcher\"");
    let launcher_nodes = json.matches(&launcher).count();
    let fullscreen = json.matches("\"fullscreen_mode\": 1").count() + json.matches("\"fullscreen_mode\":1").count();
    let foot = json.contains("\"app_id\": \"fullscreen.foot\"") || json.contains("\"app_id\":\"fullscreen.foot\"");
    let windows = json.matches("\"shell\": \"xdg_shell\"").count() + json.matches("\"shell\":\"xdg_shell\"").count();
    if launcher_nodes > 0 {
        return Err(format!("sway tree has {launcher_nodes} launcher window nodes ({launcher})"));
    }
    if !foot || fullscreen == 0 || windows == 0 {
        return Err(format!("sway tree lacks the fullscreen foot: windows={windows}, fullscreen={fullscreen}, foot={foot}"));
    }
    Ok(format!("{windows} xdg_shell windows, {fullscreen} fullscreen, 0 launcher window nodes"))
}

pub const SIZE_BUDGET: u64 = 6_291_456;
pub const RSS_BUDGET: u64 = 40_000;
pub const BENCH_BUDGET_MS: f64 = 50.0;

pub fn bench_ok(text: &str) -> Result<String, String> {
    let ms = json_number(text, "key_to_first_frame_ms").or_else(|| {
        text.lines().find_map(|l| l.strip_prefix("key_to_first_frame_ms ")?.trim().parse::<f64>().ok())
    }).ok_or_else(|| "no key_to_first_frame_ms in bench output".to_string())?;
    if ms > BENCH_BUDGET_MS || !text.contains("within_budget true") {
        return Err(format!("key to first frame {ms:.2} ms > {BENCH_BUDGET_MS:.0} ms"));
    }
    Ok(format!("key to first frame {ms:.2} ms <= {BENCH_BUDGET_MS:.0} ms"))
}

pub fn budgets_ok(size: u64, rss_kb: u64) -> Result<String, String> {
    if size > SIZE_BUDGET || rss_kb > RSS_BUDGET {
        return Err(format!("binary {size} bytes, RSS {rss_kb} kB over budget"));
    }
    Ok(format!("binary {size} bytes <= {SIZE_BUDGET}, RSS {rss_kb} kB <= {RSS_BUDGET}"))
}

/// Adds the dark and light screenshots to the published report's `out/ci/showcase/index.json`.
pub fn publish_showcase(root: &Path, product_name: &str, shots: &[(&str, &str)]) -> Result<(), String> {
    let dir = root.join("out/ci/showcase");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let index_path = dir.join("index.json");
    let mut index = fs::read_to_string(&index_path).unwrap_or_else(|_| {
        format!("{{\"format\": 2, \"product\": \"{}\", \"captures\": []}}", product_name.replace('"', "\\\""))
    });
    for (id, title) in shots {
        let src = root.join("out/test").join(format!("{id}.png"));
        let dst = dir.join(format!("{id}.png"));
        let _ = fs::remove_file(&dst);
        fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        let entry = format!(
            "{{\"id\": \"{id}\", \"title\": \"{title}\", \"command\": \"rang launcher show\", \"note\": \"Captured by test/launcher_surface.rs with grim over a fullscreen foot (T08.19, D08.10).\", \"kind\": \"picture\", \"file\": \"{id}.png\", \"exit_status\": 0}}"
        );
        let needle = format!("\"id\": \"{id}\"");
        if let Some(at) = index.find(&needle) {
            let start = index[..at].rfind('{').unwrap_or(0);
            let end = index[at..].find('}').map(|i| at + i + 1).unwrap_or(index.len());
            index.replace_range(start..end, &entry);
        } else {
            let at = index.find("\"captures\": [").ok_or("no captures array in index.json")? + "\"captures\": [".len();
            let sep = if index[at..].trim_start().starts_with(']') { "" } else { ", " };
            index.insert_str(at, &format!("{sep}{entry}"));
        }
    }
    fs::write(&index_path, format!("{}\n", index.trim_end())).map_err(|e| e.to_string())?;
    Ok(())
}
