import CJam
import Darwin
import os

enum JamLog {
  private static let log = Logger(subsystem: "dev.saffronjam.jam", category: "desktop")
  private static let remote = Logger(subsystem: "dev.saffronjam.jam", category: "remote")

  static func info(_ message: String) {
    let line = nativeString(jam_log_record(message, false))
    log.info("\(line, privacy: .public)")
  }

  static func warning(_ message: String, details: String, isRemote: Bool = false) {
    let line = nativeString(jam_log_record(message, true))
    let logger = isRemote ? remote : log
    let detail = details.split(whereSeparator: \.isNewline).joined(separator: " ")
    logger.warning("\(line, privacy: .public): \(detail, privacy: .private)")
  }

  // The documentation capture process reads diagnostics from stderr.
  static func captureWarning(_ message: String) {
    fputs(nativeString(jam_log_record(message, true)) + "\n", stderr)
  }
}
