//! Fixed-point colour check on a `grim -t ppm` crop of the launcher's card (T08.19).
//! Usage: launcher_surface_check <file.ppm> <red> <green> <blue> <min-matches>
//! Counts pixels of the crop equal to the palette's card colour; exits 0 when at least
//! <min-matches> match, else 1 with a short diagnostic.
use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let a: Vec<String> = env::args().collect();
    if a.len() != 6 {
        eprintln!("usage: {} <file.ppm> <r> <g> <b> <min-matches>", a[0]);
        return ExitCode::from(2);
    }
    let want = [a[2].parse::<u8>().unwrap(), a[3].parse::<u8>().unwrap(), a[4].parse::<u8>().unwrap()];
    let need: usize = a[5].parse().unwrap();
    let bytes = match fs::read(&a[1]) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("launcher_surface_check: {}: {e}", a[1]);
            return ExitCode::from(2);
        }
    };
    // grim writes P6 with a comment naming the output; skip whitespace/comments and the header.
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
    let mut distinct = 0;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            if let Some(rgb) = px.get(i..i + 3) {
                if rgb == want {
                    hits += 1;
                } else {
                    distinct += 1;
                }
            }
        }
    }
    println!("card pixels {hits} of {} equal #{:02x}{:02x}{:02x}, {distinct} other", w * h, want[0], want[1], want[2]);
    ExitCode::from(u8::from(hits < need))
}
