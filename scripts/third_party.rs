//! Writes THIRD_PARTY.md (T01.1, D01.7): what the images contain and the repository copies of
//! other people's work, each with its licence and its source.
//!
//! Usage: third_party <checkout>           writes the file; asks the package index of the mirror
//!        third_party <checkout> --check   writes nothing, and fails when the file is out of date;
//!                                         asks the images in out/, which `./build.sh all` leaves
//!                                         there for every variant
//! (scripts/third-party compiles and runs it.)
//!
//! Which packages there are is what the lock files of the recipe say. Licence and source of a
//! package are those of its record: in the index, or in the package database of an image, where the
//! check finds them without the mirror, which may be ahead of the lock files. The crates are what
//! `cargo tree` says is linked into the programs of the images; it fetches the crates it has not got.
//! No version is written, so a new version alone does not make the file out of date.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, ExitCode};

const TARGET: &str = "THIRD_PARTY.md";

/// Packages of the build container that leave something of themselves in the images. They are not
/// in the package database of an image: the check takes their row from the file as it is.
pub const BUILT_IN: [(&str, &str); 5] = [
    ("systemd-efistub", "the EFI stub at the start of the boot file"),
    ("rust", "the Rust standard library, in each of our programs"),
    ("musl-dev", "the C library, in each of our programs"),
    ("gcc", "`libgcc_eh` and the start files, in each of our programs"),
    ("libgcc-static", "`libgcc`, in each of our programs"),
];

/// Cargo.lock files of programs that no image has. The crates of every other one count.
const NOT_IN_IMAGE: [&str; 5] = [
    "assets/wallpaper/generator/Cargo.lock",
    "site/pages/Cargo.lock",
    "test/guest-check/Cargo.lock",
    "test/rollback-check/Cargo.lock",
    "verify/Cargo.lock",
];

/// A copy in the repository: what, where, licence, source, and the file here that says so, with
/// the words that it says the licence in.
struct Copied {
    what: &'static str,
    at: &'static str,
    licence: &'static str,
    source: &'static str,
    says: (&'static str, &'static str),
}

const COPIED: [Copied; 6] = [
    Copied {
        what: "Command names and descriptions of tldr-pages (shortened; also in the images)",
        at: "commands/generated",
        licence: "CC-BY-4.0",
        source: "https://github.com/tldr-pages/tldr",
        says: ("commands/ATTRIBUTION", "Attribution 4.0 International License (CC BY 4.0)"),
    },
    Copied {
        what: "Tool names, aliases and descriptions of the registry of mise (shortened; also in the images)",
        at: "commands/generated",
        licence: "MIT",
        source: "https://github.com/jdx/mise",
        says: ("commands/ATTRIBUTION", "MIT License (https://github.com/jdx/mise/blob/main/LICENSE)"),
    },
    Copied {
        what: "JSON schema of CycloneDX 1.5 (for the tests, not in the images)",
        at: "test/schema/cyclonedx-1.5",
        licence: "Apache-2.0",
        source: "https://github.com/CycloneDX/specification",
        says: ("test/schema/cyclonedx-1.5/README.md", "Apache License 2.0."),
    },
    Copied {
        what: "Licence texts of the firmware (also in the images)",
        at: "recipe/firmware-licences",
        licence: "each its own",
        source: "https://git.kernel.org/pub/scm/linux/kernel/git/firmware/linux-firmware.git; for `LICENSE.wireless-regdb` https://mirrors.edge.kernel.org/pub/software/network/wireless-regdb/",
        says: ("recipe/firmware-licences/README", "The texts are those of linux-firmware"),
    },
    Copied {
        what: "Public keys of Alpine Linux, which sign its packages",
        at: "keys/alpine",
        licence: "that of `alpine-keys`, above",
        source: "https://alpinelinux.org/keys/",
        says: ("keys/alpine/SOURCES", "the `alpine-keys` package"),
    },
    Copied {
        what: "Pictures of letters of DejaVu Sans Mono and of the kernel's console font (for the tests, not in the images)",
        at: "test/fixtures/film/glyphs.txt",
        licence: "those of `font-dejavu` and `linux-lts`, above",
        source: "screens of the tests",
        says: ("test/fixtures/film/glyphs.txt", "DejaVu Sans Mono"),
    },
];

