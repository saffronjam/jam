import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / 'macos_toolchain.py'
BUILD_SCRIPT = SCRIPT.parent / 'release/build-macos.sh'
spec = importlib.util.spec_from_file_location('macos_toolchain', SCRIPT)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

EXPECTED = {'xcode': '26.5', 'sdk': '26.5', 'deployment_target': '14.0'}


def metadata(sdk='26.5', minimum='14.0', platform='MACOS'):
    return f'''example.app/Contents/MacOS/Example:
Load command 11
      cmd LC_BUILD_VERSION
  cmdsize 32
 platform {platform}
    minos {minimum}
      sdk {sdk}
   ntools 1
     tool LD
  version 1267.0
'''


class ToolchainTests(unittest.TestCase):
    def setUp(self):
        patcher = patch.object(module, 'policy', return_value=EXPECTED)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_clt_sdk_is_accepted_and_deployment_target_is_preserved(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(
                module, 'output', side_effect=['26.5', '/Library/Developer/SDKs/MacOSX26.5.sdk']):
            env = module.build_environment()
        self.assertEqual(env['SDKROOT'], '/Library/Developer/SDKs/MacOSX26.5.sdk')
        self.assertEqual(env['MACOSX_DEPLOYMENT_TARGET'], '14.0')
        self.assertNotIn('DEVELOPER_DIR', env)

    def test_newer_default_discovers_the_installed_pinned_sdk(self):
        path = '/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk'
        with patch.dict(os.environ, {}, clear=True), patch.object(
                module, 'output', side_effect=['27.2', '26.5', path]) as run:
            env = module.build_environment()
        self.assertEqual(run.call_args_list[1].args, ('xcrun', '--sdk', 'macosx26.5', '--show-sdk-version'))
        self.assertEqual(run.call_args_list[2].args, ('xcrun', '--sdk', 'macosx26.5', '--show-sdk-path'))
        self.assertEqual(env['SDKROOT'], path)
        self.assertEqual(env['JAM_MACOS_SDK_VERSION'], '26.5')
        self.assertEqual(env['MACOSX_DEPLOYMENT_TARGET'], '14.0')
        self.assertNotIn('DEVELOPER_DIR', env)

    def test_swift_test_runner_compiles_against_the_verified_sdk(self):
        spec = importlib.util.spec_from_file_location('jam_test_runner', SCRIPT.with_name('test.py'))
        runner = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(runner)
        env = {'SDKROOT': '/pinned-sdk', 'MACOSX_DEPLOYMENT_TARGET': '14.0'}
        with patch.dict('sys.modules', macos_toolchain=module), \
                patch.object(module, 'build_environment', return_value=env), \
                patch.object(subprocess, 'run') as run:
            runner.compile_swift('suite.swift', '-o', 'runner')
        run.assert_called_once_with(
            ['xcrun', 'swiftc', '-sdk', '/pinned-sdk', '-Onone', '-whole-module-optimization',
             'suite.swift', '-o', 'runner'], cwd=runner.ROOT, env=env, check=True)

    def test_named_sdk_is_verified_before_linking(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(
                module, 'output', side_effect=['27.2', '26.4']):
            with self.assertRaisesRegex(ValueError, 'requires macOS SDK 26.5.*26.4'):
                module.build_environment()

    def test_missing_local_sdk_keeps_the_install_hint(self):
        missing = subprocess.CalledProcessError(1, ['xcrun'])
        with patch.dict(os.environ, {}, clear=True), patch.object(
                module, 'output', side_effect=['27.2', missing]):
            with self.assertRaisesRegex(ValueError, 'requires macOS SDK 26.5.*27.2'):
                module.build_environment()

    def test_ci_rejects_an_unexpected_sdk_even_if_another_is_installed(self):
        with patch.object(Path, 'is_dir', return_value=True), patch.object(
                module, 'output', side_effect=['Xcode 26.5', '27.2']) as run:
            with self.assertRaisesRegex(ValueError, 'requires macOS SDK 26.5'):
                module.build_environment(github_actions=True)
        self.assertEqual(run.call_count, 2)

    def test_legacy_sdk_is_rejected_before_building(self):
        with patch.dict(os.environ, {}, clear=True), patch.object(module, 'output', return_value='15.5'):
            with self.assertRaisesRegex(ValueError, 'requires macOS SDK 26.5'):
                module.build_environment()

    def test_explicit_sdk_override_is_checked(self):
        with patch.dict(os.environ, {'SDKROOT': '/old-sdk'}, clear=True), patch.object(
                module, 'output', return_value='15.5') as run:
            with self.assertRaises(ValueError):
                module.build_environment()
        run.assert_called_once_with('xcrun', '--sdk', '/old-sdk', '--show-sdk-version', env={'SDKROOT': '/old-sdk'})

    def test_ci_selects_pinned_xcode_instead_of_runner_defaults(self):
        with patch.dict(os.environ, {'DEVELOPER_DIR': '/old-xcode', 'SDKROOT': '/old-sdk'}, clear=True), \
                patch.object(Path, 'is_dir', return_value=True), patch.object(
                    module, 'output', side_effect=['Xcode 26.5\nBuild version 17F42', '26.5', '/new-sdk']) as run:
            env = module.build_environment(github_actions=True)
        self.assertEqual(env['DEVELOPER_DIR'], '/Applications/Xcode_26.5.app/Contents/Developer')
        self.assertEqual(env['SDKROOT'], '/new-sdk')
        self.assertEqual(env['JAM_MACOS_SDK_VERSION'], '26.5')
        self.assertEqual(env['MACOSX_DEPLOYMENT_TARGET'], '14.0')
        self.assertEqual(run.call_args_list[1].args, ('xcrun', '--sdk', 'macosx', '--show-sdk-version'))

    def test_missing_pinned_xcode_is_an_error(self):
        with patch.object(Path, 'is_dir', return_value=False), patch.object(module, 'output') as run:
            with self.assertRaisesRegex(ValueError, 'Pinned Xcode is missing'):
                module.build_environment(github_actions=True)
        run.assert_not_called()

    def test_matching_app_build_is_accepted(self):
        module.verify_build_metadata(metadata())
        module.verify_build_metadata(metadata(sdk='26.5.0', minimum='14.0.0'))

    def test_stale_app_is_rejected_even_with_new_toolchain(self):
        with self.assertRaisesRegex(ValueError, 'App build mismatch'):
            module.verify_build_metadata(metadata(sdk='15.5'))

    def test_raising_minimum_os_is_rejected(self):
        with self.assertRaisesRegex(ValueError, 'minimum 26.0'):
            module.verify_build_metadata(metadata(minimum='26.0'))

    def test_every_architecture_must_match(self):
        with self.assertRaises(ValueError):
            module.verify_build_metadata(metadata() + metadata(sdk='15.5'))

    def test_missing_or_wrong_platform_metadata_is_rejected(self):
        for value in ('', 'sdk 26.5', metadata(platform='IOS')):
            with self.subTest(value=value), self.assertRaises(ValueError):
                module.verify_build_metadata(value)

    def test_release_builder_preserves_fixture_flags_through_toolchain_selection(self):
        with tempfile.TemporaryDirectory(prefix='jam-build-arguments-') as directory:
            root = Path(directory)
            (root / 'scripts/release').mkdir(parents=True)
            shutil.copyfile(BUILD_SCRIPT, root / 'scripts/release/build-macos.sh')
            (root / 'scripts/bootstrap.py').write_text('pass\n')
            # Re-enter the real shell builder, without selecting a host SDK.
            (root / 'scripts/macos_toolchain.py').write_text(
                'import os, sys\n'
                'assert sys.argv[1] == "--"\n'
                'os.execvp(sys.argv[2], sys.argv[2:])\n')
            binaries = root / 'bin'
            binaries.mkdir()
            cargo = binaries / 'cargo'
            cargo.write_text(
                '#!/usr/bin/env python3\n'
                'import json, os, pathlib, sys\n'
                'pathlib.Path(os.environ["BUILD_ARGUMENTS_LOG"]).write_text('
                'json.dumps(sys.argv[1:]))\n'
                'sys.exit(37)\n')
            cargo.chmod(0o700)
            log = root / 'arguments.json'
            env = dict(os.environ, HOME=str(root), PATH=f'{binaries}:{os.environ["PATH"]}',
                       SDKROOT=directory, MACOSX_DEPLOYMENT_TARGET='14.0',
                       BUILD_ARGUMENTS_LOG=str(log))
            for arguments, features in (
                ([], []),
                (['--compile-only'], []),
                (['--fixture-services'], ['--features', 'jam-core/fixture-services']),
            ):
                with self.subTest(arguments=arguments):
                    log.unlink(missing_ok=True)
                    result = subprocess.run(
                        ['bash', str(root / 'scripts/release/build-macos.sh'), *arguments],
                        env=env, capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 37, result.stderr)
                    self.assertEqual(json.loads(log.read_text()),
                                     ['build', '--release', '--workspace', '--locked', '--lib', '--bins',
                                      '--example', 'snapshot_fixture', *features])

    def test_fixture_compilers_overlap_and_both_must_succeed_before_linking(self):
        with tempfile.TemporaryDirectory(prefix='jam-compile-') as directory:
            root = Path(directory)
            (root / 'scripts/release').mkdir(parents=True)
            script = root / 'scripts/release/build-macos.sh'
            shutil.copyfile(BUILD_SCRIPT, script)
            for name in ('bootstrap.py', 'release/notices.py', 'package-macos.py'):
                (root / 'scripts' / name).touch()
            # Each compiler must start while the other one is running. A
            # failed build must never reach the linker or publish a stale object.
            binaries = root / 'bin'
            binaries.mkdir()
            for name in ('cargo', 'xcrun'):
                tool = binaries / name
                tool.write_text("""#!/usr/bin/env python3
from pathlib import Path
import os, sys, time
args = sys.argv[1:]
if args[0] == '--sdk':
    print('26.5')
elif args[0] == 'swiftc' and '-emit-object' not in args:
    assert Path('rust.done').exists() and Path(args[args.index('-L') - 1]).is_file()
    Path('linked').touch()
else:
    rust = args[0] == 'build'
    name, peer = ('rust', 'swift') if rust else ('swift', 'rust')
    Path(name).touch()
    deadline = time.monotonic() + 2
    while not Path(peer).exists():
        if time.monotonic() >= deadline:
            sys.exit(71)
        time.sleep(0.01)
    if os.environ['FAIL'] == name:
        sys.exit(38)
    if rust:
        Path('rust.done').touch()
    else:
        Path(args[args.index('-o') + 1]).touch()
""")
                tool.chmod(0o700)
            for failure in ('rust', 'swift', ''):
                with self.subTest(failure=failure):
                    for name in ('rust', 'swift', 'rust.done', 'linked'):
                        (root / name).unlink(missing_ok=True)
                    env = dict(os.environ, HOME=directory, PATH=f'{binaries}:{os.environ["PATH"]}',
                               SDKROOT=directory, MACOSX_DEPLOYMENT_TARGET='14.0', FAIL=failure,
                               JAM_FIXTURE_SWIFT_DIR=str(root / ('object-' + failure)))
                    result = subprocess.run(
                        ['bash', str(script), '--toolchain-selected', '--compile-only', '--fixture-services'],
                        env=env, capture_output=True, text=True, timeout=10)
                    self.assertEqual(result.returncode, 38 if failure else 0, result.stderr)
                    self.assertEqual((root / 'linked').exists(), not failure)
