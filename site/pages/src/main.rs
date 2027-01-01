//! Generates the CI report site from runs/<id>/ (run.json, screenshots, showcase, film).
//!
//! Usage: ci-pages <site_root>
//!        ci-pages --check [--only-run <id>] <site_root>
//!                              checks the pages (src/check.rs) and writes nothing: one line
//!                              per problem on stderr, exit 1 if there is any
//!
//! Writes index.html (the latest run, then the runs before it as cards), history.html (totals,
//! results and trends over time, every kept run) and runs/<id>/index.html. Makes the
//! thumbnails of the pictures (runs/<id>/thumb/, src/thumb.rs) that are not there yet. Deletes
//! the directory of any run beyond the latest MAX_RUNS, and the film of any run beyond the
//! latest FILM_RUNS, so that the site as it is served does not grow without bound.
//!
//! What a run records is described in site/lib.py and site/film.py. Every field may be missing
//! or of the wrong type: the page then has a dash, or says that the run did not record it. A
//! picture that cannot be made smaller is shown as it is and named on stderr. The pages load
//! nothing from elsewhere and run no script but the one of the film (site/film-seek.html);
//! site/check.py checks that, and that everything a page names is there; --check checks the
//! thumbnails, the alt of every image and the links inside a page.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

mod ansi;
mod charts;
mod check;
mod film;
mod history;
#[allow(dead_code)] // the callers of cli/ also write JSON and take objects apart
#[path = "../../../cli/src/json.rs"]
mod json;
mod page;
mod run;
mod tests_section;
mod text;
mod thumb;
mod timings;

use run::Run;
use thumb::Thumbs;

/// The runs the site keeps: one more deletes the oldest. Also in README.md.
pub const MAX_RUNS: usize = 50;
/// The latest runs that keep their film; site/film.py has the same number
/// (src/tests.rs compares them).
pub const FILM_RUNS: usize = 12;

/// What every page is made of: the runs, newest first, and their thumbnails.
pub struct Site<'a> {
    pub root: &'a Path,
    pub runs: &'a [Run],
    pub thumbs: &'a HashMap<String, Thumbs>,
    /// The repository on the web, "" when the environment does not say.
    pub repo: String,
}

/// PRODUCT_NAME of the recipe this generator was built from.
pub fn product_name() -> &'static str {
    include_str!("../../../recipe.conf")
        .lines()
        .find_map(|l| l.strip_prefix("PRODUCT_NAME="))
        .map_or("", |v| v.trim().trim_matches('"'))
}

fn repo_url() -> String {
    let server = std::env::var("GITHUB_SERVER_URL").unwrap_or_else(|_| "https://github.com".into());
    match std::env::var("GITHUB_REPOSITORY") {
        Ok(repo) if !repo.is_empty() => format!("{server}/{repo}"),
        _ => String::new(),
    }
}

/// Deletes the runs beyond the latest MAX_RUNS and the films beyond the latest FILM_RUNS.
fn prune(runs: &mut Vec<Run>) -> io::Result<()> {
    for run in runs.drain(MAX_RUNS.min(runs.len())..) {
        fs::remove_dir_all(&run.dir)?;
        println!("ci-pages: pruned run {} (beyond the latest {MAX_RUNS})", run.id);
    }
    for run in runs.iter().skip(FILM_RUNS) {
        for name in [film::FILM_NAME, film::POSTER_NAME] {
            let path = run.dir.join(name);
            if path.is_file() {
                fs::remove_file(path)?;
                println!("ci-pages: removed {name} of run {} (beyond the latest {FILM_RUNS})", run.id);
            }
        }
    }
    Ok(())
}

fn generate(root: &Path) -> io::Result<()> {
    let mut runs = run::load_all(root)?;
    prune(&mut runs)?;
    let mut thumbs = HashMap::new();
    let (mut made, mut kept) = (0, 0);
    for run in &runs {
        let of_run = thumb::of_run(run);
        made += of_run.made;
        kept += of_run.kept;
        thumbs.insert(run.id.clone(), of_run);
    }
    let site = Site { root, runs: &runs, thumbs: &thumbs, repo: repo_url() };
    for (i, run) in runs.iter().enumerate() {
        fs::write(run.dir.join("index.html"), page::run_page(&site, i))?;
    }
    fs::write(root.join("index.html"), page::index_page(&site))?;
    fs::write(root.join("history.html"), history::page(&site))?;
    println!(
        "ci-pages: wrote index.html, history.html and {} run page(s); {made} thumbnail(s) made, {kept} kept",
        runs.len()
    );
    Ok(())
}

/// Prints what the check found; true if nothing that decides is wrong.
fn run_check(root: &Path, only: Option<&str>) -> io::Result<bool> {
    let report = check::check(root, only)?;
    if let (Some(id), false) = (only, report.noted.is_empty()) {
        println!("ci-pages: note: {} problem(s) of other pages, not judged for run {id}:", report.noted.len());
        for problem in &report.noted {
            println!("ci-pages: note:   {problem}");
        }
    }
    if report.judged.is_empty() {
        println!("ci-pages: check ok, {}", report.seen);
        return Ok(true);
    }
    eprintln!("ci-pages: {} problem(s):", report.judged.len());
    for problem in &report.judged {
        eprintln!("  {problem}");
    }
    Ok(false)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (root, done) = match args[..] {
        ["--check", root] if !root.starts_with('-') => (root, run_check(Path::new(root), None)),
        ["--check", "--only-run", id, root] if !id.is_empty() => (root, run_check(Path::new(root), Some(id))),
        [root] if !root.starts_with('-') => (root, generate(Path::new(root)).map(|()| true)),
        _ => {
            eprintln!("usage: ci-pages <site_root> | --check [--only-run <id>] <site_root>");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("ci-pages: {root}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