/// What a package index or a package database says of a package.
#[derive(Clone, Debug, PartialEq)]
struct Record {
    licence: String,
    origin: String,
    url: String,
}

type Records = BTreeMap<String, Record>;

/// Adds the records of an index or a database; of two with one name the first stays.
fn add_records(text: &str, to: &mut Records) {
    for block in text.split("\n\n") {
        let field = |k: &str| block.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
        let name = field("P:");
        if name.is_empty() {
            continue;
        }
        let origin = match field("o:") {
            o if o.is_empty() => name.clone(),
            o => o,
        };
        to.entry(name).or_insert(Record { licence: field("L:"), origin, url: field("U:") });
    }
}

/// The names of a lock file ("name version sha256" lines).
fn locked(text: &str) -> Result<BTreeSet<String>, String> {
    let mut names = BTreeSet::new();
    for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.len() != 3 {
            return Err(format!("not a line of a lock file: {line}"));
        }
        names.insert(words[0].to_string());
    }
    if names.is_empty() { Err("a lock file without a package".into()) } else { Ok(names) }
}

/// The crates of `cargo tree --prefix none --format '{p}|{l}|{r}'` that are not of this repository
/// (those have a path): licences and sources by name. More than one where versions differ in them.
fn add_crates(tree: &str, to: &mut BTreeMap<String, BTreeSet<(String, String)>>) -> Result<(), String> {
    for line in tree.lines().filter(|l| !l.trim().is_empty()) {
        let line = line.trim_end_matches(" (*)");
        let parts: Vec<&str> = line.split('|').collect();
        let [package, licence, url] = parts[..] else { return Err(format!("not a line of cargo tree: {line}")) };
        let (name, version) = package.split_once(' ').ok_or_else(|| format!("no crate: {package}"))?;
        if !version.contains('/') {
            to.entry(name.into()).or_default().insert((licence.trim().into(), url.trim().into()));
        }
    }
    Ok(())
}

/// The packages that a THIRD_PARTY.md has a row for. Only those of BUILT_IN are asked for.
fn rows_of(file: &str) -> Records {
    let mut found = Records::new();
    for line in file.lines() {
        let cells: Vec<&str> = line.trim_matches('|').split(" | ").map(str::trim).collect();
        let Some(name) = cells[0].strip_prefix('`').and_then(|n| n.strip_suffix('`')) else { continue };
        if let [_, licence, origin, url, ..] = cells[..] {
            let of = |t: &str| if t == UNKNOWN { String::new() } else { t.to_string() };
            found.entry(name.into()).or_insert(Record { licence: of(licence), origin: of(origin), url: of(url) });
        }
    }
    found
}

/// What stands where the data says nothing.
const UNKNOWN: &str = "unknown";

fn cell(text: &str) -> String {
    if text.is_empty() { UNKNOWN.into() } else { text.replace('|', "\\|") }
}

struct Input {
    /// A variant and the packages in its image; the network pack is the last one.
    images: Vec<(String, BTreeSet<String>)>,
    tools: BTreeSet<String>,
    records: Records,
    crates: BTreeMap<String, BTreeSet<(String, String)>>,
}

const HEAD: &str = "# Third-party components

Made by `scripts/third-party` from the lock files. Do not edit by hand.

The code of this project is under the Apache License 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)).
This file lists what is not ours: what the images contain of other people's work, and what this
repository has a copy of. Each of these has its own licence. A licence is given as the package
index of Alpine Linux, or the crate itself, gives it; `unknown` stands where they give none. The
exact versions are in the lock files, and in the SBOM of a build.

Not in this list: what the installer or the person downloads to an installed system, and the
tools that build and test the images.

";

const PACKAGES: &str = "## Packages of Alpine Linux

From https://alpinelinux.org/, as they are, but for the files that the build leaves out, unpacks
or replaces. The build recipe of each, with Alpine's patches, is the directory named under
\"Recipe\" in https://gitlab.alpinelinux.org/alpine/aports. `network pack` is the file with wireless drivers
and firmware on the medium of the hardware variants.

`custom` is all that the index says of the firmware packages. The licence of each firmware file
is in [recipe/firmware-licences/INDEX](recipe/firmware-licences/INDEX), and the texts are next to
it.

";

