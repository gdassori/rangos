// SPDX-License-Identifier: Apache-2.0
//! Views: declarative UIs over CLIs. Spec: plan/views-spec.md.
pub mod ast;
pub mod check;
pub mod expand;
pub mod parse;
pub mod runtime;

pub use ast::*;
pub use parse::Diag;

/// Parse and check one view source; returns the AST and all diagnostics
/// (errors and warnings) sorted by position.
pub fn load(src: &str) -> (View, Vec<Diag>) {
    let (v, mut d) = parse::parse(src);
    if !d.iter().any(|x| !x.warn) {
        d.extend(check::check(&v));
    }
    d.sort_by_key(|x| (x.line, x.col));
    (v, d)
}
