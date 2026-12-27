use std::process::ExitCode;

fn main() -> ExitCode {
    let mut argv = std::env::args();
    let name = argv.next().unwrap_or_default();
    let args: Vec<String> = argv.collect();
    // One binary, more names, like `ao`: called as `os-diskwatch` it is the disk-full watcher
    // cron runs (T04.6).
    if name.rsplit('/').next() == Some(rangcli::diskwatch::NAME) {
        return ExitCode::from(rangcli::diskwatch::run(&args, &mut std::io::stdout(), &mut std::io::stderr()));
    }
    // And as `power-priv` the root half of `rang power` and `rang brightness` (T03.4).
    if name.rsplit('/').next() == Some(rangcli::power::PRIV_NAME) {
        return ExitCode::from(rangcli::power::run_priv(&args, &mut std::io::stdout(), &mut std::io::stderr()));
    }
    rangcli::run(&rangcli::RANG, &args, false)
}
