//! Whether the boot image is the one of the installed kernel (T05.12, finding F90 (b)), and made
//! of what is installed now (F90 (a), `inputs`).
//!
//! `/usr/libexec/os/boot-image` (T02.18) makes it, started by a hook of apk when the kernel
//! changes. When that fails apk still ends with status 0: its message is the only sign that
//! the machine goes on starting the kernel it had. So the package operations look
//! themselves: the image records the version of its kernel (the section `.uname`), the
//! kernel package says which one is installed. What else changes in an image makes it old without
//! any hook: each operation that was done makes it again at its end (`follow`), and a hook of apk
//! (`ao-priv boot-image`) for an `apk` by hand.
use super::{inputs, lock_path, on_disk, Command, Io, Path, Stdio};
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;

/// The exit status of an operation that is done and recorded, while the boot image is not
/// the one of the kernel it installed, or the boot loader not that of its package (`loader`).
pub const EXIT_BOOT_IMAGE: u8 = 5;

pub(super) const PROGRAM: &str = "/usr/libexec/os/boot-image";
const RELEASE: &str = "/usr/share/kernel/lts/kernel.release";
const IMAGE: &str = "/boot/efi/Alpine/linux-lts.efi";
/// There since a run of the program failed, until one has made the image.
const OWED: &str = "/var/lib/boot-image/owed";
/// What the check of the partition at boot leaves (F93, `templates/esp-check`): the first when
/// it is in order, the second, for people, when it is not. Without the first or with the
/// second the program writes nothing there, and ends with status 3.
const CHECKED: &str = "/run/esp.checked";
const NOTICE: &str = "/run/os/esp.notice";

/// The version of the installed kernel. `None` where no boot image is made: the live
/// medium, a container, a system without that kernel.
pub(super) fn kernel() -> Option<String> {
    if !on_disk(PROGRAM).exists() {
        return None;
    }
    let release = std::fs::read_to_string(on_disk(RELEASE)).ok()?;
    Some(release.trim().to_string()).filter(|r| !r.is_empty())
}

/// The text in the section `name` of an EFI image: `.uname` is the version of its kernel. Only the
/// headers and that section are read. `None` when it is not such an image.
fn section(image: &mut (impl Read + Seek), name: &[u8; 8]) -> Option<String> {
    let mut head = Vec::new();
    image.by_ref().take(64 * 1024).read_to_end(&mut head).ok()?;
    let num = |at: usize, len: usize| -> Option<usize> { head.get(at..at.checked_add(len)?).map(|b| b.iter().rev().fold(0, |n, b| n << 8 | *b as usize)) };
    let pe = num(0x3c, 4)?;
    if head.get(..2)? != b"MZ" || head.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let (sections, optional) = (num(pe + 6, 2)?, num(pe + 20, 2)?);
    let at = (0..sections).map(|i| pe + 24 + optional + 40 * i).find(|at| head.get(*at..at + 8) == Some(name))?;
    let len = num(at + 8, 4)?.min(num(at + 16, 4)?);
    image.seek(SeekFrom::Start(num(at + 20, 4)? as u64)).ok()?;
    let mut text = Vec::new();
    image.take(len.min(64 * 1024) as u64).read_to_end(&mut text).ok()?;
    let text = String::from_utf8(text).ok()?;
    Some(text.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()).filter(|t| !t.is_empty())
}

fn of_image(name: &[u8; 8]) -> Option<String> {
    section(&mut std::fs::File::open(on_disk(IMAGE)).ok()?, name)
}

/// Whether the image is made of what is installed now. One that says nothing, of a machine that was
/// installed before images said it, is not.
pub(super) fn is_current() -> bool {
    let said = of_image(b".osrel\0\0");
    let inputs = said.as_deref().and_then(|s| s.lines().find_map(|l| l.strip_prefix("BOOT_IMAGE_INPUTS="))).map(|v| v.trim_matches('"'));
    kernel().is_none() || inputs::are(inputs)
}

