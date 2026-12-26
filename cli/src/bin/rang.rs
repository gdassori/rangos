use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args();
    let name = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    // One binary, two names: called as `os-netstate` (the link at rangcli::netstate::PROGRAM)
    // it is the service that writes the network's line of the status line.
    if name.rsplit('/').next() == rangcli::netstate::PROGRAM.rsplit('/').next() {
        return ExitCode::from(rangcli::netstate::run(&args, &mut std::io::stderr()));
    }
    rangcli::run(&rangcli::RANG, &args, false)
}
