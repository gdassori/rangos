//! The two copies of the boot loader on the ESP follow the package systemd-boot (F147, D02.2).
//!
//! The installer signs the package's loader with the db key of this machine and puts it at the
//! two paths a firmware starts. Nothing else ties them to the package, so each package operation
//! that was done looks here at its end, and so does a hook of apk (`ao-priv boot-loader`), for an `apk` by hand.
//!
//! A copy is right when it is the package's file but for the signature, byte for byte, and
//! `sbverify` finds it signed by this machine. Both are asked of the files themselves: a signature
//! is never twice the same, and a record of what was done could be wrong, or not be there.
//!
//! A FAT has no journal: a rename that is cut off can cost the file it replaces. So one path is
//! replaced after the other, with all of the first on the disk before the second is touched, and
//! a copy that would not start goes first: the other may be all there is.
use super::{boot, on_disk, product_id, Command, Duration, Io, Lock, LockError, MetadataExt, Path, PathBuf, Stdio};

const SOURCE: &str = "/usr/lib/systemd/boot/efi/systemd-bootx64.efi";
const ESP: &str = "/boot/efi";
/// The path every firmware tries, and that of this system's boot entry.
const COPIES: [&str; 2] = ["/boot/efi/EFI/BOOT/BOOTX64.EFI", "/boot/efi/EFI/systemd/systemd-bootx64.efi"];
const SIGNED: &str = "/run/boot-loader.efi";
/// The lock of `boot-image`, and how long that program waits for it.
const LOCK: &str = "/run/boot-image.lock";
const LOCK_WAIT: Duration = Duration::from_secs(300);
/// What has to be free on the ESP besides the new copy: its directories may grow.
const ROOM: u64 = 64 * 1024;

/// The number in the four bytes at `at`.
fn num(file: &[u8], at: usize) -> Option<usize> {
    file.get(at..at.checked_add(4)?).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// An EFI program without what a signature adds or changes: the table of signatures at its end,
/// the entry that points there and the checksum. `None` if it is not one, if a part of it is
/// missing (a power cut can do that to the package's file too), or if it has more after the table.
fn unsigned(mut file: Vec<u8>) -> Option<Vec<u8>> {
    let optional = num(&file, 0x3c)?.checked_add(24)?;
    let (checksum, entry) = (optional + 64, optional + 144);
    // PE32+, with an entry for the signatures among its directories.
    if !file.starts_with(b"MZ") || file.get(optional - 24..optional - 20)? != b"PE\0\0" || file.get(optional..optional + 2)? != [0x0b, 2] || num(&file, optional + 108)? < 5 {
        return None;
    }
    let (table, len) = (num(&file, entry)?, num(&file, entry + 4)?);
    if (table, len) != (0, 0) {
        if table < entry + 8 || table.checked_add(len)? != file.len() {
            return None;
        }
        file.truncate(table);
    }
    // Every section is there, by the headers that say where its bytes are.
    let (sections, headers) = (num(&file, optional - 18)? & 0xffff, optional + (num(&file, optional - 4)? & 0xffff));
    if !(0..sections).all(|i| num(&file, headers + 40 * i + 16).zip(num(&file, headers + 40 * i + 20)).is_some_and(|(len, at)| at + len <= file.len())) {
        return None;
    }
    file[checksum..checksum + 4].fill(0);
    file[entry..entry + 8].fill(0);
    // The table begins at a multiple of eight.
    file.resize(file.len().next_multiple_of(8), 0);
    Some(file)
}

/// What is done by other programs.
trait Tools {
    fn sign(&self, from: &Path, to: &Path) -> Result<(), String>;
    /// Whether it is whole and signed by this machine.
    fn is_signed(&self, file: &Path) -> bool;
    /// All that was written to the ESP is on the disk.
    fn sync(&self) -> Result<(), String>;
    /// The bytes that are free on the ESP.
    fn free(&self) -> Result<u64, String>;
}

struct System;

/// Runs it; what it printed, or why it failed.
fn run(program: &str, args: &[&Path]) -> Result<String, String> {
    let o = Command::new(program).args(args).env("LC_ALL", "C").stdin(Stdio::null()).output().map_err(|e| format!("cannot run {program}: {e}"))?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).split_whitespace().collect::<Vec<_>>().join(" ");
    if o.status.success() { Ok(text(&o.stdout)) } else { Err(format!("{program} failed ({})", text(&o.stderr))) }
}

fn secret(name: &str) -> PathBuf {
    Path::new("/etc").join(product_id()).join("secrets").join(name)
}

