// SPDX-License-Identifier: Apache-2.0
//! `vw install` and `vw trust` (D07.11): fetch a view, show it in full, check it, ask,
//! and store it with a provenance header. A view with that header is untrusted
//! (`view_core::imported`); `vw trust` removes it after the person has read the file.
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

pub const USAGE: &str = "usage: vw install [--] <gallery-name | https URL | file>\n       vw trust <name>";

/// The public gallery repository (D07.11): plain `.view` files on its main branch.
const GALLERY_BASE: &str = "https://raw.githubusercontent.com/gdassori/views-gallery/main";
const MAX_VIEW_BYTES: usize = 64 * 1024;

fn usage() -> u8 {
    eprintln!("{USAGE}");
    2
}

fn is_name(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
}

fn gallery_url(name: &str) -> String {
    format!("{GALLERY_BASE}/{name}.view")
}

fn valid_https(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    // A URL in a header comment: no control, space, bidi or other non-ASCII text.
    if rest.is_empty() || !url.chars().all(|c| c.is_ascii_graphic()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty()
}

/// The saved view name of an HTTPS URL: the last path segment, with `.view` left out.
fn url_name(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let slash = rest.find('/')?;
    let path = &rest[slash + 1..];
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let segment = path.rsplit('/').next()?;
    let last = segment.strip_suffix(".view").unwrap_or(segment);
    is_name(last).then(|| last.to_string())
}

fn file_name(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_suffix(".view").unwrap_or(name);
    is_name(stem).then(|| stem.to_string())
}

/// A local file as a URL for the provenance header, without control characters.
fn file_origin(path: &Path) -> Result<String, String> {
    let abs = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let shown = abs.to_string_lossy();
    if shown.chars().any(char::is_control) {
        return Err("the file name has a control character".into());
    }
    Ok(format!("file://{shown}"))
}

enum Input {
    File(PathBuf),
    Url(String),
}

/// Where `target` comes from, the URL for the header, and the saved view name.
fn classify(target: &str) -> Result<(Input, String, String), String> {
    if target.starts_with("https://") {
        if !valid_https(target) {
            return Err("bad https URL".into());
        }
        let name = url_name(target).ok_or_else(|| "cannot name a view from this URL".to_string())?;
        return Ok((Input::Url(target.to_string()), target.to_string(), name));
    }
    if target.contains("://") {
        return Err("only https URLs can be installed".into());
    }
    let path = Path::new(target);
    if path.is_file() {
        let name = file_name(path).ok_or_else(|| "view name must be [a-z0-9-]+ (and end in .view or no extension)".to_string())?;
        let origin = file_origin(path)?;
        return Ok((Input::File(path.to_path_buf()), origin, name));
    }
    if is_name(target) {
        let url = gallery_url(target);
        if !valid_https(&url) {
            return Err("bad gallery URL".into());
        }
        return Ok((Input::Url(url), gallery_url(target), target.to_string()));
    }
    Err(format!("{target}: no such file"))
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
}

/// Downloads an HTTPS view with the system's wget (busybox's in the image), keeping at most
/// `MAX_VIEW_BYTES` and stopping the download if it runs longer.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let mut child = Command::new("wget")
        .args(["-q", "-T", "20", "-O", "-", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot download {url}: {e}"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let err_thread = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = MAX_VIEW_BYTES.saturating_sub(kept.len());
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        kept
    });
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() + n > MAX_VIEW_BYTES {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = err_thread.join();
                    return Err(format!("cannot download {url}: view is larger than {MAX_VIEW_BYTES} bytes"));
                }
                out.extend_from_slice(&buf[..n]);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = err_thread.join();
                return Err(format!("cannot download {url}: {e}"));
            }
        }
    }
    let status = child.wait().map_err(|e| format!("cannot download {url}: {e}"))?;
    let err = err_thread.join().unwrap_or_default();
    if !status.success() {
        let why = first_line(&err);
        return Err(format!("cannot download {url}: wget: {}", if why.is_empty() { "failed" } else { &why }));
    }
    if out.is_empty() {
        return Err(format!("cannot download {url}: empty answer"));
    }
    Ok(out)
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_VIEW_BYTES as u64 {
        return Err(format!("{}: view is larger than {MAX_VIEW_BYTES} bytes", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() > MAX_VIEW_BYTES {
        return Err(format!("{}: view is larger than {MAX_VIEW_BYTES} bytes", path.display()));
    }
    Ok(bytes)
}

fn user_dir() -> Result<PathBuf, String> {
    let id = view_core::open::product_id(Path::new("/")).ok_or_else(|| "product id unavailable".to_string())?;
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty()).ok_or_else(|| "HOME is not set".to_string())?;
    Ok(Path::new(&home).join(".local/share").join(id).join("views"))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mode = fs::metadata(path).ok().map(|m| m.permissions());
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(format!(".tmp.{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let result = (|| {
        fs::write(&tmp, bytes)?;
        if let Some(perms) = mode {
            fs::set_permissions(&tmp, perms)?;
        }
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Write a new view without ever replacing an existing entry, even if another writer wins
/// the race. The temporary inode lives next to the destination, as `vw save` does.
fn publish_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent directory"))?;
    fs::create_dir_all(dir)?;
    let file_name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    for _ in 0..32 {
        let mut tmp_name = std::ffi::OsString::from(".");
        tmp_name.push(file_name);
        tmp_name.push(format!(".install-{}-{}", std::process::id(), NEXT_TEMP.fetch_add(1, Ordering::Relaxed)));
        let tmp = dir.join(tmp_name);
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = written {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
        let linked = fs::hard_link(&tmp, path);
        let _ = fs::remove_file(&tmp);
        return linked;
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "cannot allocate a temporary view"))
}

/// The saved-view contract of `vw save` (GUI-27): a working-tree file or an index entry
/// with the same name is user content, never replaced by an install.
fn existing_entry(dir: &Path, filename: &str) -> Result<Option<&'static str>, String> {
    match fs::symlink_metadata(dir.join(filename)) {
        Ok(_) => return Ok(Some("a saved view with this name already exists")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot check {filename}: {e}")),
    }
    if !dir.join(".git").is_dir() {
        return Ok(None);
    }
    let mut git = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            git.env_remove(key);
        }
    }
    let out = git
        .arg("-C")
        .arg(dir)
        .args(["ls-files", "--stage", "--", filename])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("git ls-files: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if !out.stdout.is_empty() {
        return Ok(Some("a saved view with this name already exists in the Git index"));
    }
    Ok(None)
}

fn refuse_existing(why: &str, path: &Path) -> u8 {
    eprintln!(
        "vw install: {why}: {}; not installed (remove or rename it explicitly)",
        view_core::sanitize::line(&path.display().to_string())
    );
    1
}

fn diagnostics(label: &str, diags: &[view_core::Diag]) -> bool {
    let mut bad = false;
    for d in diags {
        bad |= !d.warn;
        let sev = if d.warn { "warning" } else { "error" };
        println!(
            "{}:{}:{}: {sev}: {}",
            view_core::sanitize::line(label),
            d.line,
            d.col,
            view_core::sanitize::line(&d.msg)
        );
    }
    bad
}

/// `vw install <gallery-name | https URL | file>`: fetch, print in full, run check, ask,
/// store with `#! from <url> sha256=<hex>`.
pub fn install(args: &[String]) -> u8 {
    let target = match args {
        [target] if !target.starts_with('-') => target,
        [separator, target] if separator == "--" => target,
        _ => return usage(),
    };
    let (input, origin, name) = match classify(target) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("vw install: {}", view_core::sanitize::line(&e));
            return 2;
        }
    };
    let bytes = match &input {
        Input::File(path) => read_file(path),
        Input::Url(url) => fetch(url),
    };
    let bytes = match bytes {
        Ok(b) => b,
        Err(e) => {
            eprintln!("vw install: {}", view_core::sanitize::line(&e));
            return 1;
        }
    };
    let src = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(_) => {
            eprintln!("vw install: {origin}: not valid UTF-8");
            return 1;
        }
    };
    let digest = view_core::provenance::sha256_hex(src.as_bytes());

    print!("{}", view_core::sanitize::text(&src));
    if !src.ends_with('\n') {
        println!();
    }
    let _ = io::stdout().flush();
    let (_, diags) = view_core::load(&src);
    if diagnostics(&origin, &diags) {
        eprintln!("vw install: not installed: check failed");
        return 1;
    }

    let dir = match user_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("vw install: {e}");
            return 1;
        }
    };
    let filename = format!("{name}.view");
    let path = dir.join(&filename);
    match existing_entry(&dir, &filename) {
        Ok(None) => {}
        Ok(Some(why)) => return refuse_existing(why, &path),
        Err(e) => {
            eprintln!("vw install: {e}; not installed");
            return 1;
        }
    }
    eprint!(
        "vw install: install '{name}' as {}? [y/N] ",
        view_core::sanitize::line(&path.display().to_string())
    );
    let _ = io::stderr().flush();
    let mut answer = String::new();
    let _ = io::stdin().read_line(&mut answer);
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        eprintln!("vw install: not installed");
        return 1;
    }
    let stored = view_core::provenance::add(&src, &origin, &digest);
    if let Err(e) = publish_new(&path, stored.as_bytes()) {
        if e.kind() == io::ErrorKind::AlreadyExists {
            return refuse_existing("a saved view with this name already exists", &path);
        }
        eprintln!("vw install: cannot write {}: {e}", view_core::sanitize::line(&path.display().to_string()));
        return 1;
    }
    println!(
        "vw install: installed '{name}' as {}",
        view_core::sanitize::line(&path.display().to_string())
    );
    0
}

/// `vw trust <name>`: remove the provenance header from a saved view, after the person has
/// read it. Views that came with the image cannot be changed here.
pub fn trust(args: &[String]) -> u8 {
    let name = match args {
        [name] if is_name(name) => name,
        _ => return usage(),
    };
    let dir = match user_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("vw trust: {e}");
            return 1;
        }
    };
    let path = dir.join(format!("{name}.view"));
    let src = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            eprintln!("vw trust: no view named '{name}'");
            return 4;
        }
        Err(e) => {
            eprintln!("vw trust: {}: {e}", view_core::sanitize::line(&path.display().to_string()));
            return 1;
        }
    };
    let (stripped, removed) = view_core::provenance::strip(&src);
    if removed {
        if let Err(e) = write_atomic(&path, stripped.as_bytes()) {
            eprintln!("vw trust: cannot write {}: {e}", view_core::sanitize::line(&path.display().to_string()));
            return 1;
        }
        println!("vw trust: '{name}' is trusted");
    } else {
        println!("vw trust: '{name}' had no provenance header and is trusted");
    }
    0
}
