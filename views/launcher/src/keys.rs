//! The keys inside the launcher (D08.10). A table and nothing else, because it is read twice:
//! by `F1` in the box, and by `rang keys` (`cli/src/keys.rs`). `M-` is the Alt key.

/// The keys, and what they do. What `Esc` does depends on where the box is: here is all of it,
/// and the box itself says its own (`state::help`).
pub const KEYS: [(&str, &str); 9] = [
    ("Tab", "complete the name; again: the next row"),
    ("Up, Down", "move (also Ctrl-p, Ctrl-n)"),
    ("Up", "in an empty box: the lines typed before"),
    ("Enter", "what the line under the list says"),
    ("M-Enter", "in a terminal (no agent); in an empty box: a shell"),
    ("M-1 .. M-9", "run that row"),
    ("Ctrl-u, Ctrl-w", "clear the box; delete a word"),
    ("Esc, Ctrl-c", "clear the box; in an empty box: hide (desktop), leave (terminal)"),
    ("F1", "these keys"),
];

/// A key as the desktop writes it: `Alt+Enter` for `M-Enter`.
pub fn on_desktop(key: &str) -> String {
    key.replace("M-", "Alt+")
}