impl Tools for System {
    fn sign(&self, from: &Path, to: &Path) -> Result<(), String> {
        run("sbsign", &["--key".as_ref(), &secret("db.key"), "--cert".as_ref(), &secret("db.crt"), "--output".as_ref(), to, from]).map(drop)
    }
    fn is_signed(&self, file: &Path) -> bool {
        run("sbverify", &["--cert".as_ref(), &secret("db.crt"), file]).is_ok()
    }
    fn sync(&self) -> Result<(), String> {
        run("sync", &["-f".as_ref(), ESP.as_ref()]).map(drop)
    }
    fn free(&self) -> Result<u64, String> {
        let said = run("stat", &["-f".as_ref(), "-c".as_ref(), "%a %S".as_ref(), ESP.as_ref()])?;
        let number = |n: Option<&str>| n.and_then(|n| n.parse::<u64>().ok());
        let mut words = said.split(' ');
        number(words.next()).zip(number(words.next())).and_then(|(blocks, size)| blocks.checked_mul(size)).ok_or(format!("the free space of {ESP} is not known ({said})"))
    }
}

fn beside(copy: &Path) -> PathBuf {
    let mut name = copy.as_os_str().to_owned();
    name.push(".new");
    name.into()
}

fn read(file: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))
}

struct Loader<'a> {
    tools: &'a dyn Tools,
    /// The package's file, without what a signature changes.
    wanted: Vec<u8>,
    copies: [PathBuf; 2],
}

impl Loader<'_> {
    fn is_right(&self, copy: &Path) -> bool {
        read(copy).ok().and_then(unsigned).is_some_and(|c| c == self.wanted) && self.tools.is_signed(copy)
    }

    fn is_current(&self) -> bool {
        self.copies.iter().all(|c| self.is_right(c))
    }

    /// A stopped run left something.
    fn has_litter(&self) -> bool {
        self.copies.iter().any(|c| beside(c).exists())
    }

    /// Whether a copy was replaced; what a stopped run left is removed in any case.
    fn renew(&self) -> Result<bool, String> {
        for new in self.copies.iter().map(|c| beside(c)).filter(|n| n.exists()) {
            std::fs::remove_file(&new).map_err(|e| format!("cannot remove {}: {e}", new.display()))?;
        }
        let mut stale: Vec<&PathBuf> = self.copies.iter().filter(|c| !self.is_right(c)).collect();
        if stale.is_empty() {
            return self.tools.sync().map(|()| false);
        }
        stale.sort_by_key(|c| self.tools.is_signed(c));
        let signed = on_disk(SIGNED);
        let made = self.tools.sign(&on_disk(SOURCE), &signed).and_then(|()| read(&signed));
        let _ = std::fs::remove_file(&signed);
        let made = made?;
        for copy in stale {
            let new = beside(copy);
            self.replace(copy, &new, &made).inspect_err(|_| {
                let _ = std::fs::remove_file(&new);
            })?;
        }
        Ok(true)
    }

    fn replace(&self, copy: &Path, new: &Path, made: &[u8]) -> Result<(), String> {
        let failed = |what: &str, e: std::io::Error| format!("cannot {what} {}: {e}", new.display());
        let (need, free) = (made.len() as u64 + ROOM, self.tools.free()?);
        if free < need {
            return Err(format!("{ESP} has no room for it: it needs {} KiB, {} KiB are free", need / 1024, free / 1024));
        }
        copy.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(new, made)).map_err(|e| failed("write", e))?;
        self.tools.sync()?;
        if !self.is_right(new) {
            return Err(format!("{} is not the loader of the package, signed with the key of this machine", new.display()));
        }
        std::fs::rename(new, copy).map_err(|e| failed("rename", e))?;
        self.tools.sync()?;
        if self.is_right(copy) { Ok(()) } else { Err(format!("{} is not what was written there", copy.display())) }
    }
}

/// What is mounted at the ESP's place is the partition that `/etc/fstab` names, which is the one
/// that was checked at boot.
pub(super) fn is_ours() -> Result<(), String> {
    let table = std::fs::read_to_string("/etc/fstab").map_err(|e| format!("cannot read /etc/fstab: {e}"))?;
    let lines = table.lines().map(|l| l.split_whitespace().collect::<Vec<_>>());
    let named = lines.filter(|w| w.len() > 1 && !w[0].starts_with('#') && w[1] == ESP).next_back().ok_or(format!("/etc/fstab does not name {ESP}"))?[0].to_string();
    let device = if named.contains('=') { run("findfs", &[named.as_ref()])? } else { named };
    let number = |path: &str, of: fn(&std::fs::Metadata) -> u64| std::fs::metadata(path).map(|m| of(&m)).map_err(|e| format!("{path}: {e}"));
    if number(&device, MetadataExt::rdev)? == number(ESP, MetadataExt::dev)? { Ok(()) } else { Err(format!("the partition of this machine ({device}) is not mounted at {ESP}")) }
}

