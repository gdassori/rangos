//! Generates the CI report site from runs/<id>/ (run.json, screenshots, showcase, film).
//!
//! Usage: ci-pages <site_root>
//!        ci-pages --limits     prints the limits below, one `name value` per line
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
//! site/check.py checks that, and that everything a page names is there.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

mod ansi;
mod charts;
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
/// The latest runs that keep their film; site/film.py has the same number (site/test.py
/// compares them).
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

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--limits" => {
            println!("max_runs {MAX_RUNS}\nfilm_runs {FILM_RUNS}");
            println!("thumb_width {}\nthumb_max_bytes {}", thumb::MAX_SIDE, thumb::MAX_BYTES);
            ExitCode::SUCCESS
        }
        [root] if !root.to_string_lossy().starts_with('-') => match generate(Path::new(root)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("ci-pages: {}: {e}", root.to_string_lossy());
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage: ci-pages <site_root> | --limits");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
