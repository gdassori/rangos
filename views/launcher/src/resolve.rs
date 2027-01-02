//! The resolver (D08.10, "What Enter does" and "Security"): from the selected row and the
//! typed line to an action, without running it.
//!
//! The rule is argv, never a shell. An action that runs something holds an argv whose
//! first element is an absolute path; every other element is either a word the user typed
//! (after quote removal, nothing expanded) or an element of the row's own command. No text
//! of a source is ever joined into a string that a shell reads. The one exception the
//! design allows is the row `Run in a shell`: `shell_argv` below is the only constructor
//! of an argv for a shell, and the line it takes is the typed one, never a row.
//!
//! Which shell: the login shell of the account, read from the account database for the
//! user the launcher runs as (finding F71; `account`). No shell is named in this crate.
use crate::index::{self, Index, Kind, Row, Target};
use crate::query::Query;
use std::path::Path;
use view_core::commands;

/// What Enter on a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Run this argv. `terminal`: a text program (in the foreground of a console, in a
    /// terminal window on the desktop); otherwise a graphical program, started detached.
    /// `confirm`: ask `y/N` first (the power rows).
    Run { argv: Vec<String>, terminal: bool, confirm: bool },
    /// A system action whose verb does nothing in this version: this is what the design has
    /// it run. It is shown and never run.
    NotBuilt { argv: Vec<String>, confirm: bool },
    /// The command is not installed: nothing runs. The choice `[a] install`, `[t] try` is
    /// offered, the argv of each coming from `ao which --json <name>`; after it, `then`
    /// (the command as typed, with its arguments) runs.
    Offer { name: String, target: commands::Target, then: Vec<String> },
    /// The same program under another name: the real name is offered.
    Alias { command: String },
    /// A note of the commands database: its text is shown, nothing runs.
    Note { text: String },
}

impl Action {
    /// Why a system action that is not built runs nothing, as a sentence.
    pub fn why_not(&self) -> Option<String> {
        match self {
            Action::NotBuilt { argv, .. } => Some(format!("rang {} does nothing in this version: nothing was run", argv.get(1).map_or("", String::as_str))),
            _ => None,
        }
    }
}

/// The argv of a shell, the only one built in this crate. With a typed line (the row `Run
/// in a shell`): the line as ONE element, for the shell to read. Without: a login shell
/// by itself (the system action `shell`, `M-Enter` in an empty box).
fn shell_argv(shell: String, typed: Option<&Query>) -> Vec<String> {
    match typed {
        Some(q) => vec![shell, "-lc".to_string(), q.line.clone()],
        None => vec![shell, "-l".to_string()],
    }
}

/// The login shell of the account, or why the shell rows run nothing.
fn login_shell(index: &Index) -> Result<String, String> {
    let Some(shell) = index.shell.as_deref() else {
        return Err("the account database names no login shell for this user".to_string());
    };
    if !shell.starts_with('/') {
        return Err(format!("{shell}: the login shell of the account is not an absolute path"));
    }
    if !index::executable_file(Path::new(shell)) {
        return Err(format!("{shell}: the login shell of the account is not there or cannot be run"));
    }
    Ok(shell.to_string())
}

/// A login shell by itself, as an action: what `M-Enter` starts in an empty box.
pub fn shell(index: &Index) -> Result<Action, String> {
    Ok(Action::Run { argv: shell_argv(login_shell(index)?, None), terminal: true, confirm: false })
}

fn which(index: &Index, name: &str) -> Result<String, String> {
    index.which(name).map(str::to_string).ok_or_else(|| format!("{name} is not installed"))
}

/// The row of the agent: `rang agent start <id> -- <the line>`, the line as ONE element, which
/// `rang` hands to the agent as one argument. The id is the one the row names, so that the
/// text goes nowhere else if another agent is chosen meanwhile. The line is not split: it is
/// prose, and an apostrophe in it is not an open quote. With no agent the line goes nowhere.
fn agent(index: &Index, q: &Query) -> Result<Action, String> {
    let mut argv = vec![which(index, "rang")?, "agent".to_string()];
    match &index.agent {
        None => argv.push("login".to_string()),
        Some(id) => {
            argv.extend(["start".to_string(), id.clone()]);
            if !q.is_empty() {
                argv.extend(["--message".to_string(), q.line.clone()]);
            }
        }
    }
    Ok(Action::Run { argv, terminal: true, confirm: false })
}

