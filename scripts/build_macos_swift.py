"""Build the macOS executable inside the environment selected by macos_toolchain.py."""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / 'apps/macos'


def needs_clt_workaround(sdk, swift_version):
    # Swift 6.4's Swift Build adds two nonexistent Xcode test paths on standalone CLT.
    # https://github.com/swiftlang/swift-build/pull/1890
    return (sdk.parent.parent.name == 'CommandLineTools'
            and re.search(r'Apple Swift version 6\.4\b', swift_version) is not None)


def write_if_changed(path, content):
    if not path.exists() or path.read_text() != content:
        path.write_text(content)


def build_clt(sdk, configuration):
    # Use the same C interface as the native tests and release fixture. Keep
    # compiler intermediates separate from SwiftPM and track each debug source.
    output = PACKAGE / '.build' / configuration
    output.mkdir(parents=True, exist_ok=True)
    objects = PACKAGE / '.build/clt' / configuration
    objects.mkdir(parents=True, exist_ok=True)
    header = PACKAGE / 'Sources/CJam/include/jam.h'
    write_if_changed(objects / 'module.modulemap', f'module CJam {{ header "{header}" export * }}\n')
    sources = sorted((PACKAGE / 'Sources/Jam').glob('*.swift'))
    minimum = os.environ['MACOSX_DEPLOYMENT_TARGET']
    native = Path(os.environ.get('JAM_NATIVE_LIB_DIR', ROOT / 'target' / configuration))
    target = ['-sdk', str(sdk), '-target', f'{platform.machine()}-apple-macos{minimum}']
    flags = ['-emit-object', '-swift-version', '5', '-module-name', 'Jam',
             '-parse-as-library', '-I', str(objects), '-g', '-DSWIFT_PACKAGE']
    if configuration == 'debug':
        inputs = [objects / (source.stem + '.o') for source in sources]
        mapping = {'': {'swift-dependencies': str(objects / 'master.swiftdeps')}}
        for source, obj in zip(sources, inputs):
            mapping[str(source)] = {
                'object': str(obj),
                'swift-dependencies': str(obj.with_suffix('.swiftdeps')),
            }
        file_map = objects / 'outputs.json'
        write_if_changed(file_map, json.dumps(mapping))
        flags += ['-Onone', '-DDEBUG', '-enable-testing', '-incremental', '-enable-batch-mode',
                  '-emit-dependencies', '-output-file-map', str(file_map),
                  '-emit-module', '-emit-module-path', str(objects / 'Jam.swiftmodule')]
    else:
        inputs = [objects / 'Jam.o']
        flags += ['-O', '-whole-module-optimization', '-o', str(inputs[0])]
    subprocess.run(['xcrun', 'swiftc', *target, *flags, *sources], check=True)

    # Always relink. Cargo may have changed the archive without touching Swift.
    frameworks = ['Metal', 'QuartzCore', 'CoreGraphics', 'CoreText', 'Security', 'SystemConfiguration']
    subprocess.run([
        'xcrun', 'swiftc', *target, *inputs, native / 'libjam_native.a', '-lc++',
        *(arg for name in frameworks for arg in ('-framework', name)),
        '-Xlinker', '-platform_version', '-Xlinker', 'macos', '-Xlinker', minimum,
        '-Xlinker', os.environ['JAM_MACOS_SDK_VERSION'], '-o', output / 'Jam',
    ], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('-c', '--configuration', choices=['debug', 'release'], default='debug')
    args = parser.parse_args()
    sdk = Path(os.environ['SDKROOT'])
    version = subprocess.check_output(['xcrun', 'swiftc', '--version'], text=True, stderr=subprocess.STDOUT)
    if needs_clt_workaround(sdk, version):
        build_clt(sdk, args.configuration)
    else:
        # SwiftPM doesn't track the Rust static library as a link input.
        (PACKAGE / 'Sources/CJam/shim.c').touch()
        subprocess.run(['swift', 'build', '-c', args.configuration], cwd=PACKAGE, check=True)


if __name__ == '__main__':
    main()