/// The installed kernel, when an image has to be made: the one there is of another kernel,
/// or the last run of the program failed.
pub(super) fn owed() -> Option<String> {
    stale().or_else(|| kernel().filter(|_| on_disk(OWED).exists()))
}

/// The mark of a run that failed, as it is now: each such run writes it anew, also where one is.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    ino: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

fn mark() -> Option<Mark> {
    let m = std::fs::metadata(on_disk(OWED)).ok()?;
    Some(Mark { ino: m.ino(), modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()) })
}

/// What there was when an operation began, for `look` at its end.
pub(super) struct Before {
    pub(super) kernel: Option<String>,
    mark: Option<Mark>,
}

pub(super) fn before() -> Before {
    Before { kernel: kernel(), mark: mark() }
}

/// Why nothing may be written to the ESP, if that is so, and when `then`, what is missing, can be.
fn barred_by(notice: Option<&str>, checked: bool, then: &str) -> Option<String> {
    let first = notice.and_then(|n| n.lines().next()).map(str::trim).filter(|l| !l.is_empty());
    match (first, notice.is_some() || !checked) {
        (Some(line), _) => Some(format!("Nothing is written to /boot/efi now: {line} What to do is in {NOTICE}. When the partition is in order again, {then}")),
        (None, true) => Some(format!("Nothing is written to /boot/efi now: it was not checked at this boot. Start the machine again, which checks it; then {then}")),
        (None, false) => None,
    }
}

pub(super) fn barred(then: &str) -> Option<String> {
    // A notice that cannot be read is one.
    let notice = on_disk(NOTICE).exists().then(|| std::fs::read(on_disk(NOTICE)).unwrap_or_default());
    barred_by(notice.map(|n| String::from_utf8_lossy(&n).into_owned()).as_deref(), on_disk(CHECKED).exists(), then)
}

/// What failed when the ESP may be written to, as far as this program knows.
const WAY_OUT: &str = "What failed is in the lines of boot-image; when that is put right, rang apply makes the image again";

/// The installed kernel, when the boot image is not of it, or there is none.
pub(super) fn stale() -> Option<String> {
    let kernel = kernel()?;
    let image = of_image(b".uname\0\0");
    (image.as_deref() != Some(kernel.as_str())).then_some(kernel)
}

/// After a package operation of `who`, `before` being what there was when it began: says it
/// when an image has to be made, and why it was not. `failed`: this operation has tried and
/// could not. True then; when a hook or a script of a package has tried while it ran, and
/// could not, whatever the kernel; and when it was this operation that changed the kernel:
/// `EXIT_BOOT_IMAGE` is its exit status. An image that was owed before and that nothing has
/// tried to make since is said, and is not a failure of this operation.
pub(super) fn look(who: &str, before: &Before, failed: bool, io: &mut Io) -> bool {
    let stale = stale();
    let what = match &stale {
        Some(kernel) => format!("the boot image is not the one of the installed kernel, {kernel}: this machine still starts the kernel it had"),
        None if failed || owed().is_some() => "the last try to make the boot image failed: this machine starts with the one it had".to_string(),
        None => return false,
    };
    io.fail(&format!("{who}: {what}. {}", barred("rang apply makes the image").unwrap_or(WAY_OUT.to_string())));
    failed || mark().is_some_and(|m| before.mark.as_ref() != Some(&m)) || stale.is_some_and(|kernel| before.kernel.as_deref() != Some(kernel.as_str()))
}

/// Makes the image again. False when that failed; the program says why.
pub(super) fn make(io: &Io) -> bool {
    let mut c = Command::new(PROGRAM);
    c.stdin(Stdio::null());
    if io.json {
        c.stdout(Stdio::from(std::io::stderr()));
    }
    c.status().is_ok_and(|s| s.success())
}

/// What is to be done about the image at the end of an operation.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Nothing,
    /// It is not right, and that is only said.
    Say,
    Make,
}

