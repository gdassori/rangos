//! What the build writes about the licences of others (F183, D01.7). build.sh compiles and runs it
//! in the build container.
//!
//! Usage: licences crates <registry sources> <out file>   the output of `cargo tree --prefix none
//!                                                        --format '{p}|{l}|{r}'` on standard input
//!        licences sources <root filesystem> <database of the build container> <local.lock>
//!                         <out file> [<database of the network pack>]
//!
//! `crates` writes the licence texts of the crates linked into our programs, as the sources of
//! the locked versions have them, a text that several crates have once. It fails on a crate that has
//! none and is not in NO_TEXT. `sources` writes where the source of each Alpine package is. It fails
//! on a package without a licence field or without a commit. The same input gives the same bytes.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[allow(dead_code)] // only the list is used
#[path = "third_party.rs"]
mod third_party;
use third_party::BUILT_IN;

/// Crates whose source, as published on crates.io, has no licence text. Somebody has looked at
/// each: the file names it and says so. One that is not here stops the build, and so does one that
/// is here and has a text now.
const NO_TEXT: [&str; 11] = [
    "accesskit", "debug-fn", "ecolor", "egui", "emath", "epaint", "isnt", "kbvm", "linearize", "profiling",
    "secure-execution",
];

const APORTS: &str = "https://gitlab.alpinelinux.org/alpine/aports";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Crate {
    name: String,
    version: String,
    licence: String,
    url: String,
}

/// The crates of `cargo tree` that are not of this repository (those have a path).
fn crates_of(tree: &str) -> Result<BTreeSet<Crate>, String> {
    let mut found = BTreeSet::new();
    for line in tree.lines().filter(|l| !l.trim().is_empty()) {
        let parts: Vec<&str> = line.trim_end_matches(" (*)").split('|').collect();
        let [package, licence, url] = parts[..] else { return Err(format!("not a line of cargo tree: {line}")) };
        match package.split(' ').collect::<Vec<_>>()[..] {
            [name, version] if version.starts_with('v') => {
                found.insert(Crate { name: name.into(), version: version[1..].into(), licence: licence.into(), url: url.into() });
            }
            [_, _, path] if path.starts_with("(/") => {}
            _ => return Err(format!("neither a crate of crates.io nor one of this repository: {package}")),
        }
    }
    Ok(found)
}

/// Is a file, by its path in the crate, a licence text?
fn is_text(path: &str) -> bool {
    let path = path.to_lowercase();
    !path.ends_with(".rs") && (path.contains("licen") || path.rsplit('/').next().is_some_and(|f| f.starts_with("copying")))
}

/// Is it one that belongs with a licence text: who the authors are, a notice?
fn is_notice(path: &str) -> bool {
    let file = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    !file.ends_with(".rs") && ["copyright", "notice", "authors", "patents"].iter().any(|n| file.starts_with(n))
}

