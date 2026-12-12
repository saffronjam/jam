#!/usr/bin/env python3
"""Validate release assets, create a manifest, and sign its exact bytes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import struct
import tempfile
import tarfile
import zipfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]


def verify_bundled_servers(read, servers):
    for arch in ('x86_64', 'aarch64', 'macos-aarch64'):
        for suffix in ('json', 'tar.gz'):
            name = f'{arch}.{suffix}'
            if read(name) != (servers / name).read_bytes():
                raise ValueError(f'The bundled server {name} differs from the verified server build')


def verify_macos(zip_path, version, servers):
    with zipfile.ZipFile(zip_path) as archive:
        marker = json.loads(archive.read('Jam.app/Contents/Resources/release.json'))
        if marker.get('version') != version or marker.get('platform') != 'macos' or marker.get('arch') != 'aarch64':
            raise ValueError('macOS bundle release marker does not match this release')
        verify_bundled_servers(lambda name: archive.read('Jam.app/Contents/Resources/remote/' + name), servers)


def verify_appimage(image, version, servers):
    # Inspect the squashfs without executing the artifact in the signing job.
    with image.open('rb') as stream:
        header = stream.read(64)
        if header[:6] != b'\x7fELF\x02\x01' or header[8:11] != b'AI\x02' or header[18:20] != b'\x3e\x00':
            raise ValueError('Expected an x86-64 type 2 AppImage')
        shoff, = struct.unpack_from('<Q', header, 40)
        entry_size, count = struct.unpack_from('<HH', header, 58)
        offset = shoff + entry_size * count
        stream.seek(offset)
        if stream.read(4) != b'hsqs':
            raise ValueError('Missing AppImage filesystem')
        stream.seek(-8, os.SEEK_END)
        if stream.read() == b'JAMIMG01':
            raise ValueError('AppImage is already signed')

    def read(member):
        return subprocess.check_output(['unsquashfs', '-o', str(offset), '-cat', image, member])

    if json.loads(read('usr/share/jam/release.json')) != {
            'version': version, 'platform': 'linux-desktop', 'arch': 'x86_64'}:
        raise ValueError('AppImage release marker differs from this release')
    verify_bundled_servers(lambda name: read(f'usr/share/jam/servers/{name}'), servers)
    if read('usr/bin/SKILL.md') != (ROOT / 'skills/jam/SKILL.md').read_bytes():
        raise ValueError('Bundled agent skill differs from this release')
    generation = read('server-id').decode().strip()
    if not re.fullmatch('[a-f0-9]{64}', generation):
        raise ValueError('Invalid AppImage server generation')
    daemon_hash = hashlib.sha256(read('usr/bin/jamd')).hexdigest()
    cli_hash = hashlib.sha256(read('usr/bin/jam')).hexdigest()
    return f'Jam AppImage server x86_64\n{generation}\n{daemon_hash}\n{cli_hash}\n'.encode()


def signature(key, message):
    with tempfile.NamedTemporaryFile() as input_file:
        input_file.write(message)
        input_file.flush()
        result = subprocess.check_output(['openssl', 'pkeyutl', '-sign', '-rawin',
                                         '-inkey', str(key), '-in', input_file.name])
    if len(result) != 64:
        raise ValueError('Invalid Ed25519 signature length')
    return result


def sign_appimage(image, version, key, servers):
    receipt = signature(key, verify_appimage(image, version, servers))
    with image.open('rb+') as stream:
        # Keep the existing whole-image signature last for earlier clients.
        stream.seek(0, os.SEEK_END)
        stream.write(receipt)
        stream.seek(0)
        digest = hashlib.file_digest(stream, 'sha256').hexdigest()
        message = f'Jam AppImage x86_64\n{version}\n{digest}\n'.encode()
        stream.seek(0, os.SEEK_END)
        stream.write(signature(key, message) + b'JAMIMG01')
    with image.open('rb') as stream:
        return {'name': image.name, 'sha256': hashlib.file_digest(stream, 'sha256').hexdigest()}


def prepare(version, key):
    configured = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
    if not re.fullmatch(r'0|[1-9][0-9]*', version.split('.')[0]) or not re.fullmatch(r'(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)', version):
        raise ValueError('Release requires a stable semantic version')
    if version != configured:
        raise ValueError(f'Tag v{version} does not match Cargo version {configured}')
    output = ROOT / 'build/release'
    output.mkdir(parents=True, exist_ok=True)
    assets = []
    protocols = set()
    for arch in ('x86_64', 'aarch64'):
        source = ROOT / f'build/remote/{arch}.tar.gz'
        info = json.loads((source.parent / f'{arch}.json').read_text())
        if info['release_version'] != version or info['arch'] != arch:
            raise ValueError(f'Linux {arch} metadata does not match this release')
        with tarfile.open(source, 'r:gz') as archive:
            members = {entry.name: entry for entry in archive.getmembers()}
            if any(not entry.isfile() or '/' in entry.name or entry.name in ('.', '..') for entry in members.values()):
                raise ValueError('Unexpected server archive member')
            embedded = json.loads(archive.extractfile('manifest.json').read())
            if embedded != info:
                raise ValueError('Server archive differs from published metadata')
            for name, digest in info['files'].items():
                if name not in ('jam', 'jamd', 'SKILL.md') or hashlib.sha256(archive.extractfile(name).read()).hexdigest() != digest:
                    raise ValueError('Server archive checksum mismatch')
        protocols.add(info['protocol'])
        name = f'jam-v{version}-linux-{arch}.tar.gz'
        shutil.copyfile(source, output / name)
        assets.append({'name': name, 'platform': 'linux', 'arch': arch})
    if len(protocols) != 1:
        raise ValueError('Linux builds disagree on wire protocol')
    assets.insert(0, {'name': f'Jam-v{version}-macos-arm64.zip', 'platform': 'macos', 'arch': 'aarch64'})
    verify_macos(output / assets[0]['name'], version, ROOT / 'build/remote')
    for asset in assets:
        data = (output / asset['name']).read_bytes()
        if not data:
            raise ValueError(f'Empty release asset: {asset["name"]}')
        asset.update(sha256=hashlib.sha256(data).hexdigest(), size=len(data))
    manifest = {'schema': 1, 'version': version, 'protocol': protocols.pop(), 'min_macos': '14.0', 'assets': assets}
    public = subprocess.check_output(['openssl', 'pkey', '-in', str(key), '-pubout', '-outform', 'DER'])
    trusted = bytes.fromhex((ROOT / 'assets/update-public-key.hex').read_text().strip())
    if public != bytes.fromhex('302a300506032b6570032100') + trusted:
        raise ValueError('Release signing key does not match embedded updater trust key')
    sign(output, 'manifest', manifest, key)
    desktop_name = f'Jam-v{version}-linux-desktop-x86_64.tar.gz'
    desktop = output / desktop_name
    if desktop.is_file():
        with tarfile.open(desktop, 'r:gz') as archive:
            marker = json.load(archive.extractfile('Jam/share/jam/release.json'))
            if marker != {'version': version, 'platform': 'linux-desktop', 'arch': 'x86_64'}:
                raise ValueError('Linux desktop release marker differs from this release')
            for arch in ('aarch64', 'x86_64'):
                embedded = hashlib.file_digest(archive.extractfile(f'Jam/share/jam/servers/{arch}.tar.gz'), 'sha256').hexdigest()
                if embedded != next(a['sha256'] for a in assets if a['platform'] == 'linux' and a['arch'] == arch):
                    raise ValueError(f'Bundled {arch} server differs from the release')
        with desktop.open('rb') as file:
            asset = {'name': desktop_name, 'platform': 'linux-desktop', 'arch': 'x86_64',
                     'sha256': hashlib.file_digest(file, 'sha256').hexdigest(), 'size': desktop.stat().st_size}
        # Earlier clients reject unknown platforms in their signed asset list.
        sign(output, 'manifest-linux-desktop', {
            **manifest, 'assets': [asset] + [a for a in assets if a['platform'] == 'linux']
        }, key)
        assets = [*assets, asset]
    image = output / 'Jam-x86_64.AppImage'
    if image.is_file():
        assets = [*assets, sign_appimage(image, version, key, ROOT / 'build/remote')]
    android = output / f'Jam-v{version}-android-arm64.apk'
    if android.is_file():
        with android.open('rb') as apk:
            assets = [*assets, {'name': android.name, 'sha256': hashlib.file_digest(apk, 'sha256').hexdigest()}]
    (output / 'SHA256SUMS').write_text(''.join(f'{a["sha256"]}  {a["name"]}\n' for a in assets))

def sign(output, name, manifest, key):
    path = output / (name + '.json')
    path.write_text(json.dumps(manifest, sort_keys=True, indent=2) + '\n')
    signature = output / '.signature'
    try:
        subprocess.run(['openssl', 'pkeyutl', '-sign', '-rawin', '-inkey', str(key), '-in', str(path), '-out', str(signature)], check=True)
        data = signature.read_bytes()
        if len(data) != 64:
            raise ValueError('Invalid Ed25519 signature length')
        (output / (name + '.sig')).write_text(data.hex() + '\n')
    finally:
        signature.unlink(missing_ok=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('version', nargs='?')
    parser.add_argument('--verify-bundle', type=Path, help='Check a packaged ZIP or AppImage against the producer artifacts')
    parser.add_argument('--key', type=Path)
    args = parser.parse_args()
    if args.verify_bundle:
        version = tomllib.loads((ROOT / 'Cargo.toml').read_text())['workspace']['package']['version']
        if args.verify_bundle.suffix == '.zip':
            verify_macos(args.verify_bundle, version, ROOT / 'build/remote')
        elif args.verify_bundle.suffix == '.AppImage':
            verify_appimage(args.verify_bundle, version, ROOT / 'build/remote')
        else:
            parser.error('Expected .zip or .AppImage')
    elif not args.version:
        parser.error('A release version is required for signing')
    elif args.key:
        prepare(args.version.removeprefix('v'), args.key)
    else:
        secret = os.environ.get('JAM_RELEASE_SIGNING_KEY_PEM')
        if not secret:
            parser.error('Provide --key or JAM_RELEASE_SIGNING_KEY_PEM')
        with tempfile.TemporaryDirectory(prefix='jam-sign-') as temporary:
            key = Path(temporary) / 'key.pem'
            key.touch(mode=0o600)
            key.write_text(secret)
            prepare(args.version.removeprefix('v'), key)