/// `owed`: of another kernel, or the last try failed. `tried`: that was in this operation.
/// `barred`: nothing may be written there now. Then `rang apply`, which `insists`, lets the program
/// say so each time; any other operation does once, when it is what made the image old.
fn step(owed: bool, tried: bool, barred: bool, insists: bool, is_current: &dyn Fn() -> bool) -> Step {
    match owed {
        true if tried || barred && !insists => Step::Say,
        true => Step::Make,
        false if is_current() => Step::Nothing,
        false => Step::Make,
    }
}

/// At the end of an operation of `who` that was done: makes the image again when it is not the one
/// of what is installed, unless a hook has tried that in this operation and failed. Then `look`.
pub(super) fn follow(who: &str, before: &Before, insists: bool, io: &mut Io) -> bool {
    let (owed, mark) = (owed().is_some(), mark());
    match step(owed, mark.is_some() && mark != before.mark, barred("").is_some(), insists, &is_current) {
        Step::Nothing => return false,
        Step::Say => return look(who, before, false, io),
        Step::Make => {}
    }
    io.say(&format!("{who}: {}: making it now", if owed { "the boot image could not be made before" } else { "the boot image is not made of what is installed now" }));
    let made = make(io);
    if made && !is_current() {
        io.fail(&format!("{who}: the new boot image does not say that it is made of what is installed now: the next operation makes it again"));
        return true;
    }
    if made {
        io.say(&format!("{who}: the boot image was made again: restart the machine to start with it"));
    }
    look(who, before, !made, io)
}

/// For the hook of apk. An operation of ours that runs this apk looks itself, at its end, when its
/// files of `/etc` are there too. What the hook of the kernel could not make a moment ago is not tried again.
pub(super) fn follow_apk(io: &mut Io) -> bool {
    !is_within_ours() && follow("boot-image", &Before { kernel: kernel(), mark: None }, false, io)
}

