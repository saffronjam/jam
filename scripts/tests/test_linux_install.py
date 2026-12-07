import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch


scripts = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("install_linux", scripts / "install-linux.py")
installer = importlib.util.module_from_spec(spec)
with patch.object(sys, "path", [str(scripts), *sys.path]):
    spec.loader.exec_module(installer)


@unittest.skipUnless(sys.platform == "linux" and os.uname().machine == "x86_64", "x86-64 Linux desktop")
class SignedInstallTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.data = self.root / "data with spaces 10%"
        self.enterContext(patch.dict(os.environ, XDG_DATA_HOME=str(self.data)))
        self.archive = self.root / "Jam-v1.2.3-linux-desktop-x86_64.tar.gz"
        self.manifest = self.root / "manifest-linux-desktop.json"
        self.signature = self.root / "manifest-linux-desktop.sig"
        self.key = self.root / "private.pem"
        subprocess.run(["openssl", "genpkey", "-algorithm", "Ed25519", "-out", self.key], check=True)
        der = subprocess.check_output(["openssl", "pkey", "-in", self.key, "-pubout", "-outform", "DER"])
        self.public = der[-32:].hex()

    def release(self, extra=None):
        marker = {"platform": "linux-desktop", "arch": "x86_64", "version": "1.2.3"}
        files = {
            "bin/Jam": b"desktop", "bin/jam": b"cli", "bin/jamd": b"daemon",
            "share/jam/release.json": json.dumps(marker).encode(),
            "share/icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg": b"<svg/>",
        }
        with tarfile.open(self.archive, "w:gz") as tar:
            for name, data in files.items():
                member = tarfile.TarInfo("Jam/" + name)
                member.mode = 0o755 if name.startswith("bin/") else 0o644
                member.size = len(data)
                tar.addfile(member, io.BytesIO(data))
            if extra:
                tar.addfile(extra)
        asset = {"name": self.archive.name, "platform": "linux-desktop", "arch": "x86_64",
                 "size": self.archive.stat().st_size, "sha256": hashlib.sha256(self.archive.read_bytes()).hexdigest()}
        self.manifest.write_text(json.dumps({"schema": 1, "version": "1.2.3", "assets": [asset]}))
        sig = subprocess.check_output(["openssl", "pkeyutl", "-sign", "-rawin", "-inkey", self.key,
                                       "-in", self.manifest])
        self.signature.write_text(sig.hex())

    def install(self):
        return installer.install(self.archive, self.manifest, self.signature, self.public)

    def test_signed_install_registers_the_stable_path_and_preserves_existing_install(self):
        self.release()
        destination = self.install()
        launcher = self.data / "applications/dev.saffronjam.Jam.desktop"
        icon = self.data / "icons/hicolor/scalable/apps/dev.saffronjam.Jam.svg"
        self.assertIn('Exec="' + str(destination / "bin/Jam").replace("%", "%%") + '"', launcher.read_text())
        self.assertEqual(icon.read_bytes(), b"<svg/>")
        self.assertTrue(os.access(destination / "bin/Jam", os.X_OK))
        with self.assertRaises(FileExistsError):
            self.install()
        self.assertEqual((destination / "bin/jamd").read_bytes(), b"daemon")

    def test_invalid_signature_leaves_no_installation(self):
        self.release()
        self.manifest.write_bytes(self.manifest.read_bytes() + b" ")
        with self.assertRaises(subprocess.CalledProcessError):
            self.install()
        self.assertFalse((self.data / "jam/desktop").exists())

    def test_tampered_download_leaves_no_launcher(self):
        self.release()
        with self.archive.open("r+b") as file:
            file.write(b"XX")
        with self.assertRaisesRegex(ValueError, "checksum"):
            self.install()
        self.assertFalse((self.data / "applications").exists())

    def test_archive_cannot_create_links_outside_installation(self):
        link = tarfile.TarInfo("Jam/share/linked")
        link.type = tarfile.SYMTYPE
        link.linkname = str(self.root)
        self.release(link)
        with self.assertRaisesRegex(ValueError, "Unexpected archive member"):
            self.install()
        self.assertFalse((self.data / "jam/desktop").exists())
