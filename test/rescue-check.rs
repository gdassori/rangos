//! Substantive checks of the T04.14 live-USB rescue transcript (compiled with rustc by
//! test/rescue.sh; the shell only boots the VM and passes the transcript here).
//!
//! Reads tagged lines `RESCUE|<key>=<value>` from stdin, plus three arguments: the product
//! id, the expected sha256 of the file restored from the backup, and a mode-600 file holding
//! the generated LUKS passphrase (which must never appear in the transcript).
//!
//! Every required marker must be present exactly once; a missing marker is a failure, never
//! an empty value that could pass by accident. `#[cfg(test)]` fixtures cover missing markers,
//! failed evidence and clean-vs-repaired classification.
use std::collections::HashMap;
use std::io::{self, Read};
use std::process::ExitCode;

#[derive(Debug, Default)]
struct Fields<'a>(HashMap<&'a str, Vec<&'a str>>);

impl<'a> Fields<'a> {
    fn parse(text: &'a str) -> Self {
        let mut f = Self::default();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("RESCUE|") {
                if let Some((k, v)) = rest.split_once('=') {
                    f.0.entry(k).or_default().push(v);
                }
            }
        }
        f
    }

    /// One and only one occurrence of a required marker, with its exact value (possibly "").
    fn one(&'a self, key: &str) -> Result<&'a str, String> {
        match self.0.get(key).map(|v| v.as_slice()) {
            Some([one]) => Ok(*one),
            Some(many) => Err(format!("marker RESCUE|{key}= appears {} times, expected once", many.len())),
            None => Err(format!("required marker RESCUE|{key}= is missing")),
        }
    }

    /// All occurrences of a marker, requiring at least one.
    fn many(&'a self, key: &str) -> Result<&'a [&'a str], String> {
        match self.0.get(key).map(|v| v.as_slice()) {
            Some(v) if !v.is_empty() => Ok(v),
            _ => Err(format!("required marker RESCUE|{key}= is missing")),
        }
    }
}

fn check(out: &mut Vec<(bool, String)>, good: bool, desc: impl Into<String>) {
    out.push((good, desc.into()));
}

fn evaluate(text: &str, id: &str, want_sha: &str, secret: &str) -> Vec<(bool, String)> {
    let f = Fields::parse(text);
    let mut out = Vec::new();
    let root = format!("{id}-root");

    let ok = |out: &mut Vec<(bool, String)>, key: &str, want: &str, desc: &str| {
        let good = match f.one(key) {
            Ok(v) => v == want,
            Err(why) => {
                check(out, false, format!("{desc} ({why})"));
                return;
            }
        };
        check(out, good, desc);
    };

    // The live session must have ended successfully before any claim is believed.
    ok(&mut out, "live_rc", "0", "the live rescue session exited 0");
    ok(&mut out, "usage", "usage: os-rescue list", "os-rescue --help describes the live-medium rescue command");
    ok(&mut out, "offer", "single /dev/vda /dev/vda2", "os-rescue offer selects the one installed root");
    ok(&mut out, "list", "/dev/vda /dev/vda2 locked", "os-rescue list finds the installed root by its GPT name and LUKS header");
    ok(&mut out, "welcome_note", "yes", "the live first console's welcome names the installed system");
    ok(&mut out, "prompt", "yes", "cryptsetup asks for the passphrase at its own prompt");

    let wizard = f.many("wizard").unwrap_or_default();
    check(&mut out, wizard.iter().any(|l| {
        l.starts_with("os-rescue: /dev/vda2 opened, checked with fsck.ext4 (")
            && l.ends_with("), mounted read-write at /mnt")
    }), "unlocking runs cryptsetup open, fsck.ext4 on the found root partition and mounts it read-write at /mnt");

    // Distinguish a real repair from a clean check: the dirty journal must have been
    // recovered, not merely looked at.
    let repaired = wizard.iter().any(|l| l.contains("fsck.ext4 (repaired)"));
    let fsck = f.many("fsck_line").unwrap_or_default();
    let modified = fsck.iter().any(|l| {
        l.contains(&root) && ["recovering journal", "FILE SYSTEM WAS MODIFIED", "Clearing orphaned inode"]
            .iter().any(|w| l.contains(w))
    });
    let merely_clean = fsck.iter().any(|l| l.contains(&root) && l.contains("clean"))
        && !fsck.iter().any(|l| l.contains(&root) && l.contains("recovering journal"));
    check(&mut out, repaired && modified && !merely_clean && wizard.iter().all(|l| !l.contains("fsck.ext4 (clean)")),
        "fsck.ext4 actually repaired the dirty journal (wizard reported 'repaired', e2fsck reported modified)");

    check(&mut out, f.one("mount").is_ok_and(|v| v.starts_with("/dev/mapper/os-rescue ext4 rw")),
        "the rescue root is mounted read-write from our mapping");
    ok(&mut out, "list_open", "/dev/vda /dev/vda2 open", "os-rescue list reports the mapping as open while the session is using it");

    ok(&mut out, "restore_rc", "0", "rang backup --root /mnt restore latest exits 0 from the live session");
    ok(&mut out, "restored_sha", want_sha, "the restored file has the sha256 it had in the installed system's snapshot");

    // The wizard's own cleanup, observed before any later reopen/close test.
    ok(&mut out, "wizard_mount_after", "", "wizard close left nothing mounted at /mnt (explicit empty marker)");
    ok(&mut out, "wizard_mapper_after", "closed", "wizard close removed /dev/mapper/os-rescue");
    ok(&mut out, "wizard_list_after", "/dev/vda /dev/vda2 locked", "wizard close left the installed root locked again");

    // Busy-mount cleanup failure and the unmounted-but-not-closed retry (Rust close outcome).
    ok(&mut out, "reopen_rc", "0", "os-rescue open succeeds again from the live shell");
    ok(&mut out, "busy_mount_rc", "0", "the busy mount under /mnt was established");
    ok(&mut out, "busy_mounted", "yes", "the busy mount is actually in /proc/mounts");
    ok(&mut out, "busy_unmount_rc", "0", "the busy mount was removed before retry");
    check(&mut out, f.one("close_busy_rc").is_ok_and(|v| v != "0"),
        "os-rescue close fails with a nonzero status while a mount under /mnt is busy");
    ok(&mut out, "close_failure_actionable", "yes", "the close failure names the mount and mapping and gives a retry command");
    check(&mut out, f.one("partial_close_rc").is_ok_and(|v| v != "0"),
        "os-rescue close fails when /mnt is unmounted but /dev/mapper/os-rescue is still held open");
    ok(&mut out, "partial_close_actionable", "yes", "the unmounted-but-not-closed failure names only cryptsetup close as retry");
    ok(&mut out, "close_retry_rc", "0", "after releasing the held mapping, os-rescue close succeeds");

    // The installer's erase path is untouched; declining rescue and ambiguity still enter it.
    ok(&mut out, "installer_state", "none", "the wizard never entered any installer step during rescue");
    let ptuuid = f.one("ptuuid_before").ok();
    check(&mut out, ptuuid.is_some_and(|v| !v.is_empty()) && ptuuid == f.one("ptuuid_after").ok(),
        "the disk's GPT UUID is unchanged");
    let esp_uuid = f.one("esp_before").ok();
    check(&mut out, esp_uuid.is_some_and(|v| !v.is_empty()) && esp_uuid == f.one("esp_after").ok(),
        "the ESP's UUID is unchanged");
    ok(&mut out, "esp_file", "yes", "the installed boot image is still on the ESP");
    ok(&mut out, "decline_continues", "yes", "declining rescue in the offer continues to the ordinary installer's first step");
    ok(&mut out, "erase_plan", "yes", "installer plan --dry-run still prints the unchanged erase confirmation");

    // Clean release through the wizard.
    ok(&mut out, "closed", "yes", "leaving the rescue shell closes the mounted root and mapping cleanly");
    // Explicitly empty value required: a missing marker must never read as "nothing mounted".
    ok(&mut out, "mount_after", "", "nothing is left mounted at /mnt (explicit empty marker)");
    ok(&mut out, "mapper_after", "closed", "/dev/mapper/os-rescue is gone");
    ok(&mut out, "list_after", "/dev/vda /dev/vda2 locked", "the installed root is locked again afterwards");

    // Ambiguity disables rescue selection only; the installer path stays open.
    ok(&mut out, "ambiguous_offer", "ambiguous 2", "two installed roots produce an ambiguous offer, not a selection");
    ok(&mut out, "ambiguous_notice", "yes", "the wizard says rescue is not offered when disks are ambiguous");
    ok(&mut out, "ambiguous_prompt", "absent", "no rescue prompt is shown for ambiguous disks");
    ok(&mut out, "ambiguous_live_rc", "0", "the ambiguous-disks live session exited 0");
    ok(&mut out, "ambiguous_continues", "yes", "ambiguous disks still continue to the ordinary installer's first step");
    ok(&mut out, "ambiguous_disks", "2", "the ordinary installer still sees both attached disks");

    // No generated secret in the transcript.
    check(&mut out, !secret.is_empty() && !text.contains(secret),
        "the generated LUKS passphrase never appears in the captured output");
    check(&mut out, !key_word(text), "no recovery-key-shaped word appears in the captured output");
    out
}

/// A standalone word of 24+ symbols from the recovery key's alphabet `A-HJ-NP-Z2-9`.
fn key_word(text: &str) -> bool {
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
    let secret = std::fs::read_to_string(pass_file).unwrap_or_default();
    let results = evaluate(&text, id, want_sha, secret.trim());
    let mut fail = 0usize;
    for (good, desc) in &results {
        if *good {
            println!("ok   - {desc}");
        } else {
            println!("FAIL - {desc}");
            fail += 1;
        }
    }
    if fail == 0 {
        println!("rescue-check: all checks passed");
    } else {
        eprintln!("rescue-check: {fail} failed");
    }
    ExitCode::from((fail != 0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "7e5e9c8c9e88e5c086927f7261a97d962669b11e60f77be2fb23a94938d6bd9e";
    const SECRET: &str = "SECRET1234567890ABCDEFGH";

    fn good() -> String {
        [
            "RESCUE|live_rc=0",
            "RESCUE|usage=usage: os-rescue list",
            "RESCUE|offer=single /dev/vda /dev/vda2",
            "RESCUE|list=/dev/vda /dev/vda2 locked",
            "RESCUE|welcome_note=yes",
            "RESCUE|prompt=yes",
            "RESCUE|wizard=os-rescue: /dev/vda2 opened, checked with fsck.ext4 (repaired), mounted read-write at /mnt",
            "RESCUE|fsck_line=rangos-root: recovering journal",
            "RESCUE|fsck_line=rangos-root: Clearing orphaned inode 8618",
            "RESCUE|mount=/dev/mapper/os-rescue ext4 rw,relatime",
            "RESCUE|list_open=/dev/vda /dev/vda2 open",
            "RESCUE|restore_rc=0",
            "RESCUE|restored_sha=7e5e9c8c9e88e5c086927f7261a97d962669b11e60f77be2fb23a94938d6bd9e",
            "RESCUE|wizard_mount_after=",
            "RESCUE|wizard_mapper_after=closed",
            "RESCUE|wizard_list_after=/dev/vda /dev/vda2 locked",
            "RESCUE|reopen_rc=0",
            "RESCUE|busy_mount_rc=0",
            "RESCUE|busy_mounted=yes",
            "RESCUE|busy_unmount_rc=0",
            "RESCUE|close_busy_rc=1",
            "RESCUE|close_failure_actionable=yes",
            "RESCUE|partial_close_rc=1",
            "RESCUE|partial_close_actionable=yes",
            "RESCUE|close_retry_rc=0",
            "RESCUE|installer_state=none",
            "RESCUE|ptuuid_before=2c1858f6251331429e6e54fd0c743856",
            "RESCUE|ptuuid_after=2c1858f6251331429e6e54fd0c743856",
            "RESCUE|esp_before=/dev/vda1: LABEL=\"RANGOS\" UUID=\"0C25-7229\" TYPE=\"vfat\"",
            "RESCUE|esp_after=/dev/vda1: LABEL=\"RANGOS\" UUID=\"0C25-7229\" TYPE=\"vfat\"",
            "RESCUE|esp_file=yes",
            "RESCUE|decline_continues=yes",
            "RESCUE|erase_plan=yes",
            "RESCUE|closed=yes",
            "RESCUE|mount_after=",
            "RESCUE|mapper_after=closed",
            "RESCUE|list_after=/dev/vda /dev/vda2 locked",
            "RESCUE|ambiguous_live_rc=0",
            "RESCUE|ambiguous_offer=ambiguous 2",
            "RESCUE|ambiguous_notice=yes",
            "RESCUE|ambiguous_prompt=absent",
            "RESCUE|ambiguous_continues=yes",
            "RESCUE|ambiguous_disks=2",
        ].join("\n") + "\n"
    }

    fn failures(text: &str) -> Vec<String> {
        evaluate(text, "rangos", SHA, SECRET).into_iter().filter_map(|(ok, d)| (!ok).then_some(d)).collect()
    }

    #[test]
    fn complete_transcript_passes() {
        assert!(failures(&good()).is_empty(), "{:?}", failures(&good()));
    }

    #[test]
    fn a_missing_explicit_marker_fails_even_when_its_value_would_be_empty() {
        let text = good().replace("RESCUE|mount_after=\n", "");
        let bad = failures(&text);
        assert!(bad.iter().any(|d| d.contains("mount_after") && d.contains("missing")), "{bad:?}");
    }

    #[test]
    fn a_duplicate_marker_fails_uniqueness() {
        let text = good() + "RESCUE|live_rc=0\n";
        let bad = failures(&text);
        assert!(bad.iter().any(|d| d.contains("live_rc") && d.contains("once")), "{bad:?}");
    }

    #[test]
    fn failed_session_or_failed_restore_never_passes() {
        let text = good().replace("RESCUE|live_rc=0", "RESCUE|live_rc=1");
        assert!(failures(&text).iter().any(|d| d.contains("exited 0")), "{:?}", failures(&text));
        let text = good().replace("RESCUE|restore_rc=0", "RESCUE|restore_rc=1");
        assert!(failures(&text).iter().any(|d| d.contains("restore latest exits 0")), "{:?}", failures(&text));
    }

    #[test]
    fn a_clean_check_is_not_accepted_as_a_repair() {
        let text = good()
            .replace("fsck.ext4 (repaired)", "fsck.ext4 (clean)")
            .replace("rangos-root: recovering journal", "rangos-root: clean, 8904/64512 files")
            .replace("rangos-root: Clearing orphaned inode 8618\n", "");
        let bad = failures(&text);
        assert!(bad.iter().any(|d| d.contains("actually repaired")), "{bad:?}");
    }

    #[test]
    fn wizard_cleanup_and_busy_setup_evidence_is_required() {
        for (drop_key, expect) in [
            ("RESCUE|wizard_mount_after=\n", "wizard close left nothing mounted"),
            ("RESCUE|wizard_mapper_after=closed\n", "wizard close removed /dev/mapper/os-rescue"),
            ("RESCUE|wizard_list_after=/dev/vda /dev/vda2 locked\n", "wizard close left the installed root locked"),
            ("RESCUE|reopen_rc=0\n", "os-rescue open succeeds again"),
            ("RESCUE|busy_mount_rc=0\n", "busy mount under /mnt was established"),
            ("RESCUE|busy_mounted=yes\n", "busy mount is actually in /proc/mounts"),
            ("RESCUE|busy_unmount_rc=0\n", "busy mount was removed"),
            ("RESCUE|partial_close_rc=1\n", "unmounted but /dev/mapper/os-rescue is still held"),
            ("RESCUE|partial_close_actionable=yes\n", "unmounted-but-not-closed failure"),
        ] {
            let text = good().replace(drop_key, "");
            let bad = failures(&text);
            assert!(bad.iter().any(|d| d.contains(expect)), "dropping {drop_key:?}: {bad:?}");
        }
        let text = good().replace("RESCUE|reopen_rc=0", "RESCUE|reopen_rc=1");
        assert!(failures(&text).iter().any(|d| d.contains("os-rescue open succeeds again")));
        let text = good().replace("RESCUE|busy_mounted=yes", "RESCUE|busy_mounted=no");
        assert!(failures(&text).iter().any(|d| d.contains("busy mount is actually in /proc/mounts")));
        let text = good().replace("RESCUE|partial_close_rc=1", "RESCUE|partial_close_rc=0");
        assert!(failures(&text).iter().any(|d| d.contains("still held open")));
    }

    #[test]
    fn a_leaked_secret_fails() {
        let text = good() + "note: SECRET1234567890ABCDEFGH\n";
        assert!(failures(&text).iter().any(|d| d.contains("passphrase never appears")), "{:?}", failures(&text));
    }
}
