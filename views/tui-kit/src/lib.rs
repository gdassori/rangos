//! What the terminal programs of this workspace share (`vw run`, D07.2; the text skin of
//! the launcher, D08.10): how the full-screen terminal is entered and left, the one way
//! text reaches a cell, and the look (`look`: the styles, the frame, the marks). Nothing
//! here knows what is drawn.
//!
//! Text has attributes only (bold, reversed, dim), never a colour of its own: the colours of
//! a terminal are its palette's (D08.7), and text drawn with attributes is readable on a
//! dark and on a light one.
pub mod look;

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture};
use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use ratatui::crossterm::{cursor, execute};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use std::io;
use std::time::Duration;
use view_core::sanitize;

/// Raw mode, the alternate screen, the cursor hidden; with `mouse`, mouse reports.
pub fn enter(mouse: bool) -> io::Result<()> {
    enable_raw_mode()?;
    execute!(io::stdout(), EnterAlternateScreen, cursor::Hide)?;
    if mouse {
        execute!(io::stdout(), EnableMouseCapture)?;
    }
    Ok(())
}

/// From here on the terminal marks a pasted text (`Event::Paste`), or with `false` no more: a
/// line end in it is not the key Enter then. One that cannot mark it ignores this. `leave`
/// takes it back too.
pub fn mark_pastes(on: bool) -> io::Result<()> {
    if on {
        execute!(io::stdout(), EnableBracketedPaste)
    } else {
        execute!(io::stdout(), DisableBracketedPaste)
    }
}

/// The terminal as `enter` found it. Safe to call when `enter` failed half-way, or twice.
pub fn leave(mouse: bool) {
    if mouse {
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }
    let _ = mark_pastes(false);
    let _ = execute!(io::stdout(), LeaveAlternateScreen, cursor::Show);
    let _ = disable_raw_mode();
}

/// A panic gives the terminal back before its message is printed.
pub fn leave_on_panic(mouse: bool) {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        leave(mouse);
        hook(info);
    }));
}

/// Whether there is an event of the terminal, waited for as long as `wait`: every program here
/// waits with this, never with `event::poll` itself (F110).
///
/// crossterm's usual way of waiting hears of a key once. When a signal comes at the same moment
/// it answers with the signal and forgets the key, which is then read only with the next one.
/// Its other way (`use-dev-tty`, chosen in Cargo.toml) asks each time what is there, and has two
/// faults of its own: with no time to wait it does not look at all, and it waits in whole
/// milliseconds, rounded down, and spins for the rest. A moment more cures both: there is time
/// for a look, and the whole milliseconds are over a little after the time is.
pub fn poll(wait: Duration) -> io::Result<bool> {
    event::poll(wait + Duration::from_micros(50))
}

/// The width of a string on screen, in cells.
pub fn width(s: &str) -> u16 {
    Span::raw(s).width().min(u16::MAX as usize) as u16
}

/// The only way text reaches the screen: everything is sanitised here (D07.2), whether it
/// came from a command, a file or its name. At most `max` cells; returns the x after the text.
/// The cells have this style and nothing left of the one they had.
pub fn put(buf: &mut Buffer, x: u16, y: u16, max: u16, s: &str, style: Style) -> u16 {
    let a = buf.area;
    if y >= a.bottom() || y < a.y || x >= a.right() || x < a.x || max == 0 {
        return x;
    }
    let max = max.min(a.right() - x);
    buf.set_stringn(x, y, sanitize::line(s), max as usize, Style::reset().patch(style)).0
}

/// Blank cells in a style.
pub fn fill(buf: &mut Buffer, r: Rect, style: Style) {
    for y in r.y..r.bottom().min(buf.area.bottom()) {
        for x in r.x..r.right().min(buf.area.right()) {
            buf[(x, y)].set_symbol(" ").set_style(style);
        }
    }
}

pub fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}
pub fn rev() -> Style {
    Style::new().add_modifier(Modifier::REVERSED)
}
pub fn dim() -> Style {
    Style::new().add_modifier(Modifier::DIM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_sanitises_clips_and_stays_inside_the_buffer() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 2));
        assert_eq!(put(&mut buf, 0, 0, 10, "a\x1b[2Jb", Style::new()), 7);
        let row: String = (0..10).map(|x| buf[(x, 0)].symbol()).collect();
        assert_eq!(row, "a^[[2Jb   ");
        // At most `max` cells, and never past the right edge.
        assert_eq!(put(&mut buf, 0, 1, 3, "abcdef", Style::new()), 3);
        assert_eq!(put(&mut buf, 8, 1, 9, "abcdef", Style::new()), 10);
        let row: String = (0..10).map(|x| buf[(x, 1)].symbol()).collect();
        assert_eq!(row, "abc     ab");
        // Outside: nothing is written, and nothing panics.
        assert_eq!(put(&mut buf, 3, 2, 5, "x", Style::new()), 3);
        assert_eq!(put(&mut buf, 10, 0, 5, "x", Style::new()), 10);
        assert_eq!(put(&mut buf, 0, 0, 0, "x", Style::new()), 0);
        fill(&mut buf, Rect::new(8, 0, 9, 9), rev());
        assert_eq!(buf[(9, 1)].symbol(), " ");
    }
}
