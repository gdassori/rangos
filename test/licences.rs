//! What test/licences.sh has Rust decide about the licences of others in one image (F183, D01.7):
//! - the licence texts of the crates are on it: a line for every crate that `cargo tree` gives for
//!   its programs and for every one that the programs name, every licence file of the source of each,
//!   byte for byte, each text once, and a crate without one named as such;
//! - `sources.txt` next to it has every package of the image and of the network pack, with its
//!   version and the commit its database has;
//! - every one of these packages has a licence field.
//!
//! Usage: licences <checkout> <directory of the build> <product id> <variant>
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

#[path = "guest-check/src/licences.rs"]
mod programs;

const WITHOUT: &str = "\nCRATES WITHOUT A LICENCE TEXT\n";
const TEXT: &str = "\n==================== text ";

fn contains(all: &[u8], part: &[u8]) -> bool {
    all.windows(part.len()).any(|w| w == part)
}

/// A crate: `<name>-<version>` and the licence files at the top of its source.
type Source = (String, Vec<Vec<u8>>);

fn texts(file: &[u8], crates: &[Source]) -> Result<String, String> {
    let text = String::from_utf8_lossy(file);
    let listed = programs::listed(&text);
    let wanted: BTreeSet<String> = crates.iter().map(|c| c.0.clone()).collect();
    if listed != wanted {
        return Err(format!("the crates it names and those of the programs are not the same: {:?}", listed.symmetric_difference(&wanted).collect::<Vec<_>>()));
    }
    let without = programs::listed(text.split_once(WITHOUT).map_or("", |t| t.1));
    let mut count = 0;
    for (name, licences) in crates {
        if licences.is_empty() != without.contains(name) {
            return Err(format!("{name} has {} licence files, and the file says otherwise", licences.len()));
        }
        if !licences.iter().all(|l| contains(file, l)) {
            return Err(format!("a licence text of {name} is not in it as its source has it"));
        }
        count += licences.len();
    }
    let parts: Vec<&str> = text.split(TEXT).skip(1).filter_map(|t| t.split_once('\n')).map(|t| t.1).collect();
    if parts.iter().collect::<BTreeSet<_>>().len() != parts.len() {
        return Err("a text is in it twice".into());
    }
    Ok(format!("{} crates, {} of them without a licence text; {count} licence files as {} texts", crates.len(), without.len(), parts.len()))
}

/// The records of an apk database: what `P:`, `V:`, `L:` and `c:` say.
fn records(database: &str) -> Vec<[&str; 4]> {
    let blocks = database.split("\n\n").map(|b| ["P:", "V:", "L:", "c:"].map(|k| b.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("")));
    blocks.filter(|r| !r[0].is_empty()).collect()
}

fn packages(sources: &str, databases: &[(&str, &str)], own: &str) -> Result<String, String> {
    let mut wanted = 0;
    for (place, database) in databases {
        for [name, version, licence, commit] in records(database) {
            if licence.is_empty() {
                return Err(format!("{name} ({place}) has no licence field"));
            }
            if own.lines().any(|l| l.starts_with(&format!("{name} "))) {
                continue;
            }
            let row = |l: &str| l.starts_with(&format!("{place}\t{name}\t{version}\t{licence}\t")) && l.ends_with(&format!("/-/tree/{commit}"));
            if commit.len() != 40 || sources.lines().filter(|l| row(l)).count() != 1 {
                return Err(format!("{name} {version} ({place}) has no line with its version and commit {commit}"));
            }
            wanted += 1;
        }
    }
    let rows = sources.lines().filter(|l| !l.starts_with('#') && !l.starts_with("build tool\t")).count();
    if wanted == 0 || rows != wanted {
        return Err(format!("{rows} packages in it, {wanted} in the image and the network pack"));
    }
    Ok(format!("{wanted} packages, each with a licence field, its version and its commit"))
}

/// The crates of the programs of a variant, with their sources as cargo has them on this machine.
fn crates(checkout: &str, variant: &str) -> Result<Vec<Source>, String> {
    let sets: &[&[&str]] = match variant {
        "desktop" => &[&["-p", "vw", "-p", "launcher", "--features", "launcher/surface"], &["-p", "vw-gui"]],
        _ => &[&["-p", "vw", "-p", "launcher"]],
    };
    let mut names = BTreeSet::new();
    for set in sets {
        let o = Command::new("cargo").args(["tree", "--locked", "--target", "x86_64-unknown-linux-musl", "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}"])
            .args(*set).current_dir(format!("{checkout}/views")).output().map_err(|e| format!("cargo: {e}"))?;
        if !o.status.success() {
            return Err(format!("cargo tree: {}", String::from_utf8_lossy(&o.stderr)));
        }
        let tree = String::from_utf8_lossy(&o.stdout).into_owned();
        names.extend(tree.lines().map(|l| l.trim_end_matches(" (*)")).filter(|l| !l.is_empty() && !l.contains('/')).map(|l| l.replacen(" v", "-", 1)));
    }
    let home = std::env::var("CARGO_HOME").or_else(|_| std::env::var("HOME").map(|h| h + "/.cargo")).map_err(|e| e.to_string())?;
    let registries: Vec<PathBuf> = std::fs::read_dir(format!("{home}/registry/src")).map_err(|e| format!("{home}/registry/src: {e}"))?.flatten().map(|d| d.path()).collect();
    names.into_iter().map(|name| {
        let source = registries.iter().map(|r| r.join(&name)).find(|p| p.is_dir()).ok_or_else(|| format!("no source of {name}"))?;
        let mut found = Vec::new();
        for f in std::fs::read_dir(&source).map_err(|e| e.to_string())?.flatten() {
            let file = f.file_name().to_string_lossy().to_uppercase();
            if ["LICENSE", "LICENCE", "COPYING", "UNLICENSE"].iter().any(|n| file.starts_with(n)) && f.path().is_file() {
                found.push(std::fs::read(f.path()).map_err(|e| e.to_string())?);
            }
        }
        Ok((name, found))
    }).collect()
}

