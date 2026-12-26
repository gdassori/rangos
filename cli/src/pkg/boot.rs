//! Whether the boot image is the one of the installed kernel (T05.12, finding F90 (b)).
//!
//! `/usr/libexec/os/boot-image` (T02.18) makes it, started by a hook of apk when the kernel
//! changes. When that fails apk still ends with status 0: its message is the only sign that
//! the machine goes on starting the kernel it had. So the package operations look
//! themselves: the image records the version of its kernel (the section `.uname`), the
//! kernel package says which one is installed.
use super::{Command, Io, Path, Stdio};
use std::io::{Read, Seek, SeekFrom};

/// The exit status of an operation that is done and recorded, while the boot image is not
/// the one of the kernel it installed.
pub const EXIT_BOOT_IMAGE: u8 = 5;

const PROGRAM: &str = "/usr/libexec/os/boot-image";
const RELEASE: &str = "/usr/share/kernel/lts/kernel.release";
const IMAGE: &str = "/boot/efi/Alpine/linux-lts.efi";

/// The version of the installed kernel. `None` where no boot image is made: the live
/// medium, a container, a system without that kernel.
pub(super) fn kernel() -> Option<String> {
    if !Path::new(PROGRAM).exists() {
        return None;
    }
    let release = std::fs::read_to_string(RELEASE).ok()?;
    Some(release.trim().to_string()).filter(|r| !r.is_empty())
}

/// The content of the section `.uname` of an EFI image: the version of its kernel. Only the
/// headers and that section are read. `None` when it is not such an image.
fn image_kernel(image: &mut (impl Read + Seek)) -> Option<String> {
    let mut head = Vec::new();
    image.by_ref().take(64 * 1024).read_to_end(&mut head).ok()?;
    let num = |at: usize, len: usize| -> Option<usize> { head.get(at..at.checked_add(len)?).map(|b| b.iter().rev().fold(0, |n, b| n << 8 | *b as usize)) };
    let pe = num(0x3c, 4)?;
    if head.get(..2)? != b"MZ" || head.get(pe..pe.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let (sections, optional) = (num(pe + 6, 2)?, num(pe + 20, 2)?);
    let at = (0..sections).map(|i| pe + 24 + optional + 40 * i).find(|at| head.get(*at..at + 8) == Some(b".uname\0\0"))?;
    let len = num(at + 8, 4)?.min(num(at + 16, 4)?);
    image.seek(SeekFrom::Start(num(at + 20, 4)? as u64)).ok()?;
    let mut name = Vec::new();
    image.take(len.min(256) as u64).read_to_end(&mut name).ok()?;
    let name = String::from_utf8(name).ok()?;
    Some(name.trim_matches(|c: char| c == '\0' || c.is_whitespace()).to_string()).filter(|n| !n.is_empty())
}

/// The installed kernel, when the boot image is not of it, or there is none.
pub(super) fn stale() -> Option<String> {
    let kernel = kernel()?;
    let image = std::fs::File::open(IMAGE).ok().and_then(|mut f| image_kernel(&mut f));
    (image.as_deref() != Some(kernel.as_str())).then_some(kernel)
}

/// After a package operation of `who`, `before` being what `kernel` said when it began:
/// says it when the boot image is not of the installed kernel. True when it was this
/// operation that changed the kernel; then `EXIT_BOOT_IMAGE` is its exit status.
pub(super) fn look(who: &str, before: &Option<String>, io: &mut Io) -> bool {
    let Some(kernel) = stale() else { return false };
    io.fail(&format!(
        "{who}: the boot image is not the one of the installed kernel, {kernel}: this machine still starts the kernel it had. What failed is in the lines of boot-image; when that is put right, rang apply makes the image again"
    ));
    before.as_deref() != Some(kernel.as_str())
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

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
    fn the_kernel_of_an_image_is_read_from_its_section() {
        let good = image(&[(b".osrel\0\0", b"ID=x"), (b".uname\0\0", b"7.3.11-0-lts\n")]);
        assert_eq!(image_kernel(&mut Cursor::new(&good)).as_deref(), Some("7.3.11-0-lts"));
        assert_eq!(image_kernel(&mut Cursor::new(image(&[(b".osrel\0\0", b"ID=x")]))), None);
        // cut off, empty, or another file
        assert_eq!(image_kernel(&mut Cursor::new(&good[..0x90])), None);
        assert_eq!(image_kernel(&mut Cursor::new(b"")), None);
        assert_eq!(image_kernel(&mut Cursor::new(vec![0xff; 5000])), None);
        let mut far = good.clone();
        far[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(image_kernel(&mut Cursor::new(far)), None);
    }
}
