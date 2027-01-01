//! Small Rust collector for the T08.4 portals test: reads NUL-delimited environment
//! records from stdin (a process's /proc/<pid>/environ) and prints only the value of the
//! XDG_CONFIG_DIRS record, one value per line. No other record is ever written to stdout or
//! placed in process arguments; record boundaries are preserved since input is read as
//! bytes and split on NUL directly.
//!
//! test/portals.sh compiles this with rustc and attaches the binary read-only to the guest
//! (test/portals.py adds the FAT directory to QEMU); test/portals-guest.sh runs it in the
//! guest with the frontend's environ redirected to stdin. The unit tests below exercise the
//! collector logic on synthetic records only: a multiline unrelated value containing a fake
//! XDG_CONFIG_DIRS line, a missing value, multiple records and a record without trailing NUL.
use std::io::{self, Read, Write};

/// Selects the XDG_CONFIG_DIRS values from NUL-delimited records (bytes, no lossy text
/// conversion before splitting). A record must start with `XDG_CONFIG_DIRS=`; lines inside
/// another record's value can never match.
fn collect(input: &[u8], out: &mut impl Write) -> io::Result<()> {
    for record in input.split(|&b| b == 0) {
        if let Some(value) = record.strip_prefix(b"XDG_CONFIG_DIRS=") {
            out.write_all(value)?;
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input)?;
    let stdout = io::stdout();
    let mut out = stdout.lock();
    collect(&input, &mut out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(input: &[u8]) -> String {
        let mut out = Vec::new();
        collect(input, &mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn multiline_unrelated_value_cannot_inject_a_record() {
        let input = b"UNRELATED=first\nXDG_CONFIG_DIRS=/not-the-frontend\nrest\0XDG_CONFIG_DIRS=/usr/share/rangos-test/xdg:/etc/xdg\0LANG=C\0";
        assert_eq!(run(input), "/usr/share/rangos-test/xdg:/etc/xdg\n");
    }

    #[test]
    fn missing_value_produces_no_observation() {
        assert_eq!(run(b"OTHER=1\0LANG=C\0"), "");
        assert_eq!(run(b""), "");
        assert_eq!(run(b"XDG_CONFIG_DIRS\0"), "");
    }

    #[test]
    fn empty_value_is_emitted_as_an_empty_line() {
        assert_eq!(run(b"XDG_CONFIG_DIRS=\0OTHER=1\0"), "\n");
    }

    #[test]
    fn multiple_records_and_no_trailing_nul() {
        let input = b"XDG_CONFIG_DIRS=/one\0HOME=/root\0XDG_CONFIG_DIRS=/two:/three";
        assert_eq!(run(input), "/one\n/two:/three\n");
    }
}