/// The action of `row` for the line `q`. `Err` is why the row cannot run, as a sentence.
pub fn resolve(index: &Index, row: &Row, q: &Query) -> Result<Action, String> {
    if let (Some(e), false) = (&q.error, row.target == Target::Agent) {
        return Err(format!("the line does not split into words: {e}"));
    }
    // Words typed after the name are the arguments, each one element, of a row that takes any.
    let typed = || q.args.iter().cloned();
    let action = match &row.target {
        Target::Program { path } => {
            Action::Run { argv: std::iter::once(path.clone()).chain(typed()).collect(), terminal: true, confirm: false }
        }
        Target::App { argv, terminal } => {
            Action::Run { argv: argv.iter().cloned().chain(typed()).collect(), terminal: *terminal, confirm: false }
        }
        // On the desktop in a window of its own (D07.4), if that program is there; it opens the
        // terminal window itself when it cannot have one.
        Target::View => match index.which("vw-gui").filter(|_| index.graphical) {
            Some(gui) => Action::Run { argv: vec![gui.to_string(), row.name.clone()], terminal: false, confirm: false },
            None => Action::Run { argv: vec![which(index, "vw")?, "run".into(), row.name.clone()], terminal: true, confirm: false },
        },
        Target::System { argv: Some(command), built, confirm } => {
            let mut argv = vec![which(index, command[0])?];
            argv.extend(command[1..].iter().map(|s| s.to_string()));
            if *built {
                // The lock has the whole screen and nothing to say in a window, which would still be
                // there when the screen is opened again. (When it fails it sends a notification.)
                let terminal = !(index.graphical && *command == ["rang", "lock"]);
                Action::Run { argv, terminal, confirm: *confirm }
            } else {
                Action::NotBuilt { argv, confirm: *confirm }
            }
        }
        Target::System { argv: None, .. } => return Err("no command is defined for this row yet".into()),
        Target::Install(commands::Target::Alias { command }) => Action::Alias { command: command.clone() },
        Target::Install(commands::Target::Note { text }) => Action::Note { text: text.clone() },
        Target::Install(target) => {
            Action::Offer { name: row.name.clone(), target: target.clone(), then: std::iter::once(row.name.clone()).chain(typed()).collect() }
        }
        Target::Shell => Action::Run { argv: shell_argv(login_shell(index)?, Some(q)), terminal: true, confirm: false },
        Target::LoginShell => shell(index)?,
        // The desktop's session ends with its compositor, and every window with it: asked first.
        Target::LogOut if index.graphical => Action::Run { argv: vec![which(index, "swaymsg")?, "exit".into()], terminal: true, confirm: true },
        // The launcher a login started is left instead (`state::leaves`): there is no argv.
        Target::LogOut => return Err("only the launcher that a login started can end the session".into()),
        Target::Directory => return Err("a directory".into()),
        Target::Agent => agent(index, q)?,
        // Only the name: who asks for the secret and gets it is `rang vault`. A console has no
        // clipboard, and what is shown there does not stay.
        Target::Vault => {
            let does: &[&str] = if index.graphical { &["copy"] } else { &["show", "--briefly"] };
            let argv = [which(index, "rang")?, "vault".into()].into_iter().chain(does.iter().map(|s| s.to_string())).chain([row.name.clone()]);
            Action::Run { argv: argv.collect(), terminal: !index.graphical, confirm: false }
        }
    };
    if let Action::Run { argv, .. } = &action {
        if !argv[0].starts_with('/') {
            return Err(format!("{}: not an absolute path", argv[0]));
        }
    }
    debug_assert!(row.kind != Kind::Shell || q.shell_syntax);
    Ok(action)
}
