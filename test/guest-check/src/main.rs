//! Checks of the system that run inside it. A test program: `./build.sh guest-check` builds it into
//! out/test, `guest_check` of test/qemu.py starts it in the guest, and it is in no image, package or
//! release.
//!
//!   guest-check <what> <account> <factor> [<more>...]
//!
//! as root, with the account of the person, how many times slower than usual this machine is, and
//! what else that check has to know:
//! - `priv` (F161, test/priv.sh): a question of `rang priv` that ends in the middle of the password,
//!   on the text consoles;
//! - `desktop` (F161, test/desktop-installed.sh): the same, with a window of sway in front;
//! - `rebuild-...` (T11.19, test/rebuild.sh): a machine installed from the `/etc` repository of another
//!   one; see `rebuild`.
//! - `loader-...` (F147, test/loader-upgrade.sh): the boot loader on the ESP and its package; see `loader`;
//! - `image-...` (F90, F178, test/loader-upgrade.sh): the boot image and the packages in it; see `image`;
//! - `repeat-...` (T10.15, test/rebuild.sh repeat): a machine made again from its repository, compared
//!   file by file; see `repeat`;
//! - `net-pack...` (F167, F169, test/net-medium.sh): the network pack of the medium, when its last step
//!   fails, when it was changed and on another medium; see `netpack`;
//! - `views-...` (F65, F162; test/vw-gui.sh, test/view-root.sh): the views of the product; see `views`,
//!   and `tiles` for `views-look` and `views-tiles` (T07.10, T08.24);
//! - `catalog` (F148, test/view-root.sh): the catalogue of the commands on an installed disk; see `catalog`;
//! - `lock...` (T08.25, test/desktop-installed.sh, test/vw-gui.sh): the lock screen; see `lock`;
//! - `licences` (F183, test/view-root.sh): the licence texts of the crates on an installed disk; see
//!   `licences`, which test/licences.rs has for the images;
//! - `wifi-...` (F116, test/wifi.sh): a Wi-Fi link that is lost, and a refused passphrase; see `wifi`.
//!
//! Under the name `iwd` it checks nothing: it is an iwd that is slow to start (F126, test/wifi.sh);
//! see `lateiwd`.
//!
//! It prints one `ok   - ` or `FAIL - ` line for each check and, if all of them passed, `END` as its
//! last line. Exit status: 0 all passed, 1 not, 2 a wrong use.
mod catalog;
mod desktop;
mod image;
mod lateiwd;
mod licences;
mod loader;
mod lock;
mod machine;
mod netpack;
mod question;
mod rebuild;
mod repeat;
mod terminal;
mod tiles;
mod views;
mod wifi;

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
    if std::env::args().next().is_some_and(|name| name.rsplit('/').next() == Some("iwd")) {
        return lateiwd::run();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage = || {
        eprintln!("usage: guest-check <what> <account> <factor, 1 or more> [<more>...]");
        ExitCode::from(2)
    };
    let [what, account, slow, more @ ..] = words.as_slice() else { return usage() };
    let Some(slow) = slow.parse().ok().filter(|s: &f64| *s >= 1.0) else { return usage() };
    let mut report = Report::default();
    let mut m = machine::Machine::new(account, slow);
    let ran = match *what {
        "priv" => question::on_the_consoles(&mut m, &mut report),
        "desktop" => question::with_a_window(&mut m, &mut report),
        "lock" => lock::desk(&mut m, &mut report),
        "lock-none" => lock::none(&mut m, &mut report),
        "lock-live" => lock::live(&mut m, &mut report),
        "desktop-services" => desktop::services(&m, &mut report, more),
        "rebuild-old" => rebuild::old(&m, &mut report, more),
        "rebuild-repositories" => rebuild::repositories(&mut report, more),
        "rebuild-new" => rebuild::new(&m, &mut report, more),
        "rebuild-start" => rebuild::start(&m, &mut report, more),
        "loader-prepare" => loader::prepare(&mut report),
        "loader-refused" => loader::refused(&m, &mut report),
        "loader-goes-on" => loader::goes_on(&m, &mut report),
        "loader-ends" => loader::ends_it(&mut report),
        "loader-follows" => loader::follows(&mut report),
        "image-follows" => image::follows(&mut report),
        "image-starts" => image::starts(&mut report),
        "repeat-first" => repeat::first(account, &mut report),
        "repeat-change" => repeat::change(&mut report),
        "repeat-back" => repeat::back(&mut report),
        "repeat-again" => repeat::again(&mut report),
        "repeat-compare" => repeat::compare(&mut report, more),
        "repeat-report" => repeat::report(&mut report, more),
        "net-pack" => netpack::after_a_failure(&m, &mut report),
        "net-pack-changed" => netpack::changed(&m, &mut report),
        "net-pack-copy" => netpack::write_copy(&mut report, more),
        "net-pack-other" => netpack::other(&mut report),
        "views-image" => views::image(&m, &mut report),
        "views-session" => views::session(&m, &mut report),
        "views-look" => tiles::looks(&mut m, &mut report),
        "views-tiles" => tiles::moves(&mut m, &mut report),
        "views-disk" => views::disk(&mut m, &mut report),
        "catalog" => catalog::disk(&m, &mut report),
        "licences" => installed_licences(&mut report),
        "wifi-lost" => wifi::lost(&m, &mut report, more),
        "wifi-refused" => wifi::refused(&m, &mut report),
        _ => return usage(),
    };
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

/// `licences`: the installer has put the texts next to the programs it copied.
fn installed_licences(report: &mut Report) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let products = std::fs::read_dir("/usr/share").map_err(|e| e.to_string())?;
    let file = products.flatten().map(|d| d.path().join("licenses/crates.txt")).find(|f| f.exists());
    let file = file.ok_or("no /usr/share/<product id>/licenses/crates.txt")?;
    let about = std::fs::metadata(&file).map_err(|e| e.to_string())?;
    let (owner, mode) = ((about.uid(), about.gid()), about.mode() & 0o7777);
    report.check("F183: the licence texts of the crates are root's, mode 644", owner == (0, 0) && mode == 0o644, &format!("{owner:?} {mode:o}"));
    let read = |f: &std::path::Path| std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()));
    let texts = String::from_utf8_lossy(&read(&file)?).into_owned();
    let programs = ["/usr/bin/rang", "/usr/bin/ao", "/usr/bin/vw", "/usr/libexec/os/os-launcher"];
    let programs = programs.iter().map(|p| read(p.as_ref())).collect::<Result<Vec<_>, _>>()?;
    let judged = licences::judge(&texts, &programs);
    let (Ok(said) | Err(said)) = &judged;
    report.check(&format!("F183: they name the crates of the installed programs: {said}"), judged.is_ok(), "");
    Ok(())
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
