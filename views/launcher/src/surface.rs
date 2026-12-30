//! The desktop's layer surface (D08.10, T08.19): a `wlr-layer-shell` surface on the overlay
//! layer with exclusive keyboard focus, drawn in software into a `wl_shm` buffer. No GL and
//! no toolkit: the same core `State` as the other skins is painted on pixels.
//!
//! This module is separate from the text skin on purpose: nothing here changes the console,
//! tmux popup or plain modes.
mod paint;
mod wayland;

use crate::cli::PRODUCT_ID;
use crate::state::{Key, State};
use std::io::Write;
use std::time::{Duration, Instant};
use wayland::Surface;

/// The card's width at scale 1 (D08.10, "Shape"; the height is from the number of rows).
pub const CARD_W: i32 = 680;
/// The corner radius, the hairline and the row height (D08.10).
pub const RADIUS: i32 = 14;
pub const HAIRLINE: i32 = 1;
pub const ROW_H: i32 = 42;
/// Room around the card for the shadow drawn by the client.
pub const MARGIN: i32 = 40;

/// Spike: open a layer surface, draw the card, take the keyboard, and stay until `Esc` or the
/// compositor goes away. Prints one line of measured numbers on exit.
pub fn spike(err: &mut dyn Write) -> u8 {
    let started = Instant::now();
    let mut surface = match Surface::open(PRODUCT_ID) {
        Ok(s) => s,
        Err(why) => {
            let _ = writeln!(err, "rang launcher surface: {why}");
            return 1;
        }
    };
    let first = surface.draw(&paint::spike(&State::default()));
    let _ = writeln!(err, "surface: pid={} start_to_frame_us={} frame_us={} bytes={} rss_kb={}",
        std::process::id(), started.elapsed().as_micros(), first.as_micros(),
        std::fs::metadata("/proc/self/exe").map(|m| m.len()).unwrap_or(0), rss_kb());
    let mut state = State::default();
    let mut pressed = None;
    loop {
        let events = match surface.wait(Duration::from_millis(200)) {
            Ok(e) => e,
            Err(why) => {
                let _ = writeln!(err, "rang launcher surface: {why}");
                return 1;
            }
        };
        let mut changed = !events.is_empty();
        for event in events {
            match event {
                wayland::Event::Key(key) => {
                    if key == Key::Esc {
                        let _ = writeln!(err, "surface: key_to_frame_us={}", pressed.map_or(0, |at: Instant| at.elapsed().as_micros()));
                        return 0;
                    }
                    let _ = state.key(key, None);
                    pressed = Some(Instant::now());
                }
                wayland::Event::Redraw => changed = true,
            }
        }
        if changed {
            let _ = surface.draw(&paint::spike(&state));
            if let Some(at) = pressed.take() {
                let _ = writeln!(err, "surface: key_to_frame_us={}", at.elapsed().as_micros());
            }
        }
    }
}

/// Resident memory of this process, from the kernel, in kB.
pub fn rss_kb() -> u64 {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64 / 1024;
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1).and_then(|n| n.parse::<u64>().ok()))
        .map_or(0, |pages| pages * page)
}

/// Keys as the core's `State` takes them from the compositor's keyboard.
pub fn key_of(sym: kbvm::Keysym, letter: Option<char>, ctrl: bool, _shift: bool) -> Option<Key> {
    use kbvm::syms;
    Some(match sym {
        syms::Return | syms::KP_Enter => Key::Enter,
        syms::Escape => Key::Esc,
        syms::Tab | syms::KP_Tab => Key::Tab,
        syms::ISO_Left_Tab => return None,
        syms::BackSpace => Key::Backspace,
        syms::Up | syms::KP_Up => Key::Up,
        syms::Down | syms::KP_Down => Key::Down,
        syms::Left | syms::KP_Left => return None,
        syms::Right | syms::KP_Right => return None,
        syms::F1 => Key::Help,
        _ if ctrl && letter == Some('c') => Key::Esc,
        _ if ctrl && letter == Some('u') => Key::Clear,
        _ if ctrl && letter == Some('w') => Key::Word,
        _ if ctrl && letter == Some('k') => Key::EndJob,
        _ if ctrl && letter == Some('p') => Key::Up,
        _ if ctrl && letter == Some('n') => Key::Down,
        _ => Key::Char(letter.filter(|c| !c.is_control())?),
    })
}
