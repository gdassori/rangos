//! F147: the two copies of the boot loader on the ESP follow the package systemd-boot. On an installed
//! disk, started with the firmware of a machine that has Secure Boot (test/loader-upgrade.sh), one part
//! for each start:
//!
//! - `loader-prepare`: what the installer left; an operation that is none of the loader's; the keys of
//!   this machine are made ready for the firmware, which takes them at the next start;
//! - `loader-refused`: from here on Secure Boot is on, and the hook of apk is away, as on a machine that
//!   was installed before there was one. The package gets another version. No room, an ESP that was not
//!   checked, and one that is not this machine's. Then the work is held before the first rename, and the
//!   machine is switched off;
//! - `loader-goes-on`: the same, held before the second rename;
//! - `loader-ends`: the next operation completes it;
//! - `loader-follows`: started from the other path. An update, a rollback, an apk by hand, and
//!   the answers in JSON.
//!
//! Which version a file is, is read from the mark the loader has in it; which one the firmware has
//! started, and from where, from the variables it leaves.
use crate::machine::{root, run, Ended, Machine};
use crate::Report;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SOURCE: &str = "/usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const FALLBACK: &str = "/boot/efi/EFI/BOOT/BOOTX64.EFI";
const MAIN: &str = "/boot/efi/EFI/systemd/systemd-bootx64.efi";
pub const HOOK: [&str; 2] = ["/lib/apk/commit_hooks.d/50-boot-loader", "/root/50-boot-loader"];
pub const CHECKED: [&str; 2] = ["/run/esp.checked", "/run/esp.checked.t"];
const WORLD: &str = "/etc/apk/world";
const FILLER: &str = "/boot/efi/filler";
/// The version of before, kept for the next start.
const FIRST: &str = "/root/loader.first";
const RENEWED: &str = "the boot loader was renewed";

pub fn sh(script: &str) -> Result<String, String> {
    root(&["sh", "-euc", script])
}

fn write(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))
}

pub fn rename([from, to]: [&str; 2]) -> Result<(), String> {
    root(&["mv", from, to]).map(drop)
}

fn beside(copy: &str) -> PathBuf {
    format!("{copy}.new").into()
}

/// `systemd-boot 262.2-0`, from the mark `#### LoaderInfo: systemd-boot 262.2-0 ####`.
fn mark(program: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(program);
    Some(text.split_once("#### LoaderInfo: ")?.1.split_once(" ####")?.0.to_string())
}

fn version(file: impl AsRef<Path>) -> String {
    std::fs::read(file).ok().and_then(|f| mark(&f)).unwrap_or_else(|| "none".to_string())
}

fn secrets() -> Result<PathBuf, String> {
    let etc = std::fs::read_dir("/etc").map_err(|e| format!("/etc: {e}"))?;
    etc.flatten().map(|d| d.path().join("secrets")).find(|p| p.join("db.crt").is_file()).ok_or("no keys of this machine below /etc".into())
}

fn is_signed(file: &Path) -> Result<(), String> {
    root(&["sbverify", "--cert", &secrets()?.join("db.crt").to_string_lossy(), &file.to_string_lossy()]).map(drop)
}

/// The versions of the two copies, both signed by this machine.
fn copies() -> Result<[String; 2], String> {
    [FALLBACK, MAIN].iter().try_for_each(|c| is_signed(Path::new(c)))?;
    Ok([version(FALLBACK), version(MAIN)])
}

/// Both copies are that version, which the package has too, and nothing is left beside them.
fn both(want: &str) -> Result<(), String> {
    let (package, copies) = (version(SOURCE), copies()?);
    let left = [FALLBACK, MAIN].iter().filter(|c| beside(c).exists()).count();
    if package == want && copies == [want, want] && left == 0 { Ok(()) } else { Err(format!("the package: {package}\nthe copies: {copies:?}\nexpected: {want}\nleft beside them: {left}")) }
}

/// What a write to one of the two would change: no signature is twice the same.
fn stamps() -> Result<String, String> {
    sh(&format!("stat -c '%n %Y' {FALLBACK} {MAIN}; sha256sum {FALLBACK} {MAIN}; ls /boot/efi/EFI/*"))
}

/// A text, or a number of one byte, without what stands around it.
fn variable(name: &str) -> String {
    let bytes = std::fs::read(format!("/sys/firmware/efi/efivars/{name}")).unwrap_or_default();
    // The first four bytes are its attributes.
    match bytes.get(4..).unwrap_or_default() {
        [one] => one.to_string(),
        text => text.iter().filter(|b| **b != 0).map(|b| *b as char).collect(),
    }
}

