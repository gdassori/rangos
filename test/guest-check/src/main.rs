//! Checks of the system that run inside it. A test program: `./build.sh guest-check` builds it into
//! out/test, `guest_check` of test/qemu.py starts it in the guest, and it is in no image, package or
//! release.
//!
//!   guest-check <what> <account> <factor>
//!
//! as root, with the account of the person and how many times slower than usual this machine is:
//! - `priv` (F161, test/priv.sh): a question of `rang priv` that ends in the middle of the password,
//!   on the text consoles;
//! - `desktop` (F161, test/desktop-installed.sh): the same, with a window of sway in front.
//!
//! It prints one `ok   - ` or `FAIL - ` line for each check and, if all of them passed, `END` as its
//! last line. Exit status: 0 all passed, 1 not, 2 a wrong use.
mod machine;
mod question;

use std::process::ExitCode;

/// The last line of a run in which every check passed: test/qemu.py waits for it.
const END: &str = "guest-check: the end, every check passed";

/// What was checked so far.
#[derive(Default)]
pub struct Report {
    passed: usize,
    failed: usize,
}

impl Report {
    /// One check, printed at once; `why` only if it failed.
    pub fn check(&mut self, what: &str, good: bool, why: &str) {
        print!("{}", line(what, good, why));
        if good {
            self.passed += 1;
        } else {
            self.failed += 1;
        }
    }

    fn good(&self) -> bool {
        self.passed > 0 && self.failed == 0
    }
}

fn line(what: &str, good: bool, why: &str) -> String {
    if good {
        return format!("ok   - {what}\n");
    }
    let why: String = why.lines().map(|l| format!("  | {}\n", l.trim_end())).collect();
    format!("FAIL - {what}\n{why}")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let (what, account, slow) = match words[..] {
        [what @ ("priv" | "desktop"), account, slow] if slow.parse::<f64>().is_ok_and(|s| s >= 1.0) => (what, account, slow.parse().unwrap_or(1.0)),
        _ => {
            eprintln!("usage: guest-check priv|desktop <account> <factor, 1 or more>");
            return ExitCode::from(2);
        }
    };
    let mut report = Report::default();
    let ran = machine::Machine::new(account, slow).and_then(|mut m| match what {
        "priv" => question::on_the_consoles(&mut m, &mut report),
        _ => question::with_a_window(&mut m, &mut report),
    });
    // What could not be done at all: then there is no check of it.
    if let Err(why) = ran {
        report.check(&format!("guest-check {what} could go on"), false, &why);
    }
    if report.good() {
        println!("{END}");
        return ExitCode::SUCCESS;
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_says_why_and_a_good_one_does_not() {
        assert_eq!(line("it works", true, "noise"), "ok   - it works\n");
        assert_eq!(line("it works", false, "one  \ntwo"), "FAIL - it works\n  | one\n  | two\n");
    }

    #[test]
    fn a_run_is_good_with_a_check_and_no_failed_one() {
        let mut r = Report::default();
        assert!(!r.good(), "nothing was checked");
        r.check("one", true, "");
        assert!(r.good());
        r.check("two", false, "no");
        r.check("three", true, "");
        assert!(!r.good());
    }
}
