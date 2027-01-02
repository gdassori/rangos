//! `ci-pages --check`: what the pages must be so that their thumbnails, their images and the
//! links inside a page can be relied on. site/check.py checks the rest of the site.
//!
//! - Every picture a page loads from a thumb/ directory is there, is a whole PNG of at most
//!   MAX_SIDE pixels a side and MAX_BYTES bytes (src/thumb.rs), and stands in a link to the
//!   picture it was made of or, where it stands for a run, to the page of that run. A page may
//!   show a picture itself instead; where it stands for a run it is one of that run and keeps
//!   the same bounds.
//! - A card says "no picture" only of a run that lists none, and that a picture is not usable
//!   only of a run that lists some, none of which can be shown there.
//! - Every image says with alt what it is, or that it says nothing (alt="").
//! - A link to a place of its own page (a section, the row of a failed test) finds it.
//!
//! With --only-run (a branch, which publishes nothing; F101) the page of that run decides, and
//! index.html and history.html, which the branch made whatever run they show. What is wrong
//! with any other page is a note: main published it, and a branch may be older than its form.

use crate::run::Run;
use crate::text::unesc;
use crate::thumb::{self, MAX_BYTES, MAX_SIDE};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// An opening or closing tag (`/a`), its name in small letters.
#[derive(Debug, PartialEq)]
pub struct Tag<'a> {
    pub name: String,
    pub attrs: Vec<(String, &'a str)>,
}

impl Tag<'_> {
    fn attr(&self, name: &str) -> Option<String> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| unesc(v))
    }
}

/// One attribute at the start of `s`, and what follows it.
fn attribute(s: &str) -> ((String, &str), &str) {
    let end = s.find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>')).unwrap_or(s.len());
    let (name, rest) = s.split_at(end);
    let name = name.to_ascii_lowercase();
    let Some(value) = rest.trim_ascii_start().strip_prefix('=') else { return ((name, ""), rest) };
    let value = value.trim_ascii_start();
    for quote in ['"', '\''] {
        if let Some(inner) = value.strip_prefix(quote) {
            let (value, rest) = inner.split_once(quote).unwrap_or((inner, ""));
            return ((name, value), rest);
        }
    }
    let end = value.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(value.len());
    ((name, &value[..end]), &value[end..])
}

/// The tags of a page in order, without those in comments, scripts and styles.
pub fn tags(page: &str) -> Vec<Tag<'_>> {
    let mut out = Vec::new();
    let mut rest = page;
    while let Some((_, after)) = rest.split_once('<') {
        if let Some(comment) = after.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, r)| r);
            continue;
        }
        let closing = usize::from(after.starts_with('/'));
        let end = after[closing..].find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'));
        let end = end.map_or(after.len(), |at| closing + at);
        let name = after[..end].to_ascii_lowercase();
        rest = &after[end..];
        if !name.trim_start_matches('/').starts_with(|c: char| c.is_ascii_alphabetic()) {
            rest = after;
            continue;
        }
        let mut attrs = Vec::new();
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '='));
            if rest.is_empty() || rest.starts_with('>') {
                break;
            }
            let (attr, after) = attribute(rest);
            attrs.push(attr);
            rest = after;
        }
        if name == "script" || name == "style" {
            rest = rest.find(&format!("</{name}")).map_or("", |at| &rest[at..]);
        }
        out.push(Tag { name, attrs });
    }
    out
}

/// Where a link of a page in `dir` leads, as the parts of a path in the site; None if out of it.
fn place(dir: &[&str], link: &str) -> Option<Vec<String>> {
    if link.starts_with('/') {
        return None;
    }
    let mut parts: Vec<String> = dir.iter().map(|p| p.to_string()).collect();
    for part in link.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part.into()),
        }
    }
    Some(parts)
}

/// What is wrong with the thumbnail `src`, which stands in a link to `link`.
fn thumbnail(root: &Path, dir: &[&str], src: &str, link: Option<&str>) -> Vec<String> {
    let mut problems = Vec::new();
    let path = place(dir, src);
    let leads_right = path.as_ref().is_some_and(|path| {
        let Some(at) = path.iter().rposition(|p| p == "thumb") else { return false };
        let run = &path[..at];
        let picture = [run, &path[at + 1..]].concat();
        let page = [run, &["index.html".to_string()]].concat();
        link.and_then(|l| place(dir, l)).is_some_and(|to| to == picture || to == page)
    });
    if !leads_right {
        problems.push(format!("the thumbnail {src} does not lead to its full picture, nor to its run"));
    }
    match path.map(|p| fs::read(root.join(p.join("/")))) {
        Some(Ok(data)) => {
            if let Err(why) = thumb::whole(&data) {
                problems.push(format!(
                    "the thumbnail {src} is not a whole PNG of at most {MAX_SIDE} pixels a side and {MAX_BYTES} bytes: {why}"
                ));
            }
        }
        Some(Err(why)) => problems.push(format!("the thumbnail {src} is not there: {why}")),
        None => problems.push(format!("the thumbnail {src} is not in the site")),
    }
    problems
}

/// The directory of the run, as the parts of its path, to whose page `link` leads.
fn run_of(dir: &[&str], link: Option<&str>) -> Option<Vec<String>> {
    let mut path = place(dir, link?)?;
    let page = path.pop()?;
    (page == "index.html" && path.len() >= 2 && path[path.len() - 2] == "runs").then_some(path)
}