/// This start of the machine: Secure Boot, which loader, and from which path.
fn started(want: &str, path: &str) -> Result<(), String> {
    sh("grep -q ' efivarfs ' /proc/mounts || mount -t efivarfs efivarfs /sys/firmware/efi/efivars")?;
    const LOADER: &str = "4a67b082-0a4c-41cf-b6c7-440b29bb8c4f";
    let secure = variable("SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c");
    let (info, from) = (variable(&format!("LoaderInfo-{LOADER}")), variable(&format!("LoaderImageIdentifier-{LOADER}")));
    let here = format!("/boot/efi{}", from.replace('\\', "/"));
    if secure == "1" && info == want && here.eq_ignore_ascii_case(path) { Ok(()) } else { Err(format!("SecureBoot: {secure:?}\nLoaderInfo: {info:?}\nLoaderImageIdentifier: {from:?}\nexpected: {want:?} from {path}")) }
}

pub fn ends(ran: &Ended, code: i32, words: &str) -> Result<(), String> {
    if ran.code == Some(code) && ran.said.contains(words) { Ok(()) } else { Err(format!("expected: exit status {code}, and: {words}\n{}", ran.told())) }
}

/// It ends with 0, the hook of apk renewed the loader, and its standard output is one JSON document.
fn one_document(argv: &[&str]) -> Result<(), String> {
    let out = Command::new(argv[0]).args(&argv[1..]).stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", argv[0]))?;
    let (said, errors) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    write("/run/t-json", &said)?;
    let one = run(&["jq", "-es", "length == 1", "/run/t-json"])?;
    if out.status.success() && one.code == Some(0) && errors.contains(&format!("boot-loader: {RENEWED}")) { Ok(()) } else { Err(format!("{}\nstdout:\n{said}\nstderr:\n{errors}\njq: {}", out.status, one.told())) }
}

pub fn is(report: &mut Report, what: &str, result: Result<(), String>) {
    report.check(what, result.is_ok(), &result.err().unwrap_or_default());
}

/// The world file asks for that version of a package in it, or for any. All of `/etc` is committed.
pub fn world(package: &str, version: &str) -> Result<(), String> {
    sh(&format!("sed -i 's/^{package}\\([=<>~].*\\)\\?$/{package}{version}/' {WORLD}; grep -q '^{package}{version}$' {WORLD}; git -C /etc add -A; git -C /etc commit -q -m 'another {package}'")).map(drop)
}

/// A version of a package that the repositories have and that is not installed.
pub fn other_version(package: &str) -> Result<String, String> {
    let listed = root(&["apk", "list", "-a", package])?;
    let here = root(&["apk", "list", "-I", package])?;
    let name = |l: &str| l.split(' ').next().unwrap_or_default().trim_start_matches(&format!("{package}-")).to_string();
    listed.lines().map(name).find(|v| !v.is_empty() && *v != name(&here)).ok_or(format!("no other version of {package}:\n{listed}"))
}

/// The ESP has no room, until this is dropped.
pub struct Full;

impl Drop for Full {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(FILLER);
    }
}

pub fn fill() -> Result<Full, String> {
    let free: u64 = sh("stat -f -c '%a %S' /boot/efi | { read -r a s; echo $((a * s / 1024)); }")?.trim().parse().map_err(|e| format!("the free space: {e}"))?;
    sh(&format!("dd if=/dev/zero of={FILLER} bs=1024 count={} 2>/dev/null; sync", free - 100))?;
    Ok(Full)
}

fn head() -> Result<String, String> {
    Ok(root(&["git", "-C", "/etc", "rev-parse", "HEAD"])?.trim().to_string())
}

/// `rang apply` up to the moment when `new` is written and verified, before it is renamed: there
/// `sbverify` does not come back. The machine is switched off then, by the test.
fn hold(m: &Machine, new: &Path) -> Result<(), String> {
    write("/root/sbverify.held", &format!("#!/bin/sh\ncase \"$*\" in *'{}') : > /run/t-held; sleep 1000 ;; esac\nexec /root/sbverify \"$@\"\n", new.display()))?;
    sh("[ -e /root/sbverify ] || cp /usr/bin/sbverify /root/sbverify; chmod 755 /root/sbverify.held; mount --bind /root/sbverify.held /usr/bin/sbverify")?;
    let log = std::fs::File::create("/run/t-log").map_err(|e| e.to_string())?;
    let mut child = Command::new("rang").arg("apply").stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log).spawn().map_err(|e| format!("rang: {e}"))?;
    let held = m.until(60.0, || Path::new("/run/t-held").exists() || child.try_wait().is_ok_and(|s| s.is_some()));
    sh("umount -l /usr/bin/sbverify")?;
    if held && Path::new("/run/t-held").exists() { Ok(()) } else { Err(format!("it did not come to {}\n{}", new.display(), std::fs::read_to_string("/run/t-log").unwrap_or_default())) }
}

