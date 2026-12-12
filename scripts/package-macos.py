#!/usr/bin/env python3
"""Stage, seal and atomically publish a complete macOS application bundle."""
import argparse
import ctypes
import fcntl
import hashlib
import tarfile
import json
import os
import pathlib
import plistlib
import shutil
import subprocess
import tempfile
import tomllib
from macos_toolchain import verify_app

ROOT = pathlib.Path(__file__).resolve().parent.parent


def bundle_in_use(bundle):
    """Keep code and resources addressable until every user has exited."""
    try:
        result = subprocess.run(['lsof', '-nP', '-t', '+D', str(bundle)], capture_output=True, timeout=15)
    except (OSError, subprocess.TimeoutExpired):
        return True  # An uncertain probe must never delete a live bundle.
    return bool(result.stdout.strip() or result.stderr.strip()) or result.returncode not in (0, 1)


def retired_directory(destination):
    return destination.parent / f'.{destination.name}.retired'


def prune_retired_bundles(destination):
    directory = retired_directory(destination)
    if not directory.exists():
        return
    for entry in directory.iterdir():
        if entry.name.startswith('bundle-') and entry.is_dir() and not entry.is_symlink():
            if not bundle_in_use(entry):
                shutil.rmtree(entry)


def retain_running_bundle(staged, destination):
    if not bundle_in_use(staged):
        return None
    directory = retired_directory(destination)
    directory.mkdir(mode=0o700, exist_ok=True)
    retained = pathlib.Path(tempfile.mkdtemp(prefix='bundle-', dir=directory)) / destination.name
    os.replace(staged, retained)
    return retained


def publish_bundle(staged, destination):
    """Swap whole directories; never rewrite a running executable's inode."""
    if not destination.exists():
        os.replace(staged, destination)
        return
    libc = ctypes.CDLL(None, use_errno=True)
    swap = libc.renamex_np
    swap.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint]
    swap.restype = ctypes.c_int
    # Darwin sys/stdio.h: RENAME_SWAP, atomic on the same filesystem.
    if swap(os.fsencode(staged), os.fsencode(destination), 0x00000002):
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(destination))
    return retain_running_bundle(staged, destination)


def server_files(contents):
    return {
        'jam': contents / 'Resources/bin/jam',
        'jamd': contents / 'MacOS/jamd',
        'SKILL.md': contents / 'Resources/bin/SKILL.md',
    }


def write_server_payload(directory, files):
    directory.mkdir(exist_ok=True, parents=True)
    digests = {name: hashlib.sha256(path.read_bytes()).hexdigest() for name, path in files.items()}
    info = json.loads(subprocess.check_output([files['jamd'], '--build-info']))
    if info['arch'] != 'aarch64':
        return
    manifest = directory/'macos-aarch64.json'
    manifest.write_text(json.dumps({'platform': 'macos', 'arch': info['arch'],
        'release_version': info['release_version'], 'protocol': info['protocol'],
        'server_build': info['build'], 'files': digests,
        'build': hashlib.sha256(json.dumps(digests, sort_keys=True).encode()).hexdigest()[:24]}))
    with tarfile.open(directory/'macos-aarch64.tar.gz', 'w:gz', compresslevel=3) as archive:
        for name, path in files.items():
            archive.add(path, arcname=name)
        archive.add(manifest, arcname='manifest.json')


def mac_server_payload(contents):
    write_server_payload(contents / 'Resources/remote', server_files(contents))


def sign_binary(path):
    subprocess.run(['codesign', '--force', '--sign', '-', str(path)], check=True)


def produce_release_server():
    if os.uname().machine != 'arm64':
        raise RuntimeError('The release server requires Apple Silicon')
    directory = ROOT / 'build/signed-server'
    directory.mkdir(parents=True, exist_ok=True)
    files = {'SKILL.md': ROOT / 'skills/jam/SKILL.md'}
    for binary in ('jam', 'jamd'):
        files[binary] = directory / binary
        shutil.copy2(ROOT / 'target/release' / binary, files[binary])
        sign_binary(files[binary])
    write_server_payload(ROOT / 'build/remote', files)