fn check(checkout: &str, build: &str, id: &str, variant: &str) -> Vec<(String, Result<String, String>)> {
    let read = |f: String| std::fs::read(Path::new(build).join(&f)).map_err(|e| format!("{f}: {e}"));
    let text = |f: String| read(f).map(|b| String::from_utf8_lossy(&b).into_owned());
    let file = format!("rootfs/usr/share/{id}/licenses/crates.txt");
    let of_crates = || texts(&read(file.clone())?, &crates(checkout, variant)?);
    let of_programs = || {
        let mut all = vec!["rootfs/usr/bin/rang", "rootfs/usr/bin/vw", "rootfs/usr/libexec/os/os-launcher"];
        if variant == "desktop" {
            all.push("rootfs/usr/bin/vw-gui");
        }
        programs::judge(&text(file.clone())?, &all.iter().map(|p| read(p.to_string())).collect::<Result<Vec<_>, _>>()?)
    };
    let of_packages = || {
        let root = text("rootfs/lib/apk/db/installed".into())?;
        let has_pack = Path::new(build).join("rootfs/etc/os/net-pack.conf").exists();
        let pack = if has_pack { text("net-pack.installed".into())? } else { String::new() };
        packages(&text(format!("{id}.sources.txt"))?, &[("image", &root), ("network pack", &pack)], &text("local.lock".into())?)
    };
    vec![(format!("{variant}: crates.txt"), of_crates()), (format!("{variant}: crates.txt and the programs"), of_programs()), (format!("{variant}: sources.txt"), of_packages())]
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [checkout, build, id, variant] = &arguments[..] else {
        eprintln!("usage: licences <checkout> <directory of the build> <product id> <variant>");
        return ExitCode::from(2);
    };
    let mut good = true;
    for (what, result) in check(checkout, build, id, variant) {
        good &= result.is_ok();
        match result {
            Ok(said) => println!("ok   - {what}: {said}"),
            Err(e) => println!("FAIL - {what}: {e}"),
        }
    }
    if good { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "CRATES\n\na 1.0.0, MIT, \n  LICENSE: text 1\n\nCRATES WITHOUT A LICENCE TEXT\n\nb 2.0.0, MIT, \n\n\
                        ==================== text 1 ====================\n\nCopyright A\n";

    fn sources() -> Vec<Source> {
        vec![("a-1.0.0".into(), vec![b"Copyright A\n".to_vec()]), ("b-2.0.0".into(), Vec::new())]
    }

    #[test]
    fn a_crate_or_a_text_that_is_missing_changed_or_double_fails() {
        assert!(texts(FILE.as_bytes(), &sources()).is_ok());
        let twice = format!("{FILE}{TEXT}2 ====\n\nCopyright A\n").replace("text 1 ====================\n\nC", "text 1 ====\n\nC");
        for wrong in [FILE.replace("a 1.0.0, MIT, \n", ""), FILE.replace("Copyright A", "Copyright B"), FILE.replace(WITHOUT, ""), twice] {
            assert!(texts(wrong.as_bytes(), &sources()).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_package_without_a_licence_or_a_line_fails() {
        let commit = "0123456789012345678901234567890123456789";
        let database = format!("P:x\nV:1-r0\nL:MIT\nc:{commit}\n\nP:stub\nV:1\nL:MIT\n");
        let row = format!("# head\nimage\tx\t1-r0\tMIT\tx\thttps://h/-/tree/{commit}\nbuild tool\tt\n");
        let of = |row: &str, database: &str| packages(row, &[("image", database)], "stub 1 00\n");
        assert!(of(&row, &database).is_ok());
        assert!(of(&row, &database.replace("L:MIT\nc", "c")).unwrap_err().contains("no licence field"));
        assert!(of(&row, &database.replace("1-r0", "1-r1")).is_err());
        assert!(of(&row, &database.replace("c:0", "c:1")).is_err());
        assert!(of("# head\n", &database).is_err());
        assert!(of(&format!("{row}image\ty\t1\n"), &database).is_err());
    }
}
