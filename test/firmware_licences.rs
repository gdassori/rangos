//! What test/firmware-licences.sh has Rust decide about the licences next to the firmware of an
//! image (F89): each firmware file has the texts that FILES names for it, unchanged from
//! recipe/firmware-licences, and the wireless regulatory database, which is not of linux-firmware,
//! has the licence of its authors with their copyright lines, not a word about where it is.
//!
//! Usage: firmware_licences <recipe/firmware-licences> <directory of an image with FILES>
use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;

/// The licence of wireless-regdb: its authors, what it grants, what it does not promise.
const REGDB: [&str; 5] = [
    "Copyright (c) 2008, Luis R. Rodriguez ",
    "Copyright (c) 2008, Johannes Berg ",
    "Copyright (c) 2008, Michael Green ",
    "Permission to use, copy, modify, and/or distribute this software for any\n",
    "THE SOFTWARE IS PROVIDED \"AS IS\" AND THE AUTHOR DISCLAIMS ALL WARRANTIES\n",
];

/// `read` gives a file of the repository's directory (true) or of the image's.
fn judge(files: &str, read: impl Fn(bool, &str) -> Result<Vec<u8>, String>) -> Result<String, String> {
    let mut texts = BTreeSet::new();
    let mut count = 0;
    for line in files.lines() {
        let (file, names) = line.split_once('\t').ok_or_else(|| format!("FILES: {line}"))?;
        count += 1;
        for name in names.split(' ') {
            let text = read(false, name).map_err(|e| format!("{file}: {e}"))?;
            if text.is_empty() || text != read(true, name)? {
                return Err(format!("{file}: {name} is not the text of the repository"));
            }
            if file.starts_with("regulatory.db") {
                let text = String::from_utf8_lossy(&text);
                if let Some(missing) = REGDB.iter().find(|part| !text.contains(**part)) {
                    return Err(format!("{file}: {name} is not the licence of wireless-regdb, it lacks: {}", missing.trim()));
                }
            }
            texts.insert(name);
        }
    }
    if count == 0 { Err("FILES names no file".into()) } else { Ok(format!("{count} files, {} texts", texts.len())) }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [repository, image] = &arguments[..] else {
        eprintln!("usage: firmware_licences <recipe/firmware-licences> <directory of an image>");
        return ExitCode::from(2);
    };
    let read = |ours: bool, name: &str| {
        let path = Path::new(if ours { repository } else { image }).join(name);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    };
    match read(false, "FILES").and_then(|files| judge(&String::from_utf8_lossy(&files), read)) {
        Ok(said) => {
            println!("ok   - {image}: {said}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            println!("FAIL - {image}: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &str = "regulatory.db\tR\ntigon/tg3.bin\tT\n";

    fn with(regdb: &str, image: &str) -> Result<String, String> {
        judge(FILES, |ours, name| match (name, ours) {
            ("R", _) => Ok(regdb.into()),
            ("T", true) => Ok("the text".into()),
            ("T", false) if image.is_empty() => Err("no T".into()),
            _ => Ok(image.into()),
        })
    }

    #[test]
    fn the_licence_of_the_authors_passes_and_a_notice_does_not() {
        assert_eq!(with(&REGDB.concat(), "the text").unwrap(), "2 files, 2 texts");
        assert!(with("The licence text is in the source of wireless-regdb.\n", "the text").is_err());
        for part in REGDB {
            assert!(with(&REGDB.concat().replace(part, ""), "the text").is_err(), "{part}");
        }
    }

    #[test]
    fn a_text_that_is_missing_or_changed_fails() {
        assert!(with(&REGDB.concat(), "").is_err());
        assert!(with(&REGDB.concat(), "another text").is_err());
        assert!(judge("", |_, _| Ok(Vec::new())).is_err());
    }
}
