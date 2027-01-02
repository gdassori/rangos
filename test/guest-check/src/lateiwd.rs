//! An iwd that is slow to start (F126, test/wifi.sh): this program in the place of iwd's own, which
//! it becomes two seconds late. By then NetworkManager has asked for iwd: its service comes first.
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode};
use std::time::Duration;

/// Where the test has put the real one. Its process has the same name.
const REAL: &str = "/usr/libexec/late/iwd";
const LATE: Duration = Duration::from_secs(2);

pub fn run() -> ExitCode {
    std::thread::sleep(LATE);
    let why = Command::new(REAL).args(std::env::args_os().skip(1)).exec();
    eprintln!("{REAL}: {why}");
    ExitCode::FAILURE
}
