import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts import build_macos_swift as build


class MacSwiftBuildTests(unittest.TestCase):
    def test_only_affected_standalone_toolchains_bypass_swift_build(self):
        clt = Path('/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk')
        xcode = Path('/Applications/Xcode.app/Contents/Developer/Platforms/MacOSX.platform/'
                     'Developer/SDKs/MacOSX26.5.sdk')
        swift = 'Apple Swift version 6.4.2 (swiftlang-6.4.2.1.9)'
        self.assertTrue(build.needs_clt_workaround(clt, swift))
        self.assertFalse(build.needs_clt_workaround(xcode, swift))
        self.assertFalse(build.needs_clt_workaround(clt, 'Apple Swift version 6.3.1'))
        self.assertFalse(build.needs_clt_workaround(clt, 'Apple Swift version 6.5'))

    def test_clt_links_current_sources_and_rust_archive_with_pinned_versions(self):
        with tempfile.TemporaryDirectory() as tmp:
            package = Path(tmp) / 'mac app'
            sources = package / 'Sources/Jam'
            sources.mkdir(parents=True)
            for name in ['A.swift', 'B.swift']:
                (sources / name).touch()
            env = dict(JAM_NATIVE_LIB_DIR=tmp, MACOSX_DEPLOYMENT_TARGET='14.0',
                       JAM_MACOS_SDK_VERSION='26.5')
            for profile in ('debug', 'release'):
                with self.subTest(profile=profile), patch.dict(os.environ, env), \
                        patch.object(build, 'PACKAGE', package), patch.object(build.subprocess, 'run') as run:
                    build.build_clt(Path('/pinned-sdk'), profile)
                    compile_call, link_call = run.call_args_list
                    for call in run.call_args_list:
                        self.assertTrue(call.kwargs['check'])
                        self.assertIn('/pinned-sdk', call.args[0])
                    compiler, linker = compile_call.args[0], link_call.args[0]
                    self.assertIn(Path(tmp) / 'libjam_native.a', linker)
                    self.assertEqual(linker[-1], package / '.build' / profile / 'Jam')
                    self.assertEqual(linker[-6:-2], ['-Xlinker', '14.0', '-Xlinker', '26.5'])
                    if profile == 'debug':
                        self.assertIn('-incremental', compiler)
                        mapping = json.loads(Path(compiler[compiler.index('-output-file-map') + 1]).read_text())
                        for source in sources.glob('*.swift'):
                            self.assertIn(Path(mapping[str(source)]['object']), linker)
                    else:
                        self.assertIn('-O', compiler)
                        self.assertIn(compiler[compiler.index('-o') + 1], map(str, linker))