fn render(input: &Input) -> Result<String, String> {
    let record = |name: &str| {
        input.records.get(name).ok_or_else(|| format!("nothing is known of the package {name}: run scripts/third-party"))
    };
    let mut out = format!("{HEAD}{PACKAGES}| Package | Licence | Recipe | Source | In |\n|---|---|---|---|---|\n");
    for name in input.images.iter().flat_map(|(_, names)| names).collect::<BTreeSet<_>>() {
        let r = record(name)?;
        let within: Vec<&str> = input.images.iter().filter(|(_, n)| n.contains(name)).map(|(v, _)| v.as_str()).collect();
        out += &format!("| `{name}` | {} | {} | {} | {} |\n", cell(&r.licence), cell(&r.origin), cell(&r.url), within.join(", "));
    }
    out += "\n## Parts of the build tools\n\nThese packages are not in the images, but something of them is.\n\n";
    out += "| Package | Licence | Recipe | Source | What |\n|---|---|---|---|---|\n";
    for (name, what) in BUILT_IN {
        if !input.tools.contains(name) {
            return Err(format!("the lock file of the build tools has no {name}: correct BUILT_IN in scripts/third_party.rs"));
        }
        let r = record(name)?;
        out += &format!("| `{name}` | {} | {} | {} | {what} |\n", cell(&r.licence), cell(&r.origin), cell(&r.url));
    }
    out += "\n## Rust crates\n\nLinked into our programs in the images.\n\n| Crate | Licence | Source |\n|---|---|---|\n";
    for (name, all) in &input.crates {
        for (licence, url) in all {
            out += &format!("| `{name}` | {} | {} |\n", cell(licence), cell(url));
        }
    }
    out += "\n## Copies in this repository\n\n| What | Where | Licence | Source |\n|---|---|---|---|\n";
    for c in &COPIED {
        out += &format!("| {} | [{}]({}) | {} | {} |\n", c.what, c.at, c.at, c.licence, c.source);
    }
    Ok(out)
}

/// The first line that differs, for the message.
fn first_difference(is: &str, wanted: &str) -> String {
    let (mut a, mut b) = (is.lines(), wanted.lines());
    loop {
        match (a.next(), b.next()) {
            (x, y) if x == y && x.is_some() => {}
            (x, y) => return format!("  it has: {}\n  wanted: {}", x.unwrap_or("(the end)"), y.unwrap_or("(the end)")),
        }
    }
}

fn read(root: &Path, file: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))
}

fn said(root: &Path, program: &str, arguments: &[&str]) -> Result<String, String> {
    let o = Command::new(program).args(arguments).current_dir(root).output().map_err(|e| format!("{program}: {e}"))?;
    if !o.status.success() {
        return Err(format!("{program} {}: {}\n{}", arguments.join(" "), o.status, String::from_utf8_lossy(&o.stderr)));
    }
    String::from_utf8(o.stdout).map_err(|e| format!("{program}: {e}"))
}

/// What recipe.conf says, which is a file for the shell.
struct Recipe {
    /// Each variant, the directory of its image, its lock file and that of its network pack.
    variants: Vec<(String, String, String, String)>,
    /// Where the mirror has its indexes, of every repository.
    indexes: Vec<String>,
}