def assemble(staged, release, prebuilt_server=False):
    profile = 'release' if release else 'debug'
    version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    contents = staged / 'Contents'
    server_dir = 'build/signed-server' if prebuilt_server else f'target/{profile}'
    files = {
        f'apps/macos/.build/{profile}/Jam': 'MacOS/Jam',
        f'{server_dir}/jamd': 'MacOS/jamd',
        # Jam and jam cannot share a directory on case-insensitive macOS disks.
        f'{server_dir}/jam': 'Resources/bin/jam',
        'skills/jam/SKILL.md': 'Resources/bin/SKILL.md',
        'assets/fonts/OFL.txt': 'Resources/licenses/JetBrainsMono-OFL.txt',
        'apps/macos/Info.plist': 'Info.plist',
    }
    for source in (ROOT / 'assets/agent-icons').glob('*'):
        files[str(source.relative_to(ROOT))] = 'Resources/agent-icons/' + source.name
    shutil.copytree(ROOT / 'assets/machine-icons', contents / 'Resources/machine-icons')
    shutil.copytree(ROOT / 'assets/file-preview', contents / 'Resources/file-preview')
    for source, relative in files.items():
        target = contents / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / source, target)
    # Check the executable, not only the active SDK: stale binaries may have
    # been linked against the old appearance even after selecting new tools.
    verify_app(contents / 'MacOS/Jam')
    remote = ROOT / 'build/remote'
    if remote.exists():
        destination = contents / 'Resources/remote'
        destination.mkdir(parents=True, exist_ok=True)
        for artifact in [*remote.glob('*.tar.gz'), *remote.glob('*.json')]:
            shutil.copy2(artifact, destination / artifact.name)
    plist = plistlib.loads((contents / 'Info.plist').read_bytes())
    plist['CFBundleShortVersionString'] = version
    major, minor, patch = map(int, version.split('.'))
    build_number = major * 1_000_000 + minor * 1_000 + patch
    if not (0 <= minor < 1000 and 0 <= patch < 1000 and build_number > 0):
        raise ValueError('Release version cannot be represented as a positive bundle build number')
    plist['CFBundleVersion'] = str(build_number)
    plist['CFBundleIconFile'] = 'Jam'
    (contents / 'Info.plist').write_bytes(plistlib.dumps(plist))
    if release:
        (contents / 'Resources/release.json').write_text(json.dumps({
            'version': version, 'repository': 'saffronjam/jam', 'platform': 'macos', 'arch': 'aarch64'
        }) + '\n')
        notices = ROOT / 'build/DEPENDENCIES.txt'
        if not notices.is_file():
            raise RuntimeError('Generate dependency notices before packaging a release')
        shutil.copy2(notices, contents / 'Resources/licenses/DEPENDENCIES.txt')
        shutil.copy2(ROOT / 'LICENSE', contents / 'Resources/licenses/Jam-LICENSE.txt')
        for arch in ('aarch64', 'x86_64'):
            if not (contents / f'Resources/remote/{arch}.tar.gz').is_file():
                raise RuntimeError(f'Missing Linux {arch} release artifact')
    iconset = staged.parent / 'Jam.iconset'
    subprocess.run(['swift', str(ROOT / 'scripts/release/icon.swift'), str(ROOT / 'assets/jam.svg'), str(iconset)], check=True)
    subprocess.run(['iconutil', '-c', 'icns', str(iconset), '-o', str(contents / 'Resources/Jam.icns')], check=True)
    sign_binary(contents / 'MacOS/Jam')
    if prebuilt_server:
        manifest = json.loads((contents / 'Resources/remote/macos-aarch64.json').read_text())
        for name, path in server_files(contents).items():
            if hashlib.sha256(path.read_bytes()).hexdigest() != manifest['files'][name]:
                raise ValueError(f'Bundled {name} differs from the signed macOS server')
    else:
        for name in ('MacOS/jamd', 'Resources/bin/jam'):
            sign_binary(contents / name)
        mac_server_payload(contents)
    subprocess.run(['codesign', '--force', '--sign', '-', str(staged)], check=True)
    subprocess.run(['codesign', '--verify', '--deep', '--strict', str(staged)], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--produce-server', action='store_true', help='Stage signed release binaries and their server archive')
    parser.add_argument('--prebuilt-server', action='store_true', help='Package the signed release server from the compile job')
    args = parser.parse_args()
    if args.produce_server:
        produce_release_server()
        return
    if args.prebuilt_server and not args.release:
        parser.error('--prebuilt-server requires --release')
    bundle = ROOT / ('build/packaging/Jam.app' if args.release else 'build/Jam.app')
    bundle.parent.mkdir(parents=True, exist_ok=True)
    # Serializes independent builds, including the existence/swap decision.
    with (bundle.parent / '.jam-package.lock').open('a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        prune_retired_bundles(bundle)
        with tempfile.TemporaryDirectory(prefix='.jam-package-', dir=bundle.parent) as directory:
            staged = pathlib.Path(directory) / 'Jam.app'
            assemble(staged, args.release, args.prebuilt_server)
            publish_bundle(staged, bundle)
            # Live bundles have moved out of staging. Their executable paths
            # and resources survive until a later build sees no remaining users.
        subprocess.run(['codesign', '--verify', '--deep', '--strict', str(bundle)], check=True)
    print(f'Built and verified {bundle}')


if __name__ == '__main__':
    main()
