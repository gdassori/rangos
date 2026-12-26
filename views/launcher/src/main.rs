//! `os-launcher`: the helper `rang launcher` runs (`/usr/libexec/os/os-launcher`). With no
//! verb it is the launcher itself, in this terminal: the text skin, or the plain line
//! prompt (`launcher::session`). `query` and `bench` are the two verbs of the core.
use std::process::ExitCode;

fn main() -> ExitCode {
    // First thing: what `--print-timings` counts from.
    let _ = launcher::text::STARTED.set(std::time::Instant::now());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let setup = launcher::cli::Setup::standard();
    ExitCode::from(launcher::cli::run(&args, &setup, &mut std::io::stdout(), &mut std::io::stderr()))
}
