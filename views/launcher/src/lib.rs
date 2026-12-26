//! The launcher's core (plan/design/08-session-ui.md D08.10): the index of its sources, the
//! matcher, the ranking and the resolver that turns the selected row into an action holding
//! an argv. No drawing code: a skin draws what `rank::rank` returns and runs what
//! `resolve::resolve` returns. `rang launcher query` prints both without running anything.
//!
//! - `index`: the rows of the five sources (programs, applications, views, system actions,
//!   installable commands), read once, and each row's frecency and pin.
//! - `cache`: what of the index is kept between two starts, and why not more.
//! - `desktop`: `.desktop` files and their `Exec` line as an argv.
//! - `history`: the history file and the settings file of one user.
//! - `query`: the typed line as words.
//! - `matcher`: the match class of a word against a name.
//! - `rank`: the order of the rows for a line, and the home state.
//! - `resolve`: the action of a row; the one constructor of the shell row.
//! - `json`, `cli`, `bench`: the output and the two verbs of `rang launcher`.
pub mod bench;
pub mod cache;
pub mod cli;
pub mod desktop;
pub mod history;
pub mod index;
pub mod json;
pub mod matcher;
pub mod query;
pub mod rank;
pub mod resolve;

#[cfg(test)]
mod tests;