/// The files of a crate that have a licence or a notice, by their path in it. Empty ones say nothing.
fn texts_in(directory: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut found = BTreeMap::new();
    let mut left = vec![PathBuf::new()];
    while let Some(at) = left.pop() {
        let here = directory.join(&at);
        for entry in std::fs::read_dir(&here).map_err(|e| format!("{}: {e}", here.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", here.display()))?;
            let path = at.join(entry.file_name());
            let name = path.to_string_lossy().into_owned();
            if entry.path().is_dir() {
                left.push(path);
            } else if is_text(&name) || is_notice(&name) {
                let text = std::fs::read(entry.path()).map_err(|e| format!("{name}: {e}"))?;
                if !text.trim_ascii().is_empty() {
                    found.insert(name, text);
                }
            }
        }
    }
    Ok(found)
}

const CRATES: &str = "The licences of the Rust crates that are linked into the programs of this system.

Each text is as the source of the crate has it, in the version named here. A text that several
crates have is here once, with a number. After the version stands what the crate says of its
licence, then where it is from.

The programs also have parts of the Rust standard library, of musl and of libgcc in them. Their
texts are not in this file.
";

const WITHOUT: &str = "
CRATES WITHOUT A LICENCE TEXT

The published source of these has no file with a licence text. All that is known here is what the
crate says of itself.

";

/// `texts` gives the files of a crate that texts_in finds.
fn crates(tree: &str, texts: impl Fn(&Crate) -> Result<BTreeMap<String, Vec<u8>>, String>) -> Result<Vec<u8>, String> {
    let all = crates_of(tree)?;
    if all.is_empty() {
        return Err("cargo tree names no crate".into());
    }
    let (mut with, mut without) = (String::from("\nCRATES\n\n"), String::new());
    let mut numbered: Vec<Vec<u8>> = Vec::new();
    for c in &all {
        let line = format!("{} {}, {}, {}\n", c.name, c.version, c.licence, c.url);
        let files = texts(c)?;
        let has = files.keys().any(|f| is_text(f));
        if has == NO_TEXT.contains(&c.name.as_str()) {
            let what = if has { "has a licence text now" } else { "has no licence text in its source" };
            return Err(format!("the crate {} {} {what}: correct NO_TEXT in scripts/licences.rs", c.name, c.version));
        }
        let to = if has { &mut with } else { &mut without };
        *to += &line;
        for (file, text) in files {
            let n = numbered.iter().position(|t| *t == text).unwrap_or_else(|| {
                numbered.push(text);
                numbered.len() - 1
            });
            *to += &format!("  {file}: text {}\n", n + 1);
        }
    }
    let mut out = format!("{CRATES}{with}").into_bytes();
    if !without.is_empty() {
        out.extend(format!("{WITHOUT}{without}").bytes());
    }
    for (i, text) in numbered.iter().enumerate() {
        out.extend(format!("\n==================== text {} ====================\n\n", i + 1).bytes());
        out.extend(text);
        if !text.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    Ok(out)
}

/// The source of a crate, which cargo has unpacked below <registry>/<name of the registry>.
fn source_of(registry: &Path, c: &Crate) -> Result<PathBuf, String> {
    let entries = std::fs::read_dir(registry).map_err(|e| format!("{}: {e}", registry.display()))?;
    let name = format!("{}-{}", c.name, c.version);
    let found: BTreeSet<PathBuf> = entries.flatten().map(|e| e.path().join(&name)).filter(|p| p.is_dir()).collect();
    found.into_iter().next().ok_or_else(|| format!("no source of {name} in {}", registry.display()))
}

/// A package of an apk database.
#[derive(Clone, Default)]
struct Package {
    name: String,
    version: String,
    licence: String,
    origin: String,
    commit: String,
}

fn packages(database: &str) -> Vec<Package> {
    let blocks = database.split("\n\n").map(|block| {
        let field = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
        let (name, origin) = (field("P:"), field("o:"));
        Package { origin: if origin.is_empty() { name.clone() } else { origin }, name, version: field("V:"), licence: field("L:"), commit: field("c:") }
    });
    blocks.filter(|p| !p.name.is_empty()).collect()
}

struct Sources<'a> {
    os_release: &'a str,
    root: &'a str,
    container: &'a str,
    /// local.lock: the packages that the build makes itself, which are not Alpine's.
    own: &'a str,
    pack: Option<&'a str>,
}

/// The first line of the file: what build it is of (scripts/release asks for it).
fn build_line(os_release: &str) -> Result<String, String> {
    let field = |k: &str| {
        let value = os_release.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(|v| v.trim_matches('"'));
        value.filter(|v| !v.is_empty()).ok_or_else(|| format!("os-release has no {k}"))
    };
    Ok(format!("# {} {} {} {}\n", field("ID")?, field("VERSION_ID")?, field("VARIANT_ID")?, field("BUILD_ID")?))
}

fn sources(s: &Sources) -> Result<String, String> {
    let own: BTreeSet<&str> = s.own.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split(' ').next()).collect();
    let tools = packages(s.container);
    let mut rows = Vec::new();
    for (place, database) in [("image", Some(s.root)), ("network pack", s.pack)] {
        let Some(database) = database else { continue };
        let found = packages(database);
        if found.is_empty() {
            return Err(format!("{place}: no package"));
        }
        rows.extend(found.into_iter().map(|p| (place, p)));
    }
    for (name, _) in BUILT_IN {
        let p = tools.iter().find(|p| p.name == name).ok_or_else(|| format!("the build container has no {name}"))?;
        rows.push(("build tool", p.clone()));
    }
    let wrong: Vec<String> = rows.iter().filter(|(_, p)| p.licence.is_empty()).map(|(place, p)| format!("{} {} ({place})", p.name, p.version)).collect();
    if !wrong.is_empty() {
        return Err(format!("no licence field: {}", wrong.join(", ")));
    }
    let mut out = build_line(s.os_release)? + &format!(
        "# Where the source of the Alpine Linux packages of this image is, a package per line:
# where it is, name, version, licence, recipe, source; a tab between them.
# \"image\" is the root filesystem, \"network pack\" the file with wireless drivers and firmware on
# the medium, \"build tool\" a package that is not in the image but has left a part of itself there.
# Source is the tree of Alpine's recipes, {APORTS},
# at the commit that the package says it was built from. The recipe is the directory main/<recipe> or
# community/<recipe> of that tree: its APKBUILD names the upstream archives (source=), with their
# checksums, and Alpine's patches are next to it. Alpine has copies of the archives, by branch, at
# https://distfiles.alpinelinux.org/distfiles/.
# Licence is what the package says. {}
", if own.is_empty() { String::new() } else { format!("Not here, because the build makes it: {}.", own.iter().copied().collect::<Vec<_>>().join(", ")) });
    for (place, p) in rows {
        if place == "image" && own.contains(p.name.as_str()) {
            continue;
        }
        if p.commit.len() != 40 || !p.commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{} {} ({place}) does not say the commit it was built from: '{}'", p.name, p.version, p.commit));
        }
        out += &format!("{place}\t{}\t{}\t{}\t{}\t{APORTS}/-/tree/{}\n", p.name, p.version, p.licence, p.origin, p.commit);
    }
    Ok(out)
}