fn way_out(why: String) -> String {
    format!("{why}. When that is put right, rang apply renews it")
}

/// Renews what is stale. Whether something was, or why it stays so, and what to do.
fn follow(who: &str, io: &mut Io) -> Result<bool, String> {
    // Where no boot image is made, and without the package, there is nothing to follow.
    if !on_disk(boot::PROGRAM).exists() || !on_disk(SOURCE).exists() {
        return Ok(false);
    }
    let wanted = read(&on_disk(SOURCE)).and_then(|f| unsigned(f).ok_or(format!("{SOURCE} is not an EFI program"))).map_err(way_out)?;
    let loader = Loader { tools: &System, wanted, copies: COPIES.map(on_disk) };
    let current = loader.is_current();
    if current && !loader.has_litter() {
        return Ok(false);
    }
    // What is left beside two good copies is no stale loader: the next operation tries again.
    write(&loader, who, io).or_else(|why| if current { Ok(false) } else { Err(why) })
}

/// With the lock and the guards of the boot image.
fn write(loader: &Loader, who: &str, io: &mut Io) -> Result<bool, String> {
    let _lock = Lock::take(&on_disk(LOCK), LOCK_WAIT, &mut || io.fail(&format!("{who}: the boot image is being made: waiting for that"))).map_err(|e| {
        way_out(match e {
            LockError::Busy => format!("The lock {LOCK} could not be taken in {} seconds: another run holds it", LOCK_WAIT.as_secs()),
            LockError::Failed(e) => format!("The lock {LOCK} could not be taken: {e}"),
        })
    })?;
    if let Some(why) = boot::barred("rang apply renews it") {
        return Err(why);
    }
    is_ours().and_then(|()| loader.renew()).map_err(way_out)
}

