//! Jam diagnostics. Keep command responses, prompts and protocol data out of this stream.
use std::{fmt::Display, io::Write, process::ExitCode};
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// Native clients can deliver the same single-line record to their platform log.
pub fn record(level: Level, source: &str, message: impl Display) -> String {
    format_record(
        OffsetDateTime::now_utc(),
        level,
        source,
        &message.to_string(),
    )
}

fn format_record(now: OffsetDateTime, level: Level, source: &str, message: &str) -> String {
    let (year, month, day) = now.to_calendar_date();
    let (hour, minute, second, millis) = now.to_hms_milli();
    let level = match level {
        Level::Debug => "DEBUG",
        Level::Info => "INFO",
        Level::Warn => "WARN",
        Level::Error => "ERROR",
    };
    let message = message
        .trim_end()
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], " ");
    format!(
        "{year:04}-{:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z {level} [{source}] {message}",
        month as u8
    )
}

pub fn write(level: Level, source: &str, message: impl Display) {
    // A closed stderr must not take down a desktop or a running server.
    let _ = writeln!(
        std::io::stderr().lock(),
        "{}",
        record(level, source, message)
    );
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::write($crate::Level::Warn, module_path!(), format_args!($($arg)*))
    };
}

/// Preserve the process exit status while logging the complete error chain.
pub fn finish(source: &str, result: Result<(), impl Display>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            write(Level::Error, source, format_args!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_timestamped_record_per_diagnostic() {
        let now = OffsetDateTime::from_unix_timestamp_nanos(1_234_567_890_007_000_000).unwrap();
        assert_eq!(
            format_record(
                now,
                Level::Warn,
                "Jam::session",
                "Failed.\r\nReason\nMore\rinfo\n"
            ),
            "2009-02-13T23:31:30.007Z WARN [Jam::session] Failed. Reason More info"
        );
    }
}
