import Foundation
import System

enum WorkspaceName {
  // The daemon reports a physical cwd. A local home under /var, for example,
  // can refer to the same directory through /private/var.
  static let physicalLocalHome: String? = {
    guard let resolved = realpath(NSHomeDirectory(), nil) else { return nil }
    defer { free(resolved) }
    return String(cString: resolved)
  }()

  static func display(
    _ name: String, automatic: Bool, directory: String, home: String?, physicalHome: String? = nil
  ) -> String {
    guard automatic, let home, !home.isEmpty else { return name }
    func normalized(_ path: String) -> String {
      let path = path.hasPrefix("file://") ? (URL(string: path)?.path ?? path) : path
      return FilePath(path).lexicallyNormalized().string
    }
    let cwd = normalized(directory)
    return cwd == normalized(home) || cwd == physicalHome ? "~" : name
  }
}