/// One of the processes that this one comes from has the lock of our operations open.
fn is_within_ours() -> bool {
    let mut pid = std::os::unix::process::parent_id();
    while pid > 1 {
        let proc = Path::new("/proc").join(pid.to_string());
        if std::fs::read_dir(proc.join("fd")).into_iter().flatten().flatten().any(|f| std::fs::read_link(f.path()).is_ok_and(|to| to == lock_path())) {
            return true;
        }
        let status = std::fs::read_to_string(proc.join("status")).unwrap_or_default();
        pid = status.lines().find_map(|l| l.strip_prefix("PPid:")).and_then(|p| p.trim().parse().ok()).unwrap_or(0);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn an_image_is_made_when_it_is_old_and_was_not_just_tried() {
        // owed, tried in this operation, barred, insists, current
        for (given, want) in [
            ([false, false, false, false, true], Step::Nothing),
            ([false, false, true, false, true], Step::Nothing),
            ([false, false, false, false, false], Step::Make),
            ([false, false, true, false, false], Step::Make),
            ([true, false, false, false, true], Step::Make),
            ([true, true, false, false, true], Step::Say),
            ([true, true, false, true, false], Step::Say),
            ([true, false, true, false, false], Step::Say),
            ([true, false, true, true, false], Step::Make),
        ] {
            let [owed, tried, barred, insists, current] = given;
            assert_eq!(step(owed, tried, barred, insists, &|| current), want, "{given:?}");
        }
        step(true, false, false, false, &|| panic!("what is owed needs no look at what it is made of"));
    }

    fn image(sections: &[(&[u8; 8], &[u8])]) -> Vec<u8> {
        let mut f = vec![0u8; 0x400];
        f[..2].copy_from_slice(b"MZ");
        f[0x3c] = 0x80;
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        f[0x86] = sections.len() as u8;
        f[0x94] = 0x10; // the optional header's size
        for (i, (name, data)) in sections.iter().enumerate() {
            let at = 0x80 + 24 + 0x10 + 40 * i;
            let start = f.len() as u32;
            f[at..at + 8].copy_from_slice(*name);
            f[at + 8..at + 12].copy_from_slice(&(data.len() as u32).to_le_bytes());
            f[at + 16..at + 20].copy_from_slice(&512u32.to_le_bytes());
            f[at + 20..at + 24].copy_from_slice(&start.to_le_bytes());
            f.extend_from_slice(data);
            f.resize(start as usize + 512, 0);
        }
        f
    }

    #[test]
    fn an_image_that_is_owed_is_a_failure_of_the_operation_that_left_it_so() {
        let root = std::env::temp_dir().join(format!("rang-owed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = Some(root.clone()));
        let put = |path: &str, bytes: &[u8]| {
            std::fs::create_dir_all(on_disk(path).parent().unwrap()).unwrap();
            std::fs::write(on_disk(path), bytes).unwrap();
        };
        let after = |before: &Before, failed: bool| {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let status = look("who", before, failed, &mut Io { out: &mut out, err: &mut err, json: false });
            (status, !err.is_empty())
        };
        // What a run of boot-image that fails does: `: > $OWED`.
        let fails = || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            put(OWED, b"");
        };
        put(PROGRAM, b"");
        put(RELEASE, b"1-lts\n");
        put(IMAGE, &image(&[(b".uname\0\0", b"1-lts")]));
        let b = before();
        assert_eq!(after(&b, false), (false, false), "nothing is owed");
        fails();
        assert_eq!(after(&b, false), (true, true), "the same kernel, and a mark that is new");
        let b = before();
        assert_eq!(after(&b, false), (false, true), "a mark from before");
        assert_eq!(after(&b, true), (true, true));
        fails();
        assert_eq!(after(&b, false), (true, true), "one from before, and it was tried again");
        // Another kernel: by this operation, or already when it began.
        std::fs::remove_file(on_disk(OWED)).unwrap();
        let b = before();
        put(RELEASE, b"2-lts\n");
        assert_eq!(after(&b, false), (true, true));
        assert_eq!(after(&before(), false), (false, true));
        // Where no image is made none is owed.
        fails();
        std::fs::remove_file(on_disk(PROGRAM)).unwrap();
        assert_eq!(after(&b, false), (false, false));
        crate::pkg::TEST_ROOT.with(|r| *r.borrow_mut() = None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn it_says_why_there_is_no_new_image_and_what_to_do() {
        const THEN: &str = "rang apply makes the image";
        let damaged = "The partition this machine starts from (/boot/efi) is damaged.\nThe machine has started this time, and may not the next.\n";
        for checked in [false, true] {
            let said = barred_by(Some(damaged), checked, THEN).unwrap();
            assert!(said.contains("(/boot/efi) is damaged. What to do is in /run/os/esp.notice. ") && !said.contains("this time"), "{said}");
            assert!(barred_by(Some(""), checked, THEN).unwrap().contains("Start the machine again"));
        }
        let unchecked = barred_by(None, false, THEN).unwrap();
        assert!(unchecked.contains("not checked at this boot. Start the machine again") && unchecked.ends_with(THEN), "{unchecked}");
        assert!(barred_by(Some(damaged), false, THEN).unwrap().ends_with(THEN));
        assert_eq!(barred_by(None, true, THEN), None);
    }

    #[test]
    fn the_kernel_of_an_image_is_read_from_its_section() {
        fn kernel(image: &mut Cursor<impl AsRef<[u8]>>) -> Option<String> {
            section(image, b".uname\0\0")
        }
        let good = image(&[(b".osrel\0\0", b"ID=x"), (b".uname\0\0", b"7.3.11-0-lts\n")]);
        assert_eq!(kernel(&mut Cursor::new(&good)).as_deref(), Some("7.3.11-0-lts"));
        assert_eq!(kernel(&mut Cursor::new(image(&[(b".osrel\0\0", b"ID=x")]))), None);
        // cut off, empty, or another file
        assert_eq!(kernel(&mut Cursor::new(&good[..0x90])), None);
        assert_eq!(kernel(&mut Cursor::new(b"")), None);
        assert_eq!(kernel(&mut Cursor::new(vec![0xff; 5000])), None);
        let mut far = good.clone();
        far[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(kernel(&mut Cursor::new(far)), None);
    }
}
