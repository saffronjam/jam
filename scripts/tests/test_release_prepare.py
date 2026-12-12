import hashlib
import importlib.util
import io
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

SCRIPT = Path(__file__).resolve().parents[1] / 'release/prepare.py'
spec = importlib.util.spec_from_file_location('release_prepare', SCRIPT)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


@unittest.skipUnless(shutil.which('openssl'), 'OpenSSL required for release signatures')
class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.key = self.root / 'key.pem'
        subprocess.run(['openssl', 'genpkey', '-algorithm', 'Ed25519', '-out', str(self.key)], check=True, capture_output=True)
        public = subprocess.check_output(['openssl', 'pkey', '-in', str(self.key), '-pubout', '-outform', 'DER'])
        (self.root / 'assets').mkdir()
        (self.root / 'assets/update-public-key.hex').write_text(public[-32:].hex())
        (self.root / 'Cargo.toml').write_text('[workspace.package]\nversion="0.0.1"\n')
        (self.root / 'build/remote').mkdir(parents=True)
        (self.root / 'build/release').mkdir()
        for arch in ('aarch64', 'x86_64', 'macos-aarch64'):
            payload = {name: (name + arch).encode() for name in ('jam', 'jamd', 'SKILL.md')}
            manifest = {'release_version': '0.0.1', 'arch': arch, 'protocol': 'jam/test',
                        'files': {name: hashlib.sha256(data).hexdigest() for name, data in payload.items()}}
            payload['manifest.json'] = json.dumps(manifest).encode()
            (self.root / f'build/remote/{arch}.json').write_text(json.dumps(manifest))
            with tarfile.open(self.root / f'build/remote/{arch}.tar.gz', 'w:gz') as archive:
                for name, data in payload.items():
                    item = tarfile.TarInfo(name)
                    item.size = len(data)
                    archive.addfile(item, io.BytesIO(data))
        self.zip = self.root / 'build/release/Jam-v0.0.1-macos-arm64.zip'
        with zipfile.ZipFile(self.zip, 'w') as archive:
            archive.writestr('Jam.app/Contents/Resources/release.json', json.dumps(
                {'version': '0.0.1', 'platform': 'macos', 'arch': 'aarch64'}))
            for payload in (self.root / 'build/remote').iterdir():
                archive.write(payload, 'Jam.app/Contents/Resources/remote/' + payload.name)

    def prepare(self, version='0.0.1'):
        with patch.object(module, 'ROOT', self.root):
            module.prepare(version, self.key)

    def test_manifest_matches_verified_artifacts_and_signature(self):
        self.prepare()
        output = self.root / 'build/release'
        manifest = json.loads((output / 'manifest.json').read_text())
        self.assertEqual(len(manifest['assets']), 3)
        for asset in manifest['assets']:
            data = (output / asset['name']).read_bytes()
            self.assertEqual(asset['sha256'], hashlib.sha256(data).hexdigest())
            self.assertEqual(asset['size'], len(data))
        signature = output / 'signature.bin'
        signature.write_bytes(bytes.fromhex((output / 'manifest.sig').read_text().strip()))
        pub = output / 'public.pem'
        subprocess.run(['openssl', 'pkey', '-in', str(self.key), '-pubout', '-out', str(pub)], check=True)
        subprocess.run(['openssl', 'pkeyutl', '-verify', '-rawin', '-pubin', '-inkey', str(pub),
                        '-in', str(output / 'manifest.json'), '-sigfile', str(signature)], check=True, capture_output=True)
        (output / 'manifest.json').write_text('{}')
        result = subprocess.run(['openssl', 'pkeyutl', '-verify', '-rawin', '-pubin', '-inkey', str(pub),
                                 '-in', str(output / 'manifest.json'), '-sigfile', str(signature)], capture_output=True)
        self.assertNotEqual(result.returncode, 0)

    def test_appimage_provenance_receipt_is_covered_by_the_legacy_image_signature(self):
        image = self.root / 'Jam-x86_64.AppImage'
        image.write_bytes(b'fixture AppImage')
        receipt_message = b'Jam AppImage server x86_64\n' + (b'a' * 64 + b'\n') * 3
        with patch.object(module, 'verify_appimage', return_value=receipt_message):
            asset = module.sign_appimage(image, '0.0.1', self.key, self.root / 'build/remote')
        data = image.read_bytes()
        self.assertEqual(asset['sha256'], hashlib.sha256(data).hexdigest())
        self.assertEqual(data[-8:], b'JAMIMG01')
        digest = hashlib.sha256(data[:-72]).hexdigest()
        image_message = f'Jam AppImage x86_64\n0.0.1\n{digest}\n'.encode()
        for signature, message in [(data[-136:-72], receipt_message), (data[-72:-8], image_message)]:
            (self.root / 'sig').write_bytes(signature)
            (self.root / 'message').write_bytes(message)
            subprocess.run(['openssl', 'pkeyutl', '-verify', '-rawin', '-inkey', self.key,
                            '-sigfile', self.root / 'sig', '-in', self.root / 'message'],
                           check=True, capture_output=True)

    def test_wrong_trust_key_refuses_signing(self):
        (self.root / 'assets/update-public-key.hex').write_text('00' * 32)
        with self.assertRaisesRegex(ValueError, 'trust key'):
            self.prepare()
        self.assertFalse((self.root / 'build/release/manifest.sig').exists())

    def test_android_download_has_a_checksum_outside_the_desktop_manifest(self):
        output = self.root / 'build/release'
        apk = output / 'Jam-v0.0.1-android-arm64.apk'
        apk.write_bytes(b'android release fixture')
        self.prepare()
        checksum = hashlib.sha256(apk.read_bytes()).hexdigest()
        self.assertIn(f'{checksum}  {apk.name}', (output / 'SHA256SUMS').read_text().splitlines())
        assets = json.loads((output / 'manifest.json').read_text())['assets']
        self.assertNotIn(apk.name, [asset['name'] for asset in assets])

    def test_tag_and_payload_versions_must_match(self):
        with self.assertRaisesRegex(ValueError, 'Cargo version'):
            self.prepare('0.0.2')
        metadata = self.root / 'build/remote/aarch64.json'
        data = json.loads(metadata.read_text())
        data['release_version'] = '0.0.2'
        metadata.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, 'metadata'):
            self.prepare()

    def test_modified_archive_cannot_be_signed(self):
        metadata = self.root / 'build/remote/aarch64.json'
        data = json.loads(metadata.read_text())
        data['files']['jam'] = '00' * 32
        metadata.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, 'differs'):
            self.prepare()

    def test_macos_zip_must_contain_the_producer_archive(self):
        (self.root / 'build/remote/macos-aarch64.tar.gz').write_bytes(b'different build')
        with self.assertRaisesRegex(ValueError, 'bundled server macos-aarch64'):
            self.prepare()

    def test_bundled_linux_payload_must_match_the_download(self):
        # The archive is valid on its own but does not contain what the app would install.
        remote = self.root / 'build/remote/x86_64.tar.gz'
        with tarfile.open(remote) as archive:
            members = [(member, archive.extractfile(member).read()) for member in archive]
        with tarfile.open(remote, 'w:gz', compresslevel=0) as archive:
            for member, data in members:
                archive.addfile(member, io.BytesIO(data))
        with self.assertRaisesRegex(ValueError, 'bundled.*x86_64'):
            self.prepare()
        self.assertFalse((self.root / 'build/release/manifest.sig').exists())

    def test_wrong_app_bundle_is_rejected(self):
        with zipfile.ZipFile(self.zip, 'w') as archive:
            archive.writestr('Jam.app/Contents/Resources/release.json', json.dumps(
                {'version': '0.0.2', 'platform': 'macos', 'arch': 'aarch64'}))
        with self.assertRaisesRegex(ValueError, 'marker'):
            self.prepare()

    def linux_desktop(self, wrong_server=False):
        output = self.root / 'build/release'
        marker = {'platform': 'linux-desktop', 'version': '0.0.1', 'arch': 'x86_64'}
        with tarfile.open(output / 'Jam-v0.0.1-linux-desktop-x86_64.tar.gz', 'w:gz') as archive:
            files = {'release.json': json.dumps(marker).encode()}
            for arch in ('x86_64', 'aarch64'):
                files[f'servers/{arch}.tar.gz'] = (self.root / f'build/remote/{arch}.tar.gz').read_bytes()
            if wrong_server:
                files['servers/x86_64.tar.gz'] = files['servers/aarch64.tar.gz']
            for name, data in files.items():
                member = tarfile.TarInfo('Jam/share/jam/' + name)
                member.size = len(data)
                archive.addfile(member, io.BytesIO(data))

    def test_linux_desktop_has_its_own_authenticated_manifest(self):
        self.linux_desktop()
        self.prepare()
        output = self.root / 'build/release'
        names = [path.name.casefold() for path in output.iterdir()]
        self.assertEqual(len(names), len(set(names)), 'Release files must coexist on macOS')
        signed = output / 'manifest-linux-desktop.json'
        assets = json.loads(signed.read_text())['assets']
        self.assertCountEqual([a['platform'] for a in assets], ['linux-desktop', 'linux', 'linux'])
        for asset in assets:
            with (output / asset['name']).open('rb') as file:
                self.assertEqual(hashlib.file_digest(file, 'sha256').hexdigest(), asset['sha256'])
        legacy = json.loads((output / 'manifest.json').read_text())
        self.assertNotIn('linux-desktop', [a['platform'] for a in legacy['assets']])
        signature = output / 'desktop.sig'
        signature.write_bytes(bytes.fromhex((output / 'manifest-linux-desktop.sig').read_text()))
        subprocess.run(['openssl', 'pkeyutl', '-verify', '-rawin', '-inkey', self.key,
                        '-in', signed, '-sigfile', signature], check=True, capture_output=True)

    def test_linux_desktop_rejects_a_different_bundled_server(self):
        self.linux_desktop(wrong_server=True)
        with self.assertRaisesRegex(ValueError, 'Bundled x86_64'):
            self.prepare()
        self.assertFalse((self.root / 'build/release/manifest-linux-desktop.sig').exists())
