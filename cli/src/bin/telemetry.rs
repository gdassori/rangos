//! The small separate telemetry executable (T09.10, D09.12). It compiles only
//! `telemetry.rs`, `json.rs` and `telemetry_man.rs` with the Rust standard library: no
//! `rangcli` library, no third-party crate, no other runtime. `rang telemetry` delegates
//! to this binary with the same arguments.

#[path = "../json.rs"]
mod json;
#[path = "../telemetry_man.rs"]
mod telemetry_man;
#[path = "../telemetry.rs"]
mod telemetry;

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--man") {
        let _ = write!(std::io::stdout(), "{}", telemetry_man::MAN);
        return ExitCode::SUCCESS;
    }
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    ExitCode::from(telemetry::run(&args, &mut out, &mut err))
}
