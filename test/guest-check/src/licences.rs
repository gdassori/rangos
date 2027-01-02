//! The licence texts of the crates in the programs of an image, or of an installed disk (F183, D01.7):
//! the file names every crate that the programs themselves name. A program has the path of the source
//! of a crate in it wherever that crate can stop with a message, so this needs no list of them.
//! test/licences.rs has this file too, for the images.
use std::collections::BTreeSet;

/// The crates, `<name>-<version>`, whose sources a program names.
pub fn named_by(program: &[u8]) -> BTreeSet<String> {
    const SOURCES: &[u8] = b"registry/src/";
    let mut found = BTreeSet::new();
    for at in program.windows(SOURCES.len()).enumerate().filter(|(_, w)| *w == SOURCES).map(|(i, _)| i + SOURCES.len()) {
        let path: Vec<&[u8]> = program[at..program.len().min(at + 300)].split(|b| *b == b'/').collect();
        if let [_, krate, _, ..] = path[..] {
            found.insert(String::from_utf8_lossy(krate).into_owned());
        }
    }
    found
}

/// The crates, `<name>-<version>`, that the file has a line for: those before the first text.
pub fn listed(texts: &str) -> BTreeSet<String> {
    let lines = texts.lines().take_while(|l| !l.starts_with("====")).filter(|l| !l.starts_with(' '));
    let names = lines.filter_map(|l| l.split_once(", ")?.0.split_once(' '));
    names.filter(|(_, version)| version.starts_with(|c: char| c.is_ascii_digit())).map(|(n, v)| format!("{n}-{v}")).collect()
}

/// Does the file name the crates of the programs?
pub fn judge(texts: &str, programs: &[Vec<u8>]) -> Result<String, String> {
    let named: BTreeSet<String> = programs.iter().flat_map(|p| named_by(p)).collect();
    let listed = listed(texts);
    let missing: Vec<&String> = named.difference(&listed).collect();
    match (named.len(), missing.len()) {
        (0, _) => Err("the programs name no crate".into()),
        (_, 0) => Ok(format!("{} crates, among them the {} that the programs name", listed.len(), named.len())),
        _ => Err(format!("not in it, but in the programs: {missing:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTS: &str = "About.\n\nCRATES\n\na-b 1.0.0, MIT, https://a\n  LICENSE: text 1\n\nc 2.0.0-rc.1, MIT, \n\n==== text 1 ====\n\nd 3.0.0, no\n";

    #[test]
    fn a_crate_of_a_program_that_is_not_listed_is_found() {
        let program = |krate: &str| format!("\0\u{1}/root/.cargo/registry/src/index.crates.io-00/{krate}/src/lib.rsmore\0").into_bytes();
        assert_eq!(judge(TEXTS, &[program("a-b-1.0.0"), program("c-2.0.0-rc.1")]).unwrap(), "2 crates, among them the 2 that the programs name");
        assert!(judge(TEXTS, &[program("a-b-1.0.0"), program("a-b-1.0.1")]).unwrap_err().contains("a-b-1.0.1"));
        assert!(judge(TEXTS, &[program("d-3.0.0")]).is_err(), "what a text says is no list");
        assert!(judge(TEXTS, &[b"registry/src/".to_vec()]).is_err());
    }
}
