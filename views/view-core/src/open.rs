// SPDX-License-Identifier: Apache-2.0
//! From the word a renderer is given to the model of the view (D07.2, D07.8): which file it
//! means, that the file passes `check`, and what of its origin the model has to know.
use crate::live::Live;
use crate::model::Model;
use crate::sanitize;
use std::path::{Path, PathBuf};
// The one of `rang`: neither has a dependency for it.
#[allow(dead_code)]
#[path = "../../../cli/src/sha256.rs"]
mod sha256;

/// The product id: `PRODUCT_ID` of recipe.conf when build.sh hands it to the compiler,
/// else `ID` of the os-release under `root`. Never a constant in this file.
pub fn product_id(root: &Path) -> Option<String> {
    if let Some(id) = option_env!("PRODUCT_ID").filter(|id| !id.is_empty()) {
        return Some(id.to_string());
    }
    let text = std::fs::read_to_string(root.join("etc/os-release")).ok()?;
    let id = text.lines().find_map(|l| l.strip_prefix("ID="))?.trim().trim_matches(['"', '\'']).to_string();
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))).then_some(id)
}

/// A file path, or the name of a saved or shipped view. `Err` is the exit code, with
/// the reason already printed.
fn resolve(who: &str, target: &str) -> Result<PathBuf, u8> {
    let is_name = !target.is_empty() && target.chars().all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'));
    if !is_name || Path::new(target).is_file() {
        let p = PathBuf::from(target);
        if p.is_file() {
            return Ok(p);
        }
        eprintln!("{who}: {target}: no such file");
        return Err(2);
    }
    let mut archived = false;
    // The product id is the recipe's, as for `vw catalog`: the installed system's own
    // os-release does not carry it (F63).
    if let Some(id) = product_id(Path::new("/")) {
        let saved =
            std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share").join(&id).join("views"));
        let shipped = Path::new("/usr/share").join(&id).join("views");
        for dir in saved.iter().chain([&shipped]) {
            let p = dir.join(format!("{target}.view"));
            if p.is_file() {
                return Ok(p);
            }
        }
        archived = saved.is_some_and(|d| d.join("archive").join(format!("{target}.view")).is_file());
    }
    if archived {
        eprintln!("{who}: view '{target}' is archived");
    } else {
        eprintln!("{who}: no view named '{target}'");
    }
    Err(4)
}

/// The view `target` names, not started yet. `Err` is the exit code of the renderer (`who`),
/// with the reason already printed: 1 with the lines of `vw check`, 2 no such file, 4 archived
/// or an unknown name.
pub fn open(who: &str, target: &str) -> Result<Model, u8> {
    open_live(who, target).map(|(model, _)| model)
}

/// What a view tells of itself to the broker: its hash and its file. The hash is of what was
/// read, not of what the file is later. It stands first: a request has room for 300 characters.
pub(crate) fn origin(src: &str, file: &Path) -> String {
    format!("view sha256={} {}", sha256::hex(src.as_bytes()), file.display()).chars().take(300).collect()
}

/// The same, with what looks after its file while it is open (D07.12).
pub fn open_live(who: &str, target: &str) -> Result<(Model, Live), u8> {
    let path = resolve(who, target)?;
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{who}: {}: {e}", path.display());
            return Err(2);
        }
    };
    let (view, diags) = crate::load(&src);
    if diags.iter().any(|d| !d.warn) {
        for d in diags.iter().filter(|d| !d.warn) {
            // A message can quote the file: it is as untrusted as command output.
            let line = format!("{}:{}:{}: error: {}", path.display(), d.line, d.col, d.msg);
            println!("{}", sanitize::line(&line));
        }
        return Err(1);
    }
    let live = Live::new(&path, src, &view);
    Ok((live.model(view), live))
}
