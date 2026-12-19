#!/usr/bin/env python3
"""Run Jam's tests. Live remote tests require an explicit remote name."""
import argparse
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent


def run(*args):
    subprocess.run(args, cwd=ROOT, check=True)


def native_results(result):
    print(result.stdout, end='', flush=True)
    result.check_returncode()
    sys.path.insert(0, str(ROOT / "e2e"))
    from jam_e2e.coverage import native_cases
    expected = native_cases()
    actual = re.findall(r"^Passed ([A-Z]+-\d+)$", result.stdout, re.MULTILINE)
    if not expected or sorted(actual) != sorted(expected):
        raise RuntimeError(f"Missing or duplicate native cases: {actual}, expected {expected}")


def linux_native():
    command = ["bash", "scripts/build-linux-desktop", "--test"]
    native_results(subprocess.run(command, cwd=ROOT, text=True, stdout=subprocess.PIPE,
                                    env=dict(os.environ, GSETTINGS_BACKEND="memory")))


def compile_swift(*args):
    from macos_toolchain import build_environment
    env = build_environment()
    subprocess.run(['xcrun', 'swiftc', '-sdk', env['SDKROOT'], '-Onone', '-whole-module-optimization',
                    *args], cwd=ROOT, env=env, check=True)


def macos_tests():
    tests = sorted((ROOT / 'apps/macos/Tests/JamTests').glob('*Tests.swift'))
    if not tests:
        raise RuntimeError('No macOS tests discovered')
    names = [path.stem for path in tests]
    if any(not re.fullmatch(r'[A-Za-z_][A-Za-z0-9_]*', name) for name in names):
        raise RuntimeError('Invalid Swift test suite name')
    sources = ROOT / 'apps/macos/Sources/Jam'
    dependencies = [
        'LaunchDirectory.swift', 'WindowPlacement.swift', 'SplitLayout.swift', 'Node.swift', 'RequestRouting.swift',
        'AppUpgradeState.swift',
        'PaneLayout.swift', 'ReorderSession.swift', 'WorkspaceCell.swift',
        'GitSummaryValue.swift', 'WorkspaceSelection.swift', 'WorkspaceName.swift', 'WarningToast.swift',
        'WorkspaceCreation.swift',
        'SidebarUpdates.swift',
        'TerminalCachePolicy.swift',
        'WorktreeChoices.swift',
        'ServerStatus.swift',
        'UsageState.swift', 'AgentModelSettings.swift',
        'JamContextMenu.swift', 'NativeContextMenus.swift', 'TerminalAppearance.swift', 'JamDefaults.swift',
    ]
    # Command Line Tools do not ship XCTest/Testing. Compile all existing
    # assertion suites into one discovered runner with assertions enabled.
    with tempfile.TemporaryDirectory(prefix='jam-tests-') as temporary:
        runner = Path(temporary) / 'TestRunner.swift'
        calls = '\n'.join(f'    try {name}.run()' for name in names)
        runner.write_text(
            'import AppKit\n@main struct TestRunner {\n'
            '  static func main() throws {\n'
            '    NSApplication.shared.setActivationPolicy(.prohibited)\n' + calls + '\n  }\n}\n'
        )
        executable = Path(temporary) / 'jam-tests'
        compile_swift(*(str(sources / name) for name in dependencies),
                      *(str(path) for path in tests), str(runner), '-o', str(executable))
        run(str(executable))


def macos_ui_tests(suites=('--sidebar-only', '--header-only', '--controls-only',
                           '--workspace-only', '--previews-only')):
    run('cargo', 'build', '--locked', '-p', 'jam-native', '-p', 'jam')
    sources = ROOT / 'apps/macos/Sources/Jam'
    with tempfile.TemporaryDirectory(prefix='jam-ui-', dir='/tmp') as temporary:
        directory = Path(temporary)
        module = directory / 'module.modulemap'
        module.write_text('module CJam { header "' + str(
            ROOT / 'apps/macos/Sources/CJam/include/jam.h') + '" export * }\n')
        app = directory / 'Jam.swift'
        app.write_text((sources / 'Jam.swift').read_text().replace(
            '@main struct JamApp', 'struct JamApp', 1))
        executable = directory / 'terminal-tests'
        frameworks = ['Metal', 'QuartzCore', 'CoreGraphics', 'CoreText', 'Security', 'SystemConfiguration']
        compile_swift('-I', str(directory),
                      '-L', str(ROOT / 'target/debug'), '-ljam_native', '-lc++',
                      *(flag for name in frameworks for flag in ('-framework', name)),
                      *(str(path) for path in sorted(sources.glob('*.swift')) if path.name != 'Jam.swift'),
                      str(app), *(str(path) for path in sorted((ROOT / 'apps/macos/Tests/JamUITests').glob('*.swift'))),
                      '-o', str(executable))
        # Keep login/profile customizations out of terminal lifecycle tests.
        claude = directory / 'claude'
        claude.write_text(r"""#!/bin/sh
set -eu
while [ "$#" -gt 1 ]; do
    if [ "$1" = "--session-id" ]; then
        transcripts="$CLAUDE_CONFIG_DIR/projects/fixture"
        mkdir -p "$transcripts"
        printf '{"sessionId":"%s"}\n' "$2" > "$transcripts/$2.jsonl"
        break
    fi
    shift
done
printf '\nJam fixture agent ready\n'
exec /bin/cat
""")
        claude.chmod(0o700)
        foreground = directory / 'foreground'
        foreground.mkdir()
        run('rustc', str(ROOT / 'crates/jam/tests/fixtures/foreground_provider.rs'),
            '-o', str(foreground / 'claude'))
        for suite in suites:
            started = time.monotonic()
            with tempfile.TemporaryDirectory(prefix='jam-ui-case-', dir='/tmp') as fixture:
                run_macos_ui_suite(executable, directory, Path(fixture), suite)
            print(f'{suite} passed in {time.monotonic() - started:.1f}s', flush=True)


