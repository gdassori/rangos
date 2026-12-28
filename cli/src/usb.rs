//! `rang usb write` (T11.7, D11.2): `cli/data/usb.sh`, the script that is also a file of every
//! release, run from inside this program. Nothing about the writing is here: there is one
//! implementation, and it is the one that people on other systems have. What is added is the
//! root key this program was built with (`build.rs`), as `scripts/release` adds it to the file.
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::Command;

const SCRIPT: &str = include_str!("../data/usb.sh");

/// The section of rang(1).
pub const MAN: &str = "\
.SH USB
.B rang usb write
[\\fIoptions\\fR] \\fIimage.iso\\fR [\\fIdisk\\fR]
.PP
Writes the image of a release over the whole of a USB stick and reads all of it back. It is
run as root and needs the package minisign. \\(lqrang usb \\-\\-help\\(rq has the options. Without a disk
it lists those it would take. It has no \\-\\-json.
.PP
Beside the image it needs SHA256SUMS, trust.json and the signatures of both, from the same
release. The root key of the project is in this program, and \\-\\-key takes no other; it has to have signed trust.json, a key
named there SHA256SUMS, and the image must have the sum that is there. Otherwise nothing is
written. A key is good for some months: for an old release you are told until when its key was,
and say \\-\\-expired if it was published before that day. Take that day from the project itself:
with \\-\\-expired a stolen key that was revoked since is taken too, if an older trust.json is
beside the image.
.PP
You see which disk it is and what is on it, and type its name and its size. Refused is a disk
that is mounted or in use in any way, the one this system was started from (and any with the same
image on it, for nobody can tell them apart), a partition, and one that is too small. If the
stick is pulled out or fails while it is written, or the command is stopped, what was on it is
lost and no machine must be started from it; write it anew.
";

/// The script's own help: the text between its two lines `USAGE`.
fn help() -> &'static str {
    SCRIPT.split_once("<<'USAGE'\n").and_then(|(_, rest)| rest.split_once("USAGE\n")).map_or("", |(text, _)| text)
}

/// The script with the root key in it.
fn script() -> String {
    SCRIPT.replacen("\nROOT_KEY=\n", concat!("\nROOT_KEY=", env!("RANG_ROOT_KEY"), "\n"), 1)
}

pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match args.first().map(String::as_str) {
        Some("--help") => {
            let _ = write!(out, "{}", help());
            0
        }
        Some("write") => {
            // In place of this process: signals and the terminal are the script's.
            let e = Command::new("/bin/sh").arg("-c").arg(script()).arg("rang usb write").args(&args[1..]).exec();
            let _ = writeln!(err, "rang usb: cannot start /bin/sh: {e}");
            1
        }
        _ => {
            let _ = write!(err, "{}", help());
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_and_the_place_of_the_key_are_found_in_the_script() {
        assert!(help().starts_with("usage: usb.sh ") && help().ends_with(" is not good.\n"), "{}", help());
        assert!(help().lines().count() <= 25 && help().lines().all(|l| l.len() <= 80));
        assert_eq!(SCRIPT.matches("\nROOT_KEY=\n").count(), 1);
        assert!(script().contains(concat!("\nROOT_KEY=", env!("RANG_ROOT_KEY"), "\n")));
    }
}
