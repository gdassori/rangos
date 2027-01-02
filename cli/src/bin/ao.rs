use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args_os();
    let name = argv.next().unwrap_or_default().to_string_lossy().into_owned();
    let name = name.rsplit('/').next().unwrap_or_default();
    let Some(args) = rangcli::text(name, argv, &mut std::io::stderr()) else { return ExitCode::from(2) };
    // One binary, two names: called as `ao-priv` (the link at rangcli::pkg::HELPER) it is the
    // root half of `ao add|try|rm`, which refuses to do anything unless it runs as root.
    if name == "ao-priv" {
        return ExitCode::from(rangcli::pkg::run_priv(&args, &mut std::io::stdout(), &mut std::io::stderr()));
    }
    rangcli::run(&rangcli::AO, &args, true)
}
