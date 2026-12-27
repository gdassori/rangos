use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args();
    let name = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    // One binary, three names, like `ao`. Under the other two it is a program of the system:
    // `os-netstate`, the service that writes the network's line of the status line (T08.2), and
    // `os-diskwatch`, the disk-full watcher cron runs (T04.6).
    match name.rsplit('/').next() {
        Some(rangcli::netstate::NAME) => return ExitCode::from(rangcli::netstate::run(&args, &mut std::io::stderr())),
        Some(rangcli::diskwatch::NAME) => return ExitCode::from(rangcli::diskwatch::run(&args, &mut std::io::stdout(), &mut std::io::stderr())),
        _ => {}
    }
    rangcli::run(&rangcli::RANG, &args, false)
}