/// What is wrong with the picture `src`, no thumbnail, which stands for the run in `run`.
fn cover(root: &Path, dir: &[&str], src: &str, run: &[String]) -> Option<String> {
    let Some(path) = place(dir, src).filter(|p| p.starts_with(run)) else {
        return Some(format!("the picture {src} stands for a run and is none of that run"));
    };
    match fs::read(root.join(path.join("/"))) {
        Ok(data) => thumb::whole(&data).err().map(|why| {
            format!(
                "the picture {src} stands for a run and is not a whole PNG of at most {MAX_SIDE} pixels a side and {MAX_BYTES} bytes: {why}"
            )
        }),
        Err(why) => Some(format!("the picture {src} is not there: {why}")),
    }
}

/// What is wrong with a card of the run in `run` that shows no picture; `unusable`: it says that
/// there is one. A run whose run.json cannot be read is for site/check.py.
fn no_cover(root: &Path, run: &[String], unusable: bool) -> Option<String> {
    let dir = root.join(run.join("/"));
    let id = run.last()?;
    let text = fs::read(dir.join("run.json")).ok()?;
    let pictures = thumb::pictures(&Run::new(id, dir.clone(), &String::from_utf8_lossy(&text)));
    if let Some(picture) = pictures.iter().find(|p| thumb::usable(&dir.join(p))) {
        return Some(format!("run {id} is shown without a picture and has one that can be used: {picture}"));
    }
    match (unusable, pictures.first()) {
        (false, Some(picture)) => Some(format!("run {id} is said to have no picture and lists one that cannot be used: {picture}")),
        (true, None) => Some(format!("run {id} is said to have a picture that cannot be used and lists none")),
        _ => None,
    }
}

/// What was looked at.
#[derive(Default)]
struct Seen {
    pages: usize,
    images: usize,
    thumbs: usize,
    links: usize,
}

/// What is wrong with the page at `rel` whose text is `page`.
fn page_problems(root: &Path, rel: &str, page: &str, seen: &mut Seen) -> Vec<String> {
    let dir: Vec<&str> = rel.split('/').collect();
    let dir = &dir[..dir.len() - 1];
    let tags = tags(page);
    let ids: HashSet<String> = tags.iter().filter_map(|t| t.attr("id")).collect();
    let mut problems = Vec::new();
    let mut link = None;
    for tag in &tags {
        let href = tag.attr("href");
        if let Some(id) = href.as_deref().and_then(|h| h.strip_prefix('#')) {
            seen.links += 1;
            if !ids.contains(id) {
                problems.push(format!("a link to a place the page does not have: #{id}"));
            }
        }
        match tag.name.as_str() {
            "a" => link = href,
            "/a" => link = None,
            "img" => {
                seen.images += 1;
                let src = tag.attr("src").unwrap_or_default();
                if tag.attr("alt").is_none() {
                    problems.push(format!("an image without alt: {src}"));
                }
                if src.split('/').any(|p| p == "thumb") {
                    seen.thumbs += 1;
                    problems.extend(thumbnail(root, dir, &src, link.as_deref()));
                } else if let Some(run) = run_of(dir, link.as_deref()) {
                    problems.extend(cover(root, dir, &src, &run));
                }
            }
            "span" => {
                let class = tag.attr("class").unwrap_or_default();
                let has = |name| class.split_ascii_whitespace().any(|c| c == name);
                if let Some(run) = run_of(dir, link.as_deref()).filter(|_| has("nopic")) {
                    problems.extend(no_cover(root, &run, has("unusable")));
                }
            }
            _ => {}
        }
    }
    problems
}

/// The paths of the *.html files under `dir`, hidden ones left out.
fn pages_under(dir: &Path, rel: &str, out: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let (path, rel) = (entry.path(), format!("{rel}{name}"));
        if name.starts_with('.') {
            continue;
        } else if path.is_dir() {
            pages_under(&path, &format!("{rel}/"), out)?;
        } else if name.ends_with(".html") {
            out.push(rel);
        }
    }
    Ok(())
}

/// What the check says: the problems that decide, those that are only noted, and what was seen.
pub struct Report {
    pub judged: Vec<String>,
    pub noted: Vec<String>,
    pub seen: String,
}

/// Checks the site; `only`: the run whose page decides, with the two shared pages.
pub fn check(root: &Path, only: Option<&str>) -> io::Result<Report> {
    let mut pages = Vec::new();
    pages_under(root, "", &mut pages)?;
    if pages.is_empty() {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no *.html files found"));
    }
    pages.sort();
    let (mut judged, mut noted, mut seen) = (Vec::new(), Vec::new(), Seen::default());
    if let Some(id) = only {
        let run: PathBuf = [root, Path::new("runs"), Path::new(id), Path::new("run.json")].iter().collect();
        if !run.is_file() {
            judged.push(format!("{}: run {id} is not in the site", root.display()));
        }
    }
    for rel in &pages {
        let path = root.join(rel);
        let problems = match fs::read_to_string(&path) {
            Ok(page) => page_problems(root, rel, &page, &mut seen),
            Err(why) => vec![format!("it cannot be read: {why}")],
        };
        seen.pages += 1;
        let decides = only.is_none_or(|id| {
            matches!(rel.as_str(), "index.html" | "history.html") || *rel == format!("runs/{id}/index.html")
        });
        let to = if decides { &mut judged } else { &mut noted };
        to.extend(problems.into_iter().map(|p| format!("{}: {p}", path.display())));
    }
    let Seen { pages, images, thumbs, links } = seen;
    let seen = format!("{pages} page(s), {images} image(s), {thumbs} of them thumbnails, {links} link(s) inside a page");
    Ok(Report { judged, noted, seen })
}
