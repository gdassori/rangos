//! What the unit tests are made of: a site in a directory of its own, and pictures.

use crate::run::{self, Run};
use crate::{generate, thumb, Site};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A site directory, deleted with its value.
pub struct TestSite {
    pub root: PathBuf,
}

impl TestSite {
    pub fn new() -> TestSite {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!("ci-pages-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let root = std::env::temp_dir().join(name);
        fs::create_dir_all(root.join("runs")).unwrap();
        TestSite { root }
    }

    pub fn run(&self, id: &str, json: &str) -> PathBuf {
        let dir = self.root.join("runs").join(id);
        fs::create_dir_all(dir.join("showcase")).unwrap();
        fs::write(dir.join("run.json"), json).unwrap();
        dir
    }

    pub fn build(&self) {
        generate(&self.root).unwrap();
    }

    pub fn page(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
}

impl Drop for TestSite {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Calls `f` with a site of these runs (newest first), which have no files.
pub fn with_runs<T>(runs: &[(&str, &str)], f: impl Fn(&Site) -> T) -> T {
    let runs: Vec<Run> = runs.iter().map(|(id, json)| Run::new(id, PathBuf::from("no/such/dir"), json)).collect();
    f(&Site { root: Path::new(""), runs: &runs, thumbs: &HashMap::new(), repo: "https://example.org/o/r".into() })
}

pub fn one(json: &str) -> Run {
    run::Run::new("7", PathBuf::from("no/such/dir"), json)
}

/// A PNG of w x h in three colours; `colour` gives each pixel.
pub fn png(w: u32, h: u32, mut colour: impl FnMut(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let data: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| colour(x, y)).collect();
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, w, h);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    out
}

/// A PNG whose header promises w x h and which has no picture.
pub fn hollow(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let encoder = png::Encoder::new(&mut out, w, h);
    drop(encoder.write_header().unwrap());
    out
}

/// A screen: even areas, lines, and a few hundred colours.
pub fn screen(x: u32, y: u32) -> [u8; 3] {
    match (x / 7 + y / 3) % 5 {
        0 => [20, 22, 28],
        1 => [(x % 200) as u8, (y % 180) as u8, 90],
        _ => [240, 240, 240],
    }
}

pub fn thumbs(site: &TestSite, id: &str) -> thumb::Thumbs {
    let runs = run::load_all(&site.root).unwrap();
    thumb::of_run(runs.iter().find(|r| r.id == id).unwrap())
}
