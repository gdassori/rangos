use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args();
    let name = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    // One binary, seven names, like `ao`. Under the other six it is a program of the system:
    // `os-netstate`, the service that writes the network's line of the status line (T08.2),
    // `os-diskwatch`, the disk-full watcher cron runs (T04.6), `power-priv`, the root half
    // of `rang power` and `rang brightness` (T03.4), `installer-wifi`, which joins Wi-Fi networks
    // and carries them over for the installer (T03.1), and the two of `rang priv` (T06.2): the
    // daemon `os-privd`, and `os-priv-prompt`, which asks its questions.
    match name.rsplit('/').next() {
        Some(rangcli::netstate::NAME) => return ExitCode::from(rangcli::netstate::run(&args, &mut std::io::stderr())),
        Some(rangcli::diskwatch::NAME) => return ExitCode::from(rangcli::diskwatch::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        Some(rangcli::power::PRIV_NAME) => return ExitCode::from(rangcli::power::run_priv(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        Some(rangcli::installwifi::NAME) => return ExitCode::from(rangcli::installwifi::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        Some(rangcli::privd::NAME) => return ExitCode::from(rangcli::privd::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        Some(rangcli::privtty::NAME) => return ExitCode::from(rangcli::privtty::run(&mut std::io::stderr())),
        _ => {}
    }
    rangcli::run(&rangcli::RANG, &args, false)
}
