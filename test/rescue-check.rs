//! Substantive checks of the T04.14 live-USB rescue transcript (compiled with rustc by
//! test/rescue.sh; the shell only boots the VM and passes the transcript here).
//!
//! Reads tagged lines `RESCUE|<key>=<value>` from stdin, plus three arguments: the product
//! id, the expected sha256 of the file restored from the backup, and a mode-600 file holding
//! the generated LUKS passphrase (which must never appear in the transcript).
use std::collections::HashMap;
use std::io::{self, Read};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: rescue-check <product id> <expected sha256> <passphrase file>");
        return ExitCode::from(2);
    }
    let (id, want_sha, pass_file) = (&args[1], &args[2], &args[3]);
    let mut text = String::new();
    if io::stdin().read_to_string(&mut text).is_err() {
        eprintln!("rescue-check: cannot read the transcript");
        return ExitCode::from(2);
    }
    let mut fields: HashMap<&str, Vec<&str>> = HashMap::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("RESCUE|") {
            if let Some((k, v)) = rest.split_once('=') {
                fields.entry(k).or_default().push(v);
            }
        }
    }
    let get = |key: &str| -> &str { fields.get(key).and_then(|v| v.first().copied()).unwrap_or("") };
    let mut fail = 0usize;
    let mut check = |good: bool, desc: &str| {
        if good {
            println!("ok   - {desc}");
        } else {
            println!("FAIL - {desc}");
            fail += 1;
        }
    };

    let root = format!("{id}-root");
    let part = "/dev/vda2";
    let listed = format!("/dev/vda {part} locked");

    // Detection and the offer, without touching the installer's erase path.
    check(get("usage") == "usage: os-rescue list", "os-rescue --help describes the live-medium rescue command");
    check(get("list") == listed, "os-rescue list finds the installed root partition by its GPT name and LUKS header");
    check(get("welcome_note") == "yes", "the live first console's welcome names the installed system");
    check(get("offer") == "yes", "the live first console offers to unlock and repair it");
    check(get("prompt") == "yes", "cryptsetup asks for the passphrase at its own prompt");

    // Unlock, fsck.ext4 and mount read-write.
    check(
        fields.get("wizard").is_some_and(|v| v.iter().any(|l| {
            l.starts_with(&format!("os-rescue: {part} opened, checked with fsck.ext4 ("))
                && l.ends_with("), mounted read-write at /mnt")
                && (l.contains("(clean)") || l.contains("(repaired)"))
        })),
        "unlocking runs cryptsetup open, fsck.ext4 on the found root partition and mounts it read-write at /mnt",
    );
    check(
        fields.get("fsck_line").is_some_and(|v| v.iter().any(|l| {
            l.contains(&root)
                && ["recovering journal", "clean", "FILE SYSTEM WAS MODIFIED", "Clearing orphaned inode"]
                    .iter().any(|w| l.contains(w))
        })),
        "fsck.ext4's own report is shown on the wizard's console",
    );
    check(
        get("mount").starts_with("/dev/mapper/os-rescue ext4 rw"),
        "the rescue root is mounted read-write from our mapping",
    );
    check(get("list_open") == "/dev/vda /dev/vda2 open", "os-rescue list reports the mapping as open while the session is using it");

    // Backup restore from the live session against the mounted root.
    check(get("restore_rc") == "0", "rang backup --root /mnt restore latest exits 0 from the live session");
    check(get("restored_sha") == want_sha, "the restored file has the sha256 it had in the installed system's snapshot");

    // The installer's erase path is untouched.
    check(get("installer_state") == "none", "the wizard never entered any installer step (no /run/installer state)");
    check(!get("ptuuid_before").is_empty() && get("ptuuid_before") == get("ptuuid_after"), "the disk's GPT UUID is unchanged");
    check(!get("esp_before").is_empty() && get("esp_before") == get("esp_after"), "the ESP's UUID is unchanged");
    check(get("esp_file") == "yes", "the installed boot image is still on the ESP");

    // Clean close.
    check(get("closed") == "yes", "leaving the rescue shell closes the mounted root and mapping cleanly");
    check(get("mount_after").is_empty(), "nothing is left mounted at /mnt");
    check(get("mapper_after") == "closed", "/dev/mapper/os-rescue is gone");
    check(get("list_after") == listed, "the installed root is locked again afterwards");

    // No generated secret in the transcript.
    let secret = std::fs::read_to_string(pass_file).unwrap_or_default();
    let secret = secret.trim();
    check(!secret.is_empty() && !text.contains(secret), "the generated LUKS passphrase never appears in the captured output");
    let key_word = regex_like_key_word(&text);
    check(!key_word, "no recovery-key-shaped word appears in the captured output");

    if fail == 0 {
        println!("rescue-check: all checks passed");
    } else {
        eprintln!("rescue-check: {fail} failed");
    }
    ExitCode::from((fail != 0) as u8)
}

/// A standalone word of 24+ symbols from the recovery key's alphabet `A-HJ-NP-Z2-9`.
fn regex_like_key_word(text: &str) -> bool {
    let ok = |c: char| matches!(c, 'A'..='H' | 'J'..='N' | 'P'..='Z' | '2'..='9');
    let mut run = 0;
    for c in text.chars().chain(std::iter::once(' ')) {
        if ok(c) {
            run += 1;
        } else {
            if run >= 24 {
                return true;
            }
            run = 0;
        }
    }
    false
}
