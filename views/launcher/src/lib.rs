//! The launcher (plan/design/08-session-ui.md D08.10): one core and its skins.
//!
//! The core is the index of the sources, the matcher, the ranking and the resolver that
//! turns the selected row into an action holding an argv. It draws nothing and runs
//! nothing: `rang launcher query` prints what `rank::rank` and `resolve::resolve` return,
//! and with `--json` what `ao` answers for a command that is not installed.
//!
//! - `index`: the rows of the five sources (programs, applications, views, system actions,
//!   installable commands), read once, and each row's frecency and pin.
//! - `cache`: what of the index is kept between two starts, and why not more.
//! - `desktop`: `.desktop` files and their `Exec` line as an argv.
//! - `history`: the history file and the settings file of one user.
//! - `account`: the login shell of the user, from the account database.
//! - `query`: the typed line as words.
//! - `matcher`: the match class of a word against a name.
//! - `rank`: the order of the rows for a line, and the home state.
//! - `resolve`: the action of a row; the one constructor of a shell's argv.
//! - `system`: the table of the system actions.
//! - `ao`: how a command that is not installed gets here, as `ao which --json` says it.
//! - `json`, `cli`, `bench`: the output and the two verbs of `rang launcher`.
//!
//! The text skin and the plain mode (`rang launcher` with no verb) are built on it:
//!
//! - `state`: the box: the typed line, the rows, the selection, what each key does.
//! - `draw`: the box as cells of a terminal (ratatui), 76 columns wide.
//! - `text`: the loop on a real terminal: keys in, frames out, a program in the foreground.
//! - `plain`: the line prompt for a terminal that cannot address the cursor.
//! - `job`: a program in the foreground of the terminal, and the terminal back.
//! - `status`: the status fields under the box.
//! - `window`: a program in a window of its own: of tmux, for the launcher in a popup; of the
//!   desktop, in a terminal or by itself.
//! - `resident`: the launcher's window on the desktop: shown, hidden, and the socket for it.
//! - `keys`: the table of the keys.
//! - `session`: the flags, and which of the two modes runs.
//!
//! `surface` (the desktop's layer-surface skin, T08.19) is compiled only with the `surface`
//! cargo feature, which the desktop variant enables; without it the core and the foot-hosted
//! text skin keep the 1.5 MiB ceiling of D08.10.
pub mod account;
pub mod ao;
pub mod bench;
pub mod cache;
pub mod cli;
pub mod desktop;
pub mod draw;
pub mod history;
pub mod index;
pub mod job;
pub mod json;
pub mod keys;
mod look_state;
pub mod matcher;
pub mod plain;
pub mod query;
pub mod rank;
pub mod resident;
pub mod resolve;
pub mod session;
pub mod state;
pub mod status;
#[cfg(feature = "surface")]
pub mod surface;
pub mod system;
pub mod text;
pub mod window;

#[cfg(test)]
mod skin_tests;
#[cfg(test)]
mod tests;
