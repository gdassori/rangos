//! `os-launcher`: the helper `rang launcher` runs (`/usr/libexec/os/os-launcher`). So far
//! it has the two verbs of the core, `query` and `bench`; the skins come with their tasks.
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let setup = launcher::cli::Setup::standard();
    ExitCode::from(launcher::cli::run(&args, &setup, &mut std::io::stdout(), &mut std::io::stderr()))
}
