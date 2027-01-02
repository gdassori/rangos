#[path = "../rescue.rs"]
mod rescue;
use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args_os();
    let name = argv.next().unwrap_or_default().to_string_lossy().into_owned();
    let args: Vec<OsString> = argv.collect();
    // One binary, twelve names, like `ao`. Under the other eleven it is a program of the system:
    // `os-netstate`, the service that writes the network's line of the status line (T08.2),
    // `os-diskwatch`, the disk-full watcher cron runs (T04.6), `os-battery`, that of the battery
    // (F106), `os-lock`, which elogind runs before the machine sleeps (T08.25), `power-priv`, the root half of `rang power` and `rang brightness` (T03.4), `installer-wifi`, which joins Wi-Fi networks
    // and carries them over for the installer (T03.1), `disks-wait`, which the service of the data
    // disk waits with (F120), `iwd-wait`, which the service of NetworkManager waits with (F126), the
    // two of `rang priv` (T06.2): the daemon `os-privd`, and
    // `os-priv-prompt`, which asks its questions; and `os-rescue`, the live-USB rescue path (T04.14).
    let name = name.rsplit('/').next().unwrap_or_default();
    if name == rangcli::installwifi::NAME {
        // The one that has an answer to an argument that is no text: the name of a network can be any bytes.
        return ExitCode::from(rangcli::installwifi::run(&args, &mut std::io::stdout(), &mut std::io::stderr()));
    }
    let Some(args) = rangcli::text(name, args, &mut std::io::stderr()) else { return ExitCode::from(2) };
    match name {
        rangcli::netstate::NAME => return ExitCode::from(rangcli::netstate::run(&args, &mut std::io::stderr())),
        rangcli::diskswait::NAME => return ExitCode::from(rangcli::diskswait::run(&args, &mut std::io::stderr())),
        rangcli::iwdwait::NAME => return ExitCode::from(rangcli::iwdwait::run(&args, &mut std::io::stderr())),
        rangcli::diskwatch::NAME => return ExitCode::from(rangcli::diskwatch::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        rangcli::battery::NAME => return ExitCode::from(rangcli::battery::run(&args, &mut std::io::stderr())),
        rangcli::lock::NAME => return ExitCode::from(rangcli::lock::before_sleep(&args, &mut std::io::stderr())),
        rangcli::power::PRIV_NAME => return ExitCode::from(rangcli::power::run_priv(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        rangcli::privd::NAME => return ExitCode::from(rangcli::privd::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        rangcli::privtty::NAME => return ExitCode::from(rangcli::privtty::run(&mut std::io::stderr())),
        rescue::NAME => return ExitCode::from(rescue::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        _ => {}
    }
    rangcli::run(&rangcli::RANG, &args, false)
}