def run_macos_ui_suite(executable, tools, fixture, suite):
    state = fixture / 'state'
    state.mkdir(mode=0o700)
    socket = fixture / 'socket'
    (fixture / '.bash_profile').write_text("PS1='jam-test> '\n")
    env = dict(os.environ, JAM_SOCKET=str(socket), JAM_STATE_DIR=str(state), SHELL='/bin/bash', HOME=str(fixture),
               JAM_DAEMON=str(ROOT / 'target/debug/jamd'),
               JAM_FIXTURE_FOREGROUND_CLAUDE=str(tools / 'foreground/claude'),
               PATH=f'{tools}{os.pathsep}{os.environ["PATH"]}',
               XDG_CONFIG_HOME=str(fixture / 'config'),
               JAM_DEFAULTS_SUITE='dev.saffronjam.fixture.' + fixture.name)
    # Usage discovery can include configured logins without a running agent.
    # Use fixture-owned profile directories for every provider.
    env.update(CODEX_HOME=str(fixture / 'codex'), CLAUDE_CONFIG_DIR=str(fixture / 'claude-home'),
               CLAUDE_SECURESTORAGE_CONFIG_DIR=str(fixture / 'claude-home'))
    env.pop('CLAUDE_CODE_OAUTH_TOKEN', None)
    daemon = subprocess.Popen([str(ROOT / 'target/debug/jamd')], env=env)
    try:
        deadline = time.monotonic() + 10
        while not socket.exists():
            if daemon.poll() is not None or time.monotonic() >= deadline:
                raise RuntimeError('Test daemon did not start')
            time.sleep(0.01)
        command = [str(executable), '--preview', suite]
        if suite == '--controls-only':
            native_results(subprocess.run(command, cwd=ROOT, env=env, text=True,
                                            stdout=subprocess.PIPE, timeout=40))
        else:
            subprocess.run(command, cwd=ROOT, env=env, check=True, timeout=40)
    finally:
        # A lifecycle test may have replaced the original daemon process.
        # Stop whichever instance now owns this private fixture socket.
        try:
            subprocess.run([str(ROOT / 'target/debug/jam'), 'daemon', 'stop'],
                           env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                           timeout=5, check=False)
        except subprocess.TimeoutExpired:
            pass
        daemon.terminate()
        try:
            daemon.wait(timeout=5)
        except subprocess.TimeoutExpired:
            daemon.kill()
            daemon.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', nargs='?', choices=['all', 'core', 'remote', 'mac-ssh', 'native', 'desktop'], default='all')
    parser.add_argument('remote', nargs='?', default='')
    args = parser.parse_args()
    if args.mode == 'native':
        if args.remote:
            parser.error('Use just verify ID for focused tests')
        if platform.system() == 'Darwin':
            macos_ui_tests()
        elif platform.system() == 'Linux':
            linux_native()
        else:
            parser.error('Native tests require Linux or macOS')
        return
    if args.mode == 'desktop':
        if args.remote:
            parser.error('Use just verify ID for focused tests')
        from verify import desktop
        desktop([])
        return
    if args.mode == 'mac-ssh':
        if platform.system() != 'Darwin' or platform.machine() != 'arm64' or args.remote:
            parser.error('mac-ssh uses an isolated Apple Silicon Mac loopback fixture')
        run('python3', 'scripts/tests/machine_ssh.py')
        return
    if args.mode == 'remote':
        if not args.remote:
            parser.error('remote mode requires a saved remote name')
        run('cargo', 'build', '--locked', '-p', 'jam', '--bin', 'jam')
        run('python3', 'scripts/remote-smoke.py', args.remote)
        return
    if args.remote:
        parser.error('a remote name is only valid in remote mode')
    # Coordination unit tests use the server's saved policy. Keep the developer's
    # configured worker limit and provider choices outside this test run.
    with tempfile.TemporaryDirectory(prefix='jam-test-policy-') as policy:
        env = dict(os.environ, JAM_STATE_DIR=policy, XDG_CONFIG_HOME=str(Path(policy) / 'config'))
        packages = ['--workspace'] if args.mode == 'all' else ['-p', 'jam-core', '-p', 'jam-client', '-p', 'jam']
        subprocess.run(['cargo', 'test', '--locked', *packages], cwd=ROOT, env=env, check=True)
    run('python3', '-m', 'unittest', 'discover', '-s', 'scripts/tests', '-v')
    if platform.system() == 'Darwin':
        macos_tests()
    cache = ROOT / '.cache'
    cache.mkdir(exist_ok=True)
    fixture = cache / 'local.snapshot'
    run('cargo', 'run', '--locked', '-p', 'jam-core', '--example', 'snapshot_fixture', '--', 'write', str(fixture))
    for path in [fixture, *sorted((ROOT / 'build/remote').glob('*.snapshot'))]:
        run('cargo', 'run', '--locked', '-p', 'jam-core', '--example', 'snapshot_fixture', '--', 'verify', str(path))


if __name__ == '__main__':
    main()
