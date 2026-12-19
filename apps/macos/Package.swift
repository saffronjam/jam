import Foundation
// swift-tools-version: 6.0
import PackageDescription

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
  .deletingLastPathComponent().path
let environment = ProcessInfo.processInfo.environment
// Some Command Line Tools releases record the deployment target as the SDK.
// Pass both versions from the verified build environment to the linker.
var platformFlags: [String] = []
if let sdk = environment["JAM_MACOS_SDK_VERSION"],
  let minimum = environment["MACOSX_DEPLOYMENT_TARGET"]
{
  platformFlags = [
    "-Xlinker", "-platform_version", "-Xlinker", "macos", "-Xlinker", minimum, "-Xlinker", sdk,
  ]
}
let package = Package(
  name: "Jam", platforms: [.macOS(.v14)],
  targets: [
    .target(name: "CJam", publicHeadersPath: "include"),
    .executableTarget(
      name: "Jam", dependencies: ["CJam"],
      linkerSettings: [
        .unsafeFlags(
          [
            "-L\(environment["JAM_NATIVE_LIB_DIR"] ?? "\(root)/target/debug")",
            "-ljam_native", "-lc++", "-framework", "Metal", "-framework",
            "QuartzCore", "-framework", "CoreGraphics", "-framework", "CoreText", "-framework",
            "Security", "-framework", "SystemConfiguration",
          ] + platformFlags)
      ]),
  ], swiftLanguageModes: [.v5])