/// At the end of an operation of `who`. True when this machine may still start a loader that is
/// not the package's: `EXIT_BOOT_IMAGE` is the exit status then. The next operation tries again.
pub(super) fn renew(who: &str, io: &mut Io) -> bool {
    match follow(who, io) {
        Ok(false) => {}
        Ok(true) => io.say(&format!("{who}: the boot loader was renewed: both copies on {ESP} are the one of the installed package, signed with the key of this machine")),
        Err(why) => {
            io.fail(&format!("{who}: the boot loader on {ESP} is not the one of the installed package systemd-boot: this machine may still start the one it had. It could not be renewed: {why}"));
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    /// An EFI program as `unsigned` reads it, with `content` after its headers.
    fn program(content: &str) -> Vec<u8> {
        let mut f = vec![0u8; 0x200];
        f[..2].copy_from_slice(b"MZ");
        f[0x3c] = 0x80;
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        f[0x98..0x9a].copy_from_slice(&[0x0b, 2]);
        f[0x98 + 108] = 16;
        // One section, which is the content.
        f[0x86] = 1;
        f[0x94] = 0xf0;
        f[0x188 + 16] = content.len() as u8;
        f[0x188 + 20..0x188 + 24].copy_from_slice(&0x200u32.to_le_bytes());
        f.extend_from_slice(content.as_bytes());
        f
    }

    /// What sbsign does to it. Every signature is another one; who made it is in it.
    fn signed(mut f: Vec<u8>, by: &str) -> Vec<u8> {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        f.resize(f.len().next_multiple_of(8), 0);
        let table = format!("{by} {:8}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        let at = f.len() as u32;
        f[0x98 + 64] = 7;
        f[0x98 + 144..0x98 + 148].copy_from_slice(&at.to_le_bytes());
        f[0x98 + 148..0x98 + 152].copy_from_slice(&(table.len() as u32).to_le_bytes());
        f.extend_from_slice(table.as_bytes());
        f
    }

    /// Stands in for the programs. The call number `stop` ends the run there: as a power cut, which
    /// cleans nothing up, or as a failure.
    struct Fake {
        calls: Cell<usize>,
        stop: usize,
        cut: bool,
        free: u64,
        signer: &'static str,
        /// The copies as they were at the last `sync`: what was changed since can be lost.
        on_disk: RefCell<[Option<Vec<u8>>; 2]>,
        /// The first call at which no copy was whole and signed, and on the disk if the power goes.
        none_left: Cell<Option<usize>>,
    }

    impl Fake {
        fn new(stop: usize, cut: bool) -> Fake {
            Fake { calls: Cell::new(0), stop, cut, free: 1 << 30, signer: "ours", on_disk: RefCell::new(both()), none_left: Cell::new(None) }
        }
        fn call(&self) -> Result<(), String> {
            self.calls.set(self.calls.get() + 1);
            if !COPIES.iter().zip(both()).zip(self.on_disk.borrow().iter()).any(|((c, now), disk)| ours(&on_disk(c)) && (now == *disk || !self.cut)) && self.none_left.get().is_none() {
                self.none_left.set(Some(self.calls.get()));
            }
            match self.calls.get() == self.stop {
                true if self.cut => std::panic::resume_unwind(Box::new("cut")),
                true => Err("it failed".to_string()),
                false => Ok(()),
            }
        }
    }

    fn is_done(fake: &Fake) -> bool {
        loader(fake).is_current() && !loader(fake).has_litter()
    }

    fn both() -> [Option<Vec<u8>>; 2] {
        COPIES.map(|c| std::fs::read(on_disk(c)).ok())
    }

    fn ours(f: &Path) -> bool {
        std::fs::read(f).is_ok_and(|f| unsigned(f.clone()).is_some() && f.windows(5).any(|w| w == b"ours "))
    }

    impl Tools for Fake {
        fn sign(&self, from: &Path, to: &Path) -> Result<(), String> {
            self.call()?;
            std::fs::write(to, signed(std::fs::read(from).unwrap(), self.signer)).map_err(|e| e.to_string())
        }
        fn is_signed(&self, file: &Path) -> bool {
            self.call().is_ok() && ours(file)
        }
        fn sync(&self) -> Result<(), String> {
            self.call()?;
            *self.on_disk.borrow_mut() = both();
            Ok(())
        }
        fn free(&self) -> Result<u64, String> {
            self.call().map(|()| self.free)
        }
    }

    struct Root(PathBuf);

    impl Root {
        /// A machine whose package has the loader "new", and these two copies.
        fn new(name: &str, copies: [Option<Vec<u8>>; 2]) -> Root {
            let root = std::env::temp_dir().join(format!("rang-loader-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
            put(SOURCE, &program("new"));
            put(SIGNED, b"of a run that was stopped");
            for (path, copy) in COPIES.iter().zip(copies) {
                if let Some(copy) = copy {
                    put(path, &copy);
                }
            }
            Root(root)
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = None);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn put(path: &str, bytes: &[u8]) {
        std::fs::create_dir_all(on_disk(path).parent().unwrap()).unwrap();
        std::fs::write(on_disk(path), bytes).unwrap();
    }

    fn loader(tools: &dyn Tools) -> Loader<'_> {
        Loader { tools, wanted: unsigned(program("new")).unwrap(), copies: COPIES.map(on_disk) }
    }

    fn old() -> Option<Vec<u8>> {
        Some(signed(program("old one"), "ours"))
    }

    fn litter() -> Vec<String> {
        COPIES.iter().map(|c| beside(&on_disk(c))).chain([on_disk(SIGNED)]).filter(|p| p.exists()).map(|p| p.display().to_string()).collect()
    }

    #[test]
    fn a_signature_is_all_that_may_differ() {
        for content in ["", "1234567", "12345678", "123456789"] {
            let plain = unsigned(program(content)).unwrap();
            assert_eq!(unsigned(signed(program(content), "ours")).unwrap(), plain);
            assert_ne!(unsigned(signed(program(&format!("{content}x")), "ours")).unwrap(), plain);
            let mut more = signed(program(content), "ours");
            more.push(0);
            assert_eq!(unsigned(more), None, "something after the table");
        }
        let good = signed(program("new"), "ours");
        for good in [&good, &program("new")] {
            for cut in 0..good.len() {
                assert_eq!(unsigned(good[..cut].to_vec()), None, "cut at {cut}");
            }
        }
        assert_eq!(unsigned(vec![0xff; 5000]), None);
        for field in [0x3c, 0x98 + 144, 0x98 + 148] {
            let mut far = good.clone();
            far[field..field + 4].copy_from_slice(&[0xff; 4]);
            assert_eq!(unsigned(far), None, "a number at {field} that is too large");
        }
    }

    #[test]
    fn what_is_stale_is_renewed_and_nothing_else_is_written() {
        let (new, other) = (Some(signed(program("new"), "ours")), Some(signed(program("new"), "another")));
        let states = [[old(), old()], [None, None], [new.clone(), old()], [old(), new.clone()], [Some(Vec::new()), old()], [other.clone(), other], [Some(program("new")), new.clone()], [new.clone(), new.clone()]];
        for (i, state) in states.into_iter().enumerate() {
            let _root = Root::new("state", state.clone());
            let fake = Fake::new(0, false);
            assert_eq!(is_done(&fake), i == 7, "state {i}");
            assert_eq!(loader(&fake).renew(), Ok(i != 7), "state {i}");
            assert!(is_done(&fake), "state {i}");
            for (path, was) in COPIES.iter().zip(state).filter(|(_, was)| *was == new) {
                assert_eq!(std::fs::read(on_disk(path)).ok(), was, "state {i}: a copy that was right is left alone");
            }
        }
    }

    #[test]
    fn a_stop_at_any_step_leaves_a_loader_and_the_next_run_completes_it() {
        let states = [[old(), old()], [old(), Some(b"half".to_vec())], [Some(b"half".to_vec()), old()], [None, old()], [old(), None]];
        for (i, state) in states.into_iter().enumerate() {
            for cut in [true, false] {
                let mut stop = 1;
                loop {
                    let _root = Root::new("stop", state.clone());
                    let fake = Fake::new(stop, cut);
                    let ended = catch_unwind(AssertUnwindSafe(|| loader(&fake).renew()));
                    let at = format!("state {i}, stop {stop}, cut {cut}");
                    assert_eq!(fake.none_left.get(), None, "{at}: no copy would start");
                    assert!(COPIES.iter().any(|c| ours(&on_disk(c))), "{at}");
                    if fake.calls.get() < stop {
                        assert!(stop > 10, "{at}: there are more steps than that");
                        assert!(both() == *fake.on_disk.borrow(), "{at}: the end is not on the disk");
                        break;
                    }
                    if matches!(ended, Ok(Err(_))) {
                        assert!(litter().iter().all(|l| l.ends_with("boot-loader.efi")), "{at}: {:?}", litter());
                    }
                    let fake = Fake::new(0, false);
                    if !is_done(&fake) {
                        loader(&fake).renew().unwrap();
                    }
                    assert!(is_done(&fake), "{at}");
                    stop += 1;
                }
            }
        }
    }

    #[test]
    fn a_half_written_file_beside_a_good_copy_is_work_to_do() {
        let good = Some(signed(program("new"), "ours"));
        let _root = Root::new("litter", [good.clone(), good]);
        put("/boot/efi/EFI/BOOT/BOOTX64.EFI.new", b"half");
        let fake = Fake::new(0, false);
        assert!(!is_done(&fake));
        assert_eq!(loader(&fake).renew(), Ok(false), "no copy was replaced");
        assert!(is_done(&fake));
    }

    #[test]
    fn what_is_not_signed_by_this_machine_takes_no_place() {
        let _root = Root::new("signer", [old(), old()]);
        let before = both();
        let why = loader(&Fake { signer: "another", ..Fake::new(0, false) }).renew().unwrap_err();
        assert!(why.contains("BOOTX64.EFI.new is not the loader of the package"), "{why}");
        assert!(both() == before && litter().is_empty());
    }

    #[test]
    fn without_room_nothing_is_written() {
        let _root = Root::new("room", [old(), old()]);
        let before = both();
        let fake = Fake { free: ROOM, ..Fake::new(0, false) };
        let why = loader(&fake).renew().unwrap_err();
        assert!(why.contains("has no room") && why.contains("64 KiB are free"), "{why}");
        assert!(both() == before);
        assert!(litter().is_empty());
    }

    #[test]
    fn a_partition_that_is_not_in_order_is_not_written_to_and_that_is_said() {
        let _root = Root::new("gate", [old(), old()]);
        let before = both();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        // No boot image is made here: nothing to follow.
        assert!(!renew("who", &mut Io { out: &mut out, err: &mut err, json: false }));
        assert!(out.is_empty() && err.is_empty());
        put(boot::PROGRAM, b"");
        for (notice, words) in [(None, "was not checked at this boot"), (Some("It is damaged.\nmore"), "now: It is damaged. What to do is in")] {
            if let Some(notice) = notice {
                put("/run/os/esp.notice", notice.as_bytes());
            }
            err.clear();
            assert!(renew("who", &mut Io { out: &mut out, err: &mut err, json: false }));
            let said = String::from_utf8_lossy(&err);
            assert!(said.starts_with("who: the boot loader on /boot/efi is not the one") && said.contains(words) && said.ends_with("rang apply renews it\n"), "{said}");
            put("/run/esp.checked", b"");
        }
        assert!(both() == before);
        put(SOURCE, b"not a program");
        err.clear();
        assert!(renew("who", &mut Io { out: &mut out, err: &mut err, json: false }));
        assert!(String::from_utf8_lossy(&err).contains("is not an EFI program"));
    }
}
