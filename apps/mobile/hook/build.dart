import 'dart:io';

import 'package:code_assets/code_assets.dart';
import 'package:hooks/hooks.dart';

void main(List<String> args) => build(args, (input, output) async {
  if (!input.config.buildCodeAssets) return;
  final config = input.config.code;
  final os = config.targetOS;
  final arch = config.targetArchitecture;
  final root = input.packageRoot.resolve('../../');
  final env = <String, String>{};
  String? target;
  if (os == OS.android) {
    // Flutter requests 32-bit assets for a universal APK even when Gradle
    // filters that ABI out. Jam only ships its two supported 64-bit ABIs.
    if (arch == Architecture.arm) return;
    target = switch (arch) {
      Architecture.arm64 => 'aarch64-linux-android',
      Architecture.x64 => 'x86_64-linux-android',
      _ => throw UnsupportedError('Android architecture $arch'),
    };
    final compiler = config.cCompiler!.compiler;
    final linker = compiler.resolve(
      '$target${config.android.targetNdkApi}-clang',
    );
    env['CARGO_TARGET_${target.toUpperCase().replaceAll('-', '_')}_LINKER'] =
        linker.toFilePath();
    env['ANDROID_NDK_HOME'] = compiler.resolve('../../../../../').toFilePath();
  } else if (os == OS.iOS) {
    if (arch != Architecture.arm64) {
      throw UnsupportedError('Use an arm64 iPhone or simulator');
    }
    target = config.iOS.targetSdk == IOSSdk.iPhoneSimulator
        ? 'aarch64-apple-ios-sim'
        : 'aarch64-apple-ios';
    final version = config.iOS.deploymentVersion;
    env['IPHONEOS_DEPLOYMENT_TARGET'] = [
      version.major,
      version.minor,
      version.patch,
    ].join('.');
  } else if (os != OS.linux && os != OS.macOS) {
    throw UnsupportedError('Unsupported terminal build on $os');
  }
  final targetDir = Directory.fromUri(root.resolve('target/')).path;
  env['CARGO_TARGET_DIR'] = targetDir;
  final pinnedZig = File.fromUri(root.resolve('.cache/zig/zig'));
  if (!Platform.environment.containsKey('ZIG') && pinnedZig.existsSync()) {
    env['ZIG'] = pinnedZig.path;
  }
  final result = await Process.run(
    'cargo',
    [
      'build',
      '--locked',
      '--release',
      '-p',
      'jam-mobile-vt',
      if (target != null) ...['--target', target],
    ],
    workingDirectory: root.toFilePath(),
    environment: env,
  );
  if (result.exitCode != 0) {
    throw StateError('Cargo build failed\n${result.stderr}');
  }
  final name = os == OS.iOS || os == OS.macOS
      ? 'libjam_mobile_vt.dylib'
      : 'libjam_mobile_vt.so';
  final file = File([targetDir, ?target, 'release', name].join('/'));
  final built = await file.copy(
    input.outputDirectory.resolve(name).toFilePath(),
  );
  output.assets.code.add(
    CodeAsset(
      package: input.packageName,
      name: 'terminal/mirror.dart',
      file: built.uri,
      linkMode: DynamicLoadingBundled(),
    ),
  );
  for (final path in [
    'Cargo.lock',
    'Cargo.toml',
    'rust-toolchain.toml',
    'crates/jam-log/Cargo.toml',
    'crates/jam-log/src/lib.rs',
    'crates/jam-vt/Cargo.toml',
    'crates/jam-vt/src/lib.rs',
    'apps/mobile/native/Cargo.toml',
    'apps/mobile/native/src/lib.rs',
  ]) {
    output.dependencies.add(root.resolve(path));
  }
});
