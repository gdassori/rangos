//! The system actions (D08.10, source 4): the rows, and what each one runs. A table and
//! nothing else, because it is read twice: by this crate, and by a test of the crate that
//! has the verbs of `rang` (`cli/src/launcher.rs`), which compares `built` with the row of
//! that verb. The task that builds a verb is told there to change its row here.

/// What a system action runs: a command of the system, the login shell of the account
/// (never a shell named here: `account`), or nothing the design has named yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sys {
    /// A verb of `rang`, as D08.10 names it. `built: false`: that verb does nothing in this
    /// version, or is not there at all; the row says so and is never run.
    Verb { argv: &'static [&'static str], built: bool },
    LoginShell,
    /// The end of the session, for the launcher a login started (`--home`): it is left.
    LogOut,
    NotYet,
}

/// Name, description, command, and whether it asks first (the three power rows).
pub const SYSTEM: [(&str, &str, Sys, bool); 12] = [
    ("session", "the tmux layout: agent and shell windows", Sys::Verb { argv: &["rang", "session"], built: true }, false),
    ("shell", "a login shell here", Sys::LoginShell, false),
    ("agent", "start the agent", Sys::Verb { argv: &["rang", "agent", "start"], built: true }, false),
    ("lock", "lock the screen", Sys::Verb { argv: &["rang", "lock"], built: true }, false),
    ("log out", "end this session", Sys::LogOut, false),
    ("suspend", "suspend the machine", Sys::Verb { argv: &["rang", "power", "suspend"], built: true }, true),
    ("reboot", "restart the machine", Sys::Verb { argv: &["rang", "power", "reboot"], built: true }, true),
    ("power off", "switch the machine off", Sys::Verb { argv: &["rang", "power", "off"], built: true }, true),
    ("keys", "the key bindings", Sys::Verb { argv: &["rang", "keys"], built: true }, false),
    ("display", "screens and scale", Sys::NotYet, false),
    ("network", "connections", Sys::NotYet, false),
    ("update", "check for an update of the system", Sys::Verb { argv: &["rang", "update", "check"], built: true }, false),
];

/// Other names of an action: commands a person knows it by. Typed whole they are its name.
const ALSO: [(&str, &str); 4] = [("poweroff", "power off"), ("halt", "power off"), ("shutdown", "power off"), ("logout", "log out")];

/// The name of the action that `word` names, if it is another name of one; else `word`.
pub fn named(word: &str) -> &str {
    ALSO.iter().find(|(also, _)| *also == word).map_or(word, |(_, name)| name)
}