fn run(arguments: &[&str]) -> Result<String, String> {
    let read = |f: &str| std::fs::read_to_string(f).map_err(|e| format!("{f}: {e}"));
    let (file, bytes) = match arguments {
        ["crates", registry, out] => {
            let tree = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("standard input: {e}"))?;
            (out, crates(&tree, |c| texts_in(&source_of(Path::new(registry), c)?))?)
        }
        ["sources", root, container, own, out, pack @ ..] if pack.len() < 2 => {
            let pack = pack.first().map(|f| read(f)).transpose()?;
            let text = sources(&Sources {
                os_release: &read(&format!("{root}/etc/os-release"))?,
                root: &read(&format!("{root}/lib/apk/db/installed"))?,
                container: &read(container)?,
                own: &read(own)?,
                pack: pack.as_deref(),
            })?;
            (out, text.into_bytes())
        }
        _ => return Err("wrong arguments, see the head of scripts/licences.rs".into()),
    };
    std::fs::write(file, &bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(format!("wrote {file} ({} bytes)", bytes.len()))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments.iter().map(String::as_str).collect::<Vec<_>>()) {
        Ok(said) => {
            println!("licences: {said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("licences: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "vw v0.1.0 (/src/views/vw)|Apache-2.0|\nb v2.0.0|MIT|https://b.example\na v1.0.0|MIT OR Apache-2.0|https://a.example\n\
                        b v2.0.0|MIT|https://b.example (*)\negui v3.0.0|MIT|https://e.example\n";

    fn written(tree: &str, files: &[(&str, &str, &str)]) -> Result<String, String> {
        let of = |c: &Crate| Ok(files.iter().filter(|f| f.0 == c.name).map(|f| (f.1.to_string(), f.2.as_bytes().to_vec())).collect());
        crates(tree, of).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn a_text_is_there_once_and_each_crate_names_its_own() {
        let text = written(TREE, &[
            ("a", "LICENSE-APACHE", "the apache text\n"),
            ("a", "LICENSE-MIT", "Copyright A"),
            ("b", "COPYING", "the apache text\n"),
            ("b", "AUTHORS", "B and others\n"),
        ]).unwrap();
        assert!(text.contains("a 1.0.0, MIT OR Apache-2.0, https://a.example\n  LICENSE-APACHE: text 1\n  LICENSE-MIT: text 2\n"), "{text}");
        assert!(text.contains("b 2.0.0, MIT, https://b.example\n  AUTHORS: text 3\n  COPYING: text 1\n"), "{text}");
        for part in ["the apache text\n", "Copyright A\n", "B and others\n", "b 2.0.0,"] {
            assert_eq!(text.matches(part).count(), 1, "{part}");
        }
        assert!(!text.contains("vw"), "a crate of this repository is not someone else's");
    }

    #[test]
    fn a_crate_without_a_text_is_named_and_a_new_one_is_an_error() {
        let a = ("a", "LICENSE", "a\n");
        let text = written(TREE, &[a, ("b", "LICENSE", "b\n")]).unwrap();
        assert!(text.split_once("WITHOUT A LICENCE TEXT").unwrap().1.contains("\negui 3.0.0, MIT, https://e.example\n"), "{text}");
        assert!(written(TREE, &[a]).unwrap_err().contains("b 2.0.0 has no licence text"));
        assert!(written(TREE, &[a, ("b", "AUTHORS", "b\n")]).unwrap_err().contains("b 2.0.0 has no licence text"));
        assert!(written(TREE, &[a, ("b", "LICENSE", "b\n"), ("egui", "LICENSE", "e\n")]).unwrap_err().contains("egui 3.0.0 has a licence text now"));
    }

    #[test]
    fn a_line_that_is_not_understood_is_an_error() {
        for tree in ["", "a v1.0.0|MIT\n", "a v1.0.0 (https://git.example/a#1)|MIT|\n"] {
            assert!(written(tree, &[("a", "LICENSE", "a\n")]).is_err(), "{tree}");
        }
    }

    #[test]
    fn the_names_of_licence_files() {
        for name in ["LICENSE", "LICENSE-MIT", "LICENCE.md", "license.txt", "UNLICENSE", "COPYING", "protocols/COPYING", "LICENSES/MIT.txt"] {
            assert!(is_text(name), "{name}");
        }
        for name in ["src/license.rs", "README.md", "AUTHORS", "src/copying/a.c"] {
            assert!(!is_text(name), "{name}");
        }
        assert!(is_notice("AUTHORS") && is_notice("a/NOTICE") && is_notice("COPYRIGHT") && !is_notice("src/notice.rs"));
    }

    const OS: &str = "ID=x\nVERSION_ID=1.2.3\nVARIANT_ID=core\nBUILD_ID=abc\n";
    const C: &str = "0123456789012345678901234567890123456789";

    fn listed(root: &str, pack: Option<&str>) -> Result<String, String> {
        let container: String = BUILT_IN.iter().map(|(n, _)| format!("P:{n}\nV:1\nL:MIT\no:{n}\nc:{C}\n\n")).collect();
        sources(&Sources { os_release: OS, root, container: &container, own: "# made here\nx-stub 1-r0 00\n", pack })
    }

    #[test]
    fn each_package_has_its_version_and_the_commit_of_its_recipe() {
        let root = format!("P:busybox-openrc\nV:1.38.0-r13\nL:GPL-2.0-only\no:busybox\nc:{C}\n\nP:x-stub\nV:1-r0\nL:Apache-2.0\n");
        let text = listed(&root, Some(&format!("P:fw\nV:2\nL:custom\nc:{C}\n"))).unwrap();
        assert!(text.starts_with("# x 1.2.3 core abc\n"), "{text}");
        let rows: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(rows[0], format!("image\tbusybox-openrc\t1.38.0-r13\tGPL-2.0-only\tbusybox\t{APORTS}/-/tree/{C}"));
        assert_eq!(rows[1], format!("network pack\tfw\t2\tcustom\tfw\t{APORTS}/-/tree/{C}"));
        assert_eq!(rows.len(), 2 + BUILT_IN.len());
        assert!(text.contains("because the build makes it: x-stub."));
    }

    #[test]
    fn a_package_without_a_licence_field_is_an_error() {
        let good = format!("P:a\nV:1-r0\nL:MIT\nc:{C}\n");
        let bare = format!("P:bare\nV:1-r0\nc:{C}\n");
        assert!(listed(&good, Some(&good)).is_ok());
        assert_eq!(listed(&format!("{good}\n{bare}"), None).unwrap_err(), "no licence field: bare 1-r0 (image)");
        assert_eq!(listed(&good, Some(&bare)).unwrap_err(), "no licence field: bare 1-r0 (network pack)");
        assert!(listed("P:x-stub\nV:1-r0\n", None).is_err());
    }

    #[test]
    fn a_package_without_a_commit_is_an_error() {
        for commit in ["", "c:0123\n", "c:0123456789012345678901234567890123456789-dirty\n"] {
            assert!(listed(&format!("P:a\nV:1-r0\nL:MIT\n{commit}"), None).unwrap_err().contains("does not say the commit"));
        }
    }
}
