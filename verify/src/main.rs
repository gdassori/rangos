//! `os-verify`: see `os_verify::cli` and `docs/man/os-verify.1`.

fn main() -> std::process::ExitCode {
    let args: Vec<String> = match std::env::args_os().skip(1).map(|a| a.into_string()).collect() {
        Ok(args) => args,
        Err(_) => {
            eprintln!("os-verify: an argument is not UTF-8");
            return std::process::ExitCode::from(2);
        }
    };
    let (out, err) = (std::io::stdout(), std::io::stderr());
    std::process::ExitCode::from(os_verify::cli::run(&args, &mut out.lock(), &mut err.lock()))
}
