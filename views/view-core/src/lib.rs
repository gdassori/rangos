//! Views: declarative UIs over CLIs. Spec: plan/views-spec.md.
pub mod ast;
pub mod broker;
pub mod catalog;
pub mod check;
pub mod commands;
pub mod exec;
pub mod expand;
pub mod library;
pub mod live;
pub mod model;
pub mod open;
pub mod parse;
pub mod policy;
pub mod provenance;
pub mod runtime;
pub mod sanitize;
pub mod stages;
pub mod tiles;
pub mod ui;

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

/// A view that was not written on this machine carries a provenance header among its
/// first comment lines, `#! from <url> sha256=<hex>` (D07.11). Such a view is untrusted:
/// a renderer asks before every action (`Model::confirm_all`).
pub fn imported(src: &str) -> bool {
    src.lines()
        .map(str::trim)
        .take_while(|l| l.is_empty() || l.starts_with('#'))
        .any(|l| l.starts_with("#! from "))
}
