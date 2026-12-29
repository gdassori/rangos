// SPDX-License-Identifier: Apache-2.0
//! Save a validated, user-authored draft without running the view.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn user_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).ok_or("HOME is not set")?;
    let home = fs::canonicalize(home).map_err(|e| format!("HOME: {e}"))?;
    let id = view_core::open::product_id(Path::new("/")).ok_or("product id unavailable")?;
    if id == "." || id == ".." || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err("invalid product id".into());
    }
    let dir = home.join(".local/share").join(id).join("views");
    if fs::canonicalize(&dir).map_err(|e| format!("views directory: {e}"))? != dir {
        return Err("views directory must not be redirected".into());
    }
    Ok(dir)
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("git");
    // An inherited repository or index location must not redirect a view commit.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    let out = command.arg("-C").arg(dir).args(args).output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git {}: {}", args[0],
            String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn ensure_repo(dir: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(dir.join(".git"));
    match meta {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err("views .git must be a local directory".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            git(dir, &["init", "--quiet"])?;
        }
        Err(e) => return Err(format!("views .git: {e}")),
    }
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    if Path::new(top.trim_end_matches('\n')) != dir {
        return Err("views directory is not its own git worktree".into());
    }
    Ok(())
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Publish complete bytes without replacing an existing view, even if another save wins
/// the race. The temporary inode lives in the same directory as the destination.
fn publish(dir: &Path, target: &Path, bytes: &[u8]) -> io::Result<()> {
    for _ in 0..32 {
        let path = dir.join(format!(".save-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let temporary = Temp(path);
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        return fs::hard_link(&temporary.0, target);
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "cannot allocate temporary view"))
}

pub fn save(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("name must contain only lowercase ASCII letters, digits and hyphens".into());
    }
    let dir = user_dir()?;
    let scratch = dir.join(".scratch");
    if fs::canonicalize(&scratch).map_err(|e| format!("scratch: {e}"))? != scratch {
        return Err("scratch directory must not be redirected".into());
    }
    let filename = format!("{name}.view");
    let draft = scratch.join(&filename);
    let target = dir.join(&filename);
    if !fs::symlink_metadata(&draft).map_err(|e| format!("draft: {e}"))?.is_file() {
        return Err("draft must be a regular file".into());
    }
    let src = fs::read_to_string(&draft).map_err(|e| format!("draft: {e}"))?;
    let (_, diags) = view_core::load(&src);
    for d in &diags {
        let level = if d.warn { "warning" } else { "error" };
        eprintln!("{}", view_core::sanitize::line(&format!("{}:{}:{}: {level}: {}", draft.display(), d.line, d.col, d.msg)));
    }
    if diags.iter().any(|d| !d.warn) {
        return Err("draft failed check; nothing saved".into());
    }
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err("a saved view already exists; draft retained".into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("destination: {e}")),
    }
    ensure_repo(&dir)?;
    // A missing working-tree file can still have user-authored content in the index.
    // Refuse to replace it; the user can resolve the existing entry explicitly.
    if !git(&dir, &["ls-files", "--stage", "--", &filename])?.is_empty() {
        return Err("a view already exists in the Git index; draft retained".into());
    }
    // A staged deletion has no index entry, but is still a pending user change.
    if !git(&dir, &["diff", "--cached", "--name-only", "--", &filename])?.is_empty() {
        return Err("a view has pending staged changes; draft retained".into());
    }
    publish(&dir, &target, src.as_bytes()).map_err(|e| format!("save: {e}; draft retained"))?;
    // Commit only the requested file; do not include unrelated staged changes.
    // If Git fails, preserve both copies rather than guessing how to undo user state.
    let message = format!("view: add {name}");
    git(&dir, &["add", "--", &filename])
        .and_then(|_| git(&dir, &["commit", "--quiet", "--only", "-m", &message, "--", &filename]))
        .map_err(|e| format!("view saved but commit failed; draft retained: {e}"))?;
    // The editor may still be writing to the draft. Leave cleanup to an explicit
    // user action rather than deleting the path after a non-atomic content check.
    println!("{}", view_core::sanitize::line(&format!("saved {name}; draft retained")));
    Ok(())
}