fn recipe(root: &Path) -> Result<Recipe, String> {
    let text = said(root, "sh", &["-euc", r#". ./recipe.conf
        echo "$ALPINE_MIRROR/$ALPINE_BRANCH $ARCH"
        for v in $VARIANTS; do
            s=$(echo "$v" | tr - _)
            eval "lock=\${LOCK_FILE_$s:-$LOCK_FILE} pack=\${NET_PACK_LOCK_$s:-}"
            out=out/$v; [ "$v" != "$VARIANT" ] || out=out
            echo "$v $out $lock $pack"
        done"#])?;
    let mut lines = text.lines();
    let (base, arch) = lines.next().and_then(|l| l.split_once(' ')).ok_or("recipe.conf names no mirror")?;
    let indexes = ["main", "community"].map(|r| format!("{base}/{r}/{arch}/APKINDEX.tar.gz")).to_vec();
    let mut variants = Vec::new();
    for line in lines {
        let mut w = line.split(' ').map(String::from);
        match (w.next(), w.next(), w.next(), w.next()) {
            (Some(v), Some(out), Some(lock), pack) => variants.push((v, out, lock, pack.unwrap_or_default())),
            _ => return Err(format!("recipe.conf: {line}")),
        }
    }
    Ok(Recipe { variants, indexes })
}

fn gather(root: &Path, check: bool) -> Result<Input, String> {
    let recipe = recipe(root)?;
    let mut records = Records::new();
    if check {
        for (_, out, _, pack) in &recipe.variants {
            let built = |f: String| read(root, &f).map_err(|e| format!("{e}: the check reads the images of every variant, run ./build.sh all for each"));
            add_records(&built(format!("{out}/rootfs/lib/apk/db/installed"))?, &mut records);
            if !pack.is_empty() {
                add_records(&built(format!("{out}/net-pack.installed"))?, &mut records);
            }
        }
        let rows = rows_of(&read(root, TARGET)?);
        for (name, _) in BUILT_IN {
            if let Some(r) = rows.get(name) {
                records.entry(name.into()).or_insert(r.clone());
            }
        }
    } else {
        for url in &recipe.indexes {
            add_records(&said(root, "sh", &["-c", "curl -fsSL --retry 3 \"$1\" | tar -xzO APKINDEX", "sh", url])?, &mut records);
        }
    }
    let mut images = Vec::new();
    let mut packed = BTreeSet::new();
    for (variant, _, lock, pack) in recipe.variants {
        images.push((variant, locked(&read(root, &lock)?).map_err(|e| format!("{lock}: {e}"))?));
        if !pack.is_empty() {
            packed.extend(locked(&read(root, &pack)?).map_err(|e| format!("{pack}: {e}"))?);
        }
    }
    images.push(("network pack".into(), packed));

    let mut crates = BTreeMap::new();
    for lock in said(root, "git", &["ls-files", "Cargo.lock", "*/Cargo.lock"])?.lines() {
        if !NOT_IN_IMAGE.contains(&lock) && read(root, lock)?.lines().any(|l| l.starts_with("source = ")) {
            let manifest = lock.replace("Cargo.lock", "Cargo.toml");
            // Every feature: what only the desktop builds (launcher/surface) counts as well.
            let tree = said(root, "cargo", &["tree", "--locked", "--manifest-path", &manifest, "--workspace", "--all-features",
                "--target", "x86_64-unknown-linux-musl", "--edges", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}|{l}|{r}"])?;
            add_crates(&tree, &mut crates)?;
        }
    }
    for c in &COPIED {
        let (file, words) = c.says;
        if !root.join(c.at).exists() || !read(root, file)?.contains(words) {
            return Err(format!("{}: {} is gone, or {file} does not say \"{words}\": correct COPIED in scripts/third_party.rs", c.what, c.at));
        }
    }
    Ok(Input { images, tools: locked(&read(root, "recipe/tools.lock")?)?, records, crates })
}

fn run(root: &Path, check: bool) -> Result<String, String> {
    let input = gather(root, check)?;
    let wanted = render(&input)?;
    let packages = input.images.iter().flat_map(|(_, n)| n).collect::<BTreeSet<_>>().len();
    let counts = format!("{packages} packages, {} of the build tools, {} crates, {} copies", BUILT_IN.len(), input.crates.len(), COPIED.len());
    if !check {
        std::fs::write(root.join(TARGET), wanted).map_err(|e| format!("{TARGET}: {e}"))?;
        return Ok(format!("wrote {TARGET}: {counts}"));
    }
    let is = read(root, TARGET)?;
    if is != wanted {
        return Err(format!("{TARGET} is out of date, run scripts/third-party:\n{}", first_difference(&is, &wanted)));
    }
    Ok(format!("{TARGET} is up to date: {counts}"))
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (root, check) = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [root] if !root.starts_with('-') => (root, false),
        [root, "--check"] => (root, true),
        _ => {
            eprintln!("usage: scripts/third-party [--check]");
            return ExitCode::from(2);
        }
    };
    match run(Path::new(root), check) {
        Ok(said) => {
            println!("{said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("third-party: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = "C:Q1=\nP:busybox\nV:1.38.0-r13\nL:GPL-2.0-only\no:busybox\nU:https://busybox.net/\n\n\
                      P:busybox-openrc\nV:1.38.0-r13\nL:GPL-2.0-only\no:busybox\nU:https://busybox.net/\n\n\
                      P:bare\nV:1-r0\n\nP:firmware-x\nV:1-r0\nL:custom\nU:https://x.example/\n";
    const TREE: &str = "vw v0.1.0 (/src/views/vw)|Apache-2.0|\nlibc v0.2.1|MIT OR Apache-2.0|https://l.example\n\
                        two v1.0.0|MIT|https://t.example\ntwo v2.0.0|MIT|https://t.example\ntwo v2.0.0|MIT|https://t.example (*)\n";

    fn names(of: &[&str]) -> BTreeSet<String> {
        of.iter().map(|n| n.to_string()).collect()
    }

    fn input() -> Input {
        let mut records = Records::new();
        add_records(DB, &mut records);
        for (name, _) in BUILT_IN {
            add_records(&format!("P:{name}\nL:MIT\nU:https://b.example/{name}\n"), &mut records);
        }
        let mut crates = BTreeMap::new();
        add_crates(TREE, &mut crates).unwrap();
        Input {
            images: vec![
                ("core-vm".into(), names(&["busybox"])),
                ("core-hw".into(), names(&["busybox", "busybox-openrc", "bare"])),
                ("network pack".into(), names(&["firmware-x"])),
            ],
            tools: BUILT_IN.iter().map(|(n, _)| n.to_string()).collect(),
            records,
            crates,
        }
    }

    #[test]
    fn a_row_has_the_licence_the_source_and_the_images() {
        let text = render(&input()).unwrap();
        for row in [
            "| `busybox` | GPL-2.0-only | busybox | https://busybox.net/ | core-vm, core-hw |",
            "| `busybox-openrc` | GPL-2.0-only | busybox | https://busybox.net/ | core-hw |",
            "| `firmware-x` | custom | firmware-x | https://x.example/ | network pack |",
            "| `libc` | MIT OR Apache-2.0 | https://l.example |",
            "| `two` | MIT | https://t.example |",
        ] {
            assert_eq!(text.lines().filter(|l| *l == row).count(), 1, "{row}\n{text}");
        }
        assert!(!text.contains("`vw`"), "a crate of this repository is not someone else's");
    }

    #[test]
    fn what_is_not_known_is_named_as_unknown() {
        assert!(render(&input()).unwrap().contains("| `bare` | unknown | bare | unknown | core-hw |"));
    }

    #[test]
    fn a_new_version_changes_nothing() {
        let mut i = input();
        i.records.clear();
        add_records(&DB.replace("1.38.0-r13", "1.39.0-r0"), &mut i.records);
        for (name, r) in input().records {
            i.records.entry(name).or_insert(r);
        }
        i.crates.clear();
        add_crates(&TREE.replace("v0.2.1", "v0.3.0"), &mut i.crates).unwrap();
        assert_eq!(render(&i).unwrap(), render(&input()).unwrap());
        let lock = |v: &str| locked(&format!("# x\nbusybox {v} 00\n")).unwrap();
        assert_eq!(lock("1.38.0-r13"), lock("1.39.0-r0"));
    }

    #[test]
    fn a_package_more_or_less_or_another_licence_changes_the_file() {
        let was = render(&input()).unwrap();
        let mut more = input();
        more.images[0].1.insert("bare".into());
        let mut less = input();
        less.images[1].1.remove("busybox-openrc");
        let mut other = input();
        other.records.get_mut("busybox").unwrap().licence = "MIT".into();
        let mut krate = input();
        krate.crates.remove("libc");
        for i in [more, less, other, krate] {
            let now = render(&i).unwrap();
            assert_ne!(now, was);
            assert!(first_difference(&was, &now).contains("it has: | `"));
        }
    }

    #[test]
    fn a_package_without_a_record_is_an_error() {
        let mut i = input();
        i.images[0].1.insert("nowhere".into());
        assert!(render(&i).unwrap_err().contains("nowhere"));
        let mut i = input();
        i.tools.remove("rust");
        assert!(render(&i).unwrap_err().contains("rust"));
    }

    #[test]
    fn the_rows_of_the_file_are_read_back() {
        let i = input();
        let rows = rows_of(&render(&i).unwrap());
        for name in ["rust", "gcc", "bare", "busybox"] {
            assert_eq!(rows[name], i.records[name]);
        }
    }

    #[test]
    fn a_line_that_is_not_understood_is_an_error() {
        assert!(locked("busybox 1.38.0-r13\n").is_err());
        assert!(locked("# nothing\n").is_err());
        assert!(add_crates("libc v0.2.1|MIT\n", &mut BTreeMap::new()).is_err());
    }
}
