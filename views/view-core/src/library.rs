// SPDX-License-Identifier: Apache-2.0
//! Read-only discovery of saved and shipped views. No view is executed here.
use crate::parse::lex_line;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
}

/// The first statement must be a literal view title.
pub fn view_title(src: &str) -> Option<String> {
    for (n, line) in src.lines().enumerate() {
        let words = lex_line(line, n + 1).ok()?;
        if words.is_empty() {
            continue;
        }
        let header = words.len() == 2 && !words[0].quoted && words[0].text == "view" && words[1].quoted;
        return (header && words[1].placeholders().next().is_none()).then(|| words[1].text.clone());
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub title: String,
    pub user: bool,
}

/// Directories are in increasing precedence. A user file with a bad title still
/// shadows a shipped file: opening its name would also select the user file.
/// Only top-level regular files are considered, never archived or scratch files.
pub fn scan(dirs: &[(PathBuf, bool)]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dir, user) in dirs.iter().rev() {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().and_then(|n| n.strip_suffix(".view")).filter(|n| valid_name(n)).map(str::to_owned) else { continue };
            let path = entry.path();
            if !path.is_file() || !seen.insert(name.clone()) {
                continue;
            }
            if let Some(title) = fs::read_to_string(path).ok().and_then(|src| view_title(&src)) {
                out.push(Entry { name, title, user: *user });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// All whitespace-separated words must occur in the name or title.
pub fn matches(entry: &Entry, query: &str) -> bool {
    let title = entry.title.to_lowercase();
    query.split_whitespace().map(str::to_lowercase)
        .all(|word| entry.name.contains(&word) || title.contains(&word))
}

pub fn standard_dirs(id: &str, home: Option<&Path>) -> Vec<(PathBuf, bool)> {
    let mut dirs = vec![(Path::new("/usr/share").join(id).join("views"), false)];
    if let Some(home) = home {
        dirs.push((home.join(".local/share").join(id).join("views"), true));
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn saved_views_shadow_shipped_and_only_active_names_are_listed() {
        let root = Fixture(std::env::temp_dir().join(format!("vw-index-{}-{}", std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
        fs::create_dir(&root.0).unwrap();
        let shipped = root.0.join("shipped");
        let user = root.0.join("user");
        fs::create_dir(&shipped).unwrap();
        fs::create_dir_all(user.join("archive")).unwrap();
        fs::create_dir_all(user.join(".scratch")).unwrap();
        for (dir, file, source) in [
            (&shipped, "disk.view", "view \"Disk\"\n"),
            (&shipped, "hidden.view", "view \"Hidden\"\n"),
            (&shipped, "wifi.view", "view \"Wi-Fi networks\"\n"),
            (&user, "disk.view", "# comment\nview \"Storage usage\"\n"),
            (&user, "hidden.view", "broken\n"),
            (&user, "Bad.view", "view \"Invalid name\"\n"),
            (&user, "archive/old.view", "view \"Old\"\n"),
            (&user, ".scratch/draft.view", "view \"Draft\"\n"),
        ] { fs::write(dir.join(file), source).unwrap(); }
        let entries = scan(&[(shipped, false), (user, true)]);
        assert_eq!(entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), vec!["disk", "wifi"]);
        assert_eq!(entries[0].title, "Storage usage");
        assert!(entries[0].user && !entries[1].user);
        assert!(matches(&entries[0], "DISK usage"));
        assert!(!matches(&entries[0], "disk wifi"));
        assert!(matches(&entries[1], ""));
    }
}