pub fn prepare(report: &mut Report) -> Result<(), String> {
    let first = version(SOURCE);
    write(FIRST, &first)?;
    is(report, "the installer has put the loader of the package at both paths, signed by this machine", both(&first));
    let (before, image) = (stamps()?, crate::image::stamp()?);
    let ran = run(&["ao", "--yes", "efitools"])?;
    is(report, "an operation that leaves the package as it is writes nothing there and says nothing of it (0)", ends(&ran, 0, "recorded in /etc").and_then(|()| {
        let now = stamps()?;
        if now == before && !ran.said.contains("boot loader") { Ok(()) } else { Err(format!("{before}\nnow:\n{now}\n{}", ran.told())) }
    }));
    let after = crate::image::stamp()?;
    report.check("nor does the first operation after the installation make another boot image (F90)", after == image && !ran.said.contains("boot image"), &format!("{image}\nnow:\n{after}\n{}", ran.told()));
    // The loader gives the firmware the keys it finds here.
    sh(&format!("umask 077; cd {}; t=$(mktemp -d /run/t-keys.XXXXXX); keys=/boot/efi/loader/keys/auto; mkdir -p $keys
by() {{ sign-efi-sig-list -k $1.key -c $1.crt $2 $t/$2.esl $keys/$2.auth; }}
for r in PK KEK db; do cert-to-efi-sig-list -g \"$(cat /proc/sys/kernel/random/uuid)\" $r.crt $t/$r.esl; done
by PK PK; by PK KEK; by KEK db
rm -r $t; echo 'secure-boot-enroll force' >> /boot/efi/loader/loader.conf; sync", secrets()?.display()))?;
    report.check("the keys of this machine are ready for the firmware", true, "");
    Ok(())
}

pub fn refused(m: &Machine, report: &mut Report) -> Result<(), String> {
    let first = std::fs::read_to_string(FIRST).map_err(|e| format!("{FIRST}: {e}"))?;
    is(report, "Secure Boot is on, and the firmware starts the loader of the installer from the fallback path", started(&first, FALLBACK));
    rename(HOOK)?;
    // The branch of Alpine before this one has another version.
    sh("f=/etc/apk/repositories; n=$(sed -n 's|.*/v3\\.\\([0-9]*\\)/main$|\\1|p' $f | head -n 1); sed \"s|/v3\\.$n/|/v3.$((n - 1))/|\" $f > /run/t-older; cat /run/t-older >> $f; apk update -q")?;
    let other = other_version("systemd-boot")?;
    world("systemd-boot", &format!("={other}"))?;

    let before = stamps()?;
    let untouched = || if stamps()? == before { Ok(()) } else { Err(format!("the copies are not what they were:\n{before}\nnow:\n{}", stamps()?)) };
    let room = fill()?;
    let ran = run(&["rang", "apply"])?;
    is(report, "another version of the package, and no room on the ESP: done and recorded, said with what to do, and the copies are as they were (5)", ends(&ran, 5, "has no room for it").and_then(|()| ends(&ran, 5, "rang apply renews it")).and_then(|()| untouched()));
    let package = version(SOURCE);
    report.check(&format!("the package is another one now: {package}, was {first}"), package != first && package != "none", "");
    drop(room);

    rename(CHECKED)?;
    let ran = run(&["rang", "apply"])?;
    is(report, "the ESP was not checked at this boot: the same, and the way out is to start again (5)", ends(&ran, 5, "Start the machine again, which checks it; then rang apply renews it").and_then(|()| untouched()));
    rename([CHECKED[1], CHECKED[0]])?;

    sh("umount /boot/efi; mount -t tmpfs tmpfs /boot/efi")?;
    let ran = run(&["rang", "apply"])?;
    let there = sh("ls -A /boot/efi/EFI 2>/dev/null || true")?;
    sh("umount /boot/efi; mount /boot/efi")?;
    is(report, "something else is mounted in its place: nothing is written there (5)", ends(&ran, 5, "is not mounted at /boot/efi").and_then(|()| if there.is_empty() { untouched() } else { Err(there) }));

    is(report, "rang apply, with nothing else to do: the new loader is whole beside the first copy, which is the old one still, and the power goes", hold(m, &beside(FALLBACK)).and_then(|()| {
        is_signed(&beside(FALLBACK))?;
        let now = (version(beside(FALLBACK)), copies()?);
        if now == (package.clone(), [first.clone(), first.clone()]) { Ok(()) } else { Err(format!("{now:?}")) }
    }));
    Ok(())
}

pub fn goes_on(m: &Machine, report: &mut Report) -> Result<(), String> {
    let first = std::fs::read_to_string(FIRST).map_err(|e| format!("{FIRST}: {e}"))?;
    let package = version(SOURCE);
    is(report, "after that the machine starts, with the loader it had", started(&first, FALLBACK));
    is(report, "rang apply goes on: the first copy is the new loader, the other one the old one still, and the power goes", hold(m, &beside(MAIN)).and_then(|()| {
        is_signed(&beside(MAIN))?;
        let now = (copies()?, beside(FALLBACK).exists());
        if now == ([package.clone(), first.clone()], false) { Ok(()) } else { Err(format!("{now:?}")) }
    }));
    Ok(())
}

pub fn ends_it(report: &mut Report) -> Result<(), String> {
    let package = version(SOURCE);
    is(report, "after that the machine starts, with the new loader, from the fallback path", started(&package, FALLBACK));
    let ran = run(&["ao", "--yes", "tree"])?;
    is(report, "the next operation, of ao, completes it and says so: both copies are the package's, and nothing is left beside them (0)", ends(&ran, 0, RENEWED).and_then(|()| both(&package)));
    root(&["efibootmgr", "--create", "--disk", "/dev/vda", "--part", "1", "--label", "test", "--loader", "\\EFI\\systemd\\systemd-bootx64.efi"])?;
    sh("sync")?;
    Ok(())
}

pub fn follows(report: &mut Report) -> Result<(), String> {
    let first = std::fs::read_to_string(FIRST).map_err(|e| format!("{FIRST}: {e}"))?;
    let older = version(SOURCE);
    is(report, "the machine starts from the other path too, with the new loader", started(&older, MAIN));
    let generation = head()?;
    let pinned = sh(&format!("sed -n 's/^systemd-boot//p' {WORLD}"))?.trim().to_string();
    world("systemd-boot", "")?;
    let ran = run(&["rang", "update", "apply", "--yes"])?;
    is(report, "rang update apply: both copies are those of the package it brought (0)", ends(&ran, 0, RENEWED).and_then(|()| both(&first)));
    let ran = run(&["rang", "rollback", &generation])?;
    is(report, "rang rollback to the other version: both copies go back with the package (0)", ends(&ran, 0, RENEWED).and_then(|()| both(&older)));
    rename([HOOK[1], HOOK[0]])?;
    world("systemd-boot", "")?;
    let ran = run(&["apk", "upgrade"])?;
    is(report, "an apk upgrade by hand: the hook of apk does it (0)", ends(&ran, 0, RENEWED).and_then(|()| both(&first)));
    let before = stamps()?;
    let ran = run(&["rang", "apply"])?;
    is(report, "and then rang apply has nothing to do about it", ends(&ran, 0, "").and_then(|()| if stamps()? == before && !ran.said.contains("boot loader") { Ok(()) } else { Err(ran.told()) }));

    std::fs::remove_file(MAIN).map_err(|e| format!("{MAIN}: {e}"))?;
    is(report, "ao --json, and the hook of apk renews the loader in it: one document, the words of the hook are not in it (0)", one_document(&["ao", "--yes", "--json", "jq"]).and_then(|()| both(&first)));
    world("systemd-boot", &pinned)?;
    is(report, "rang apply --json: the same (0)", one_document(&["rang", "apply", "--json"]).and_then(|()| both(&older)));
    world("systemd-boot", "")?;
    is(report, "rang update apply --json: the same (0)", one_document(&["rang", "update", "apply", "--yes", "--json"]).and_then(|()| both(&first)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_from_the_mark() {
        assert_eq!(mark(b"\xff\0#### LoaderInfo: systemd-boot 262.2-0 ####\0\xfe").as_deref(), Some("systemd-boot 262.2-0"));
        for none in [&b""[..], b"#### LoaderInfo: systemd-boot", b"systemd-boot 262.2-0 ####"] {
            assert_eq!(mark(none), None);
        }
    }

    #[test]
    fn an_end_is_the_status_and_the_words() {
        let ran = |code| Ended { code, said: "one two".into() };
        assert!(ends(&ran(Some(5)), 5, "two").is_ok());
        for bad in [ends(&ran(Some(0)), 5, "two"), ends(&ran(None), 5, "two"), ends(&ran(Some(5)), 5, "three")] {
            assert!(bad.is_err());
        }
    }
}
