// The terminal owns this native process while its shell script runs Jam hooks.
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    match Command::new("/bin/sh")
        .args(std::env::args_os().skip(1))
        .status()
    {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(error) => {
            eprintln!("Could not start the fixture script: {error}");
            ExitCode::FAILURE
        }
    }
}
