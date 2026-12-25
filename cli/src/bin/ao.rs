use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args();
    let name = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    // One binary, two names: called as `ao-priv` (the link at rangcli::pkg::HELPER) it is the
    // root half of `ao add|try|rm`, which refuses to do anything unless it runs as root.
    if name.rsplit('/').next() == Some("ao-priv") {
        return ExitCode::from(rangcli::pkg::run_priv(&args, &mut std::io::stdout(), &mut std::io::stderr()));
    }
    rangcli::run(&rangcli::AO, &args, true)
}
