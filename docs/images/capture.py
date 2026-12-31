#!/usr/bin/env python3
"""Regenerate the README hero on macOS with just build && python3 docs/images/capture.py.

Use a 2× display with 1480 × 860 usable points on macOS 14.4 or newer. The
default uses a private Jam daemon, scripted terminal output, sample workspace
data and a local HTML preview. No accounts or network connections are needed.
Use --live for the original two-agent demo, which makes paid inference requests
using existing Claude and Codex authentication in a disposable Git worktree.
"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import plistlib
import shlex
import shutil
import struct
import subprocess
import tempfile
import time
import uuid

import hero

ROOT = Path(__file__).resolve().parents[2]


def run(*command, **kwargs):
    return subprocess.run(command, check=True, text=True, **kwargs)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--app', type=Path, default=ROOT / 'build/Jam.app')
    parser.add_argument('--output', type=Path, default=Path(__file__).with_name('hero.png'))
    parser.add_argument('--timeout', type=float, default=180, help='Demo preparation deadline in seconds')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--fixture-only', action='store_true', help='Offline README demo (default)')
    mode.add_argument('--live', action='store_true', help='Run the live Claude and Codex example')
    args = parser.parse_args()
    if not args.app.is_dir():
        raise SystemExit('Build Jam first with just build, or pass --app')
    if args.timeout <= 0:
        raise SystemExit('--timeout must be positive')
    if args.live:
        for name in ('claude', 'codex'):
            if not shutil.which(name):
                raise SystemExit(name + ' is required for the live documentation demo')
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='jam-demo-', dir='/tmp') as temporary:
        directory = Path(temporary).resolve()
        captured = directory / 'hero.png'
        app = directory / 'Jam Demo.app'
        shutil.copytree(args.app, app, symlinks=True)
        plist = app / 'Contents/Info.plist'
        data = plistlib.loads(plist.read_bytes())
        data['CFBundleIdentifier'] = 'dev.saffronjam.documentation-demo'
        plist.write_bytes(plistlib.dumps(data))
        run('codesign', '--force', '--sign', '-', str(app))
        run('codesign', '--verify', '--deep', '--strict', str(app))
        state_directory = directory / 'state'
        state_directory.mkdir(mode=0o700)
        profile = dict(JAM_SOCKET=str(directory / 'socket'), JAM_STATE_DIR=str(state_directory),
                       XDG_CONFIG_HOME=str(directory / 'config'), JAM_CAPTURE_ISOLATED='1',
                       JAM_DEFAULTS_SUITE='dev.saffronjam.fixture.capture.' + uuid.uuid4().hex)
        env = dict(profile, PATH='/usr/bin:/bin', HOME=temporary, CFFIXED_USER_HOME=temporary,
                   TMPDIR=temporary, XDG_RUNTIME_DIR=temporary, LANG='en_US.UTF-8',
                   GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM='1')
        try:
            if args.live:
                daemon_env = dict(os.environ, **profile)
                for name in ('JAM_PANE_ID', 'JAM_WORKSPACE_ID', 'JAM_AGENT_ID', 'JAM_COORDINATOR_ID'):
                    daemon_env.pop(name, None)
                prepare_agent_tools(directory, daemon_env)
            else:
                daemon_env = dict(env, SHELL=str(hero.prepare_shell(directory)))
            with private_daemon(directory, app, daemon_env, args.timeout) as (jam, wait):
                prepare = prepare_agents if args.live else hero.prepare
                snapshot = state_directory / 'capture.json'
                snapshot.write_text(json.dumps(prepare(directory, jam, wait)))
                options = [] if args.live else ['-workspaceSidebarWidth', '264']
                run(app / 'Contents/MacOS/Jam', '--preview', '--capture-demo', captured,
                    '--capture-state', snapshot, '-AppleLanguages', '(en)', '-AppleLocale', 'en_US',
                    '-ApplePersistenceIgnoreState', 'YES', *options, cwd=directory, env=env, timeout=35)
            publish(captured, output, (2400, 1520) if args.live else (2960, 1720))
        finally:
            # Remove only this invocation's temporary preference suite.
            subprocess.run(['defaults', 'delete', env['JAM_DEFAULTS_SUITE']],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
    print(output)


def publish(captured, output, expected):
    if not captured.is_file():
        raise SystemExit('Jam did not produce a screenshot. Check the capture diagnostics above.')
    data = captured.read_bytes()
    if (len(data) < 1024 or data[:16] != b'\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR'
            or struct.unpack('>II', data[16:24]) != expected or data[-8:] != b'IEND\xaeB`\x82'):
        raise SystemExit(f'Expected a complete {expected[0]} × {expected[1]} PNG. Rebuild with just build.')
    # Stage beside the output so the replacement stays atomic across filesystems.
    with tempfile.TemporaryDirectory(dir=output.parent) as stage:
        staged = Path(stage) / output.name
        staged.write_bytes(data)
        staged.replace(output)


@contextmanager
def private_daemon(directory, app, env, timeout):
    cli = app / 'Contents/Resources/bin/jam'
    with (directory / 'daemon.log').open('w') as log:
        daemon = subprocess.Popen([app / 'Contents/MacOS/jamd'], env=env, cwd=directory,
                                  stdout=log, stderr=subprocess.STDOUT, start_new_session=True)
    deadline = time.monotonic() + timeout

    def jam(*args):
        result = run(str(cli), '--json', *args, env=env, cwd=directory,
                     stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=15)
        value = json.loads(result.stdout)
        if 'Error' in value or 'error' in value:
            raise RuntimeError('Private demo daemon rejected a request: ' + str(value))
        return value

    def wait(label, predicate):
        while not predicate():
            if daemon.poll() is not None:
                raise RuntimeError('Private demo daemon exited during ' + label)
            if time.monotonic() >= deadline:
                raise RuntimeError('Timed out preparing demo: ' + label)
            time.sleep(0.2)

    try:
        wait('daemon startup', lambda: Path(env['JAM_SOCKET']).exists())
        yield jam, wait
    finally:
        try:
            if daemon.poll() is None and Path(env['JAM_SOCKET']).exists():
                subprocess.run([cli, 'daemon', 'stop'], env=env, cwd=directory,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=12, check=False)
                daemon.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass
        finally:
            if daemon.poll() is None:
                daemon.terminate()
                try:
                    daemon.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    daemon.wait()


def prepare_agent_tools(directory, env):
    repository = directory / 'atlas'
    tools = directory / 'tools'
    tools.mkdir(mode=0o700)
    shell = tools / 'demo-shell'
    shell.write_text("#!/bin/sh\nexport BASH_SILENCE_DEPRECATION_WARNING=1\nPS1='❯ ' exec /bin/bash --noprofile --norc -i\n")
    shell.chmod(0o700)
    env['SHELL'] = str(shell)
    env['PATH'] = str(tools) + os.pathsep + env.get('PATH', '')
    # Keep the provider's shared credential store so token refresh stays coordinated.
    settings = directory / 'claude-settings.json'
    settings.write_text(json.dumps({'disableAllHooks': True}))
    common = ('This is a public documentation demo in a disposable repository. '
              'Work only in this repository. Do not read or modify outside files, secrets, account data, '
              'network services, remotes, or other checkouts. Do not commit or push. Keep work tiny and output concise.')
    claude_task = ('Implement search.py with a function search_lines(lines, query) that returns the lines '
                   'containing query, case-insensitively. Empty query returns all lines. '
                   'Use only Python standard library, keep the function under 12 lines, and run one small smoke test. '
                   'Finish with Search ready. and one short summary.')
    codex_task = ('Review search.py, write test_search.py with four focused unittest cases '
                  '(case-insensitive search, no match, empty query, and preserved order), and run the tests. '
                  'Do not change search.py unless a test reveals a bug. '
                  'Finish with Review complete. and a short test summary.')
    commands = {
        'demo-claude': [shutil.which('claude'), '--permission-mode', 'acceptEdits',
                        '--allowedTools', 'Read,Write,Edit,Glob,Grep,Bash(python3 *)', '--effort', 'low',
                        '--model', 'sonnet', '--setting-sources', '', '--settings', str(settings),
                        '--strict-mcp-config', '--mcp-config', '{"mcpServers":{}}',
                        '--disable-slash-commands', '--system-prompt', common,
                        '--name', 'Terminal search', claude_task],
        'demo-codex': [shutil.which('codex'), '--sandbox', 'workspace-write', '--ask-for-approval', 'never',
                       '--no-alt-screen', '-m', 'gpt-6.1-sol',
                       '--disable', 'hooks', '--disable', 'plugins', '--disable', 'remote_plugin',
                       '-c', 'project_doc_max_bytes=0', '-c', 'suppress_unstable_features_warning=true',
                       '-c', 'projects.' + json.dumps(str((directory / 'terminal-search').resolve())) + '.trust_level="trusted"',
                       '-c', 'projects.' + json.dumps(str(repository.resolve())) + '.trust_level="trusted"',
                       '-c', 'model_reasoning_effort="low"',
                       '-c', 'developer_instructions=' + json.dumps(common), codex_task],
    }
    for name, command in commands.items():
        path = tools / name
        path.write_text('#!/bin/sh\nexec ' + shlex.join(command) + '\n')
        path.chmod(0o700)


def prepare_agents(directory, jam, wait):
    repository = directory / 'atlas'
    repository.mkdir()
    run('git', 'init', '-b', 'main', str(repository), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    run('git', '-C', str(repository), 'config', 'user.name', 'Jam Demo')
    run('git', '-C', str(repository), 'config', 'user.email', 'demo@example.invalid')
    (repository / 'README.md').write_text('# Atlas\n\nA tiny terminal-search demo.\n')
    run('git', '-C', str(repository), 'add', 'README.md')
    run('git', '-C', str(repository), 'commit', '-m', 'Start terminal search demo', stdout=subprocess.DEVNULL)
    state = jam('workspace', 'create', str(repository), '--name', 'Atlas')['State']
    root = state['workspaces'][0]
    jam('worktree', 'create', '--workspace', root['id'], '--branch', 'feature/terminal-search',
        '--path', str(directory / 'terminal-search'))
    state = jam('workspace', 'list')['State']
    worktree = next(w for w in state['workspaces'] if w.get('parent') == root['id'])
    pane = worktree['tabs'][0]['root']['Leaf']
    state = jam('pane', 'split', '--pane', pane, '--direction', 'right')['State']
    second = next(p['id'] for p in state['panes'] if p['workspace'] == worktree['id'] and p['id'] != pane)
    jam('pane', 'send', '--pane', pane, '--text', 'exec demo-claude', '--enter')
    worktree_path = Path(worktree['path'])
    trusted_claude = False
    def implementation_ready():
        nonlocal trusted_claude
        if (worktree_path / 'search.py').exists():
            return True
        screen = jam('pane', 'capture', '--pane', pane).get('Capture', '')
        if not trusted_claude and 'Accessing workspace:' in screen and 'Yes, I trust this folder' in screen:
            # This is the worktree just created above, never a user checkout.
            time.sleep(0.5)
            jam('pane', 'send', '--pane', pane, '--text', '\x1b[B')
            time.sleep(0.3)
            jam('pane', 'send', '--pane', pane, '--text', '', '--enter')
            trusted_claude = True
        return False
    wait('Claude implementation', implementation_ready)
    jam('pane', 'send', '--pane', second, '--text', 'exec demo-codex', '--enter')
    trusted_codex = False
    def review_ready():
        nonlocal trusted_codex
        if (worktree_path / 'test_search.py').is_file():
            result = subprocess.run(['python3', '-c',
                'import unittest; s=unittest.defaultTestLoader.discover("."); '
                'n=s.countTestCases(); r=unittest.TextTestRunner(verbosity=2).run(s); '
                'raise SystemExit(0 if n >= 4 and r.wasSuccessful() else 1)'],
                cwd=worktree_path, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, timeout=10)
            if result.returncode == 0:
                return True
        screen = jam('pane', 'capture', '--pane', second).get('Capture', '')
        if not trusted_codex and 'Trust this folder?' in screen and '1. Trust and continue' in screen:
            # Codex resolves trust to the Git common root; both roots are ours.
            time.sleep(0.5)
            jam('pane', 'send', '--pane', second, '--text', '', '--enter')
            trusted_codex = True
        return False
    wait('Codex review and tests', review_ready)
    # Real test discovery/result is the readiness gate, independent of TUI wording.
    # Allow the agents to present their final summaries after the passing test run.
    time.sleep(5)
    for pane_id in (pane, second):
        jam('status', 'set', '--pane', pane_id, '--state', 'done')
    run('git', '-C', str(worktree_path), 'add', '-N', 'search.py', 'test_search.py')
    diff = run('git', '-C', str(worktree_path), 'diff', '--numstat', stdout=subprocess.PIPE).stdout
    counts = [line.split('\t')[:2] for line in diff.splitlines()]
    added = sum(int(a) for a, _ in counts if a.isdigit())
    removed = sum(int(b) for _, b in counts if b.isdigit())
    state = jam('workspace', 'list')['State']
    for w in state['workspaces']:
        if w['id'] == worktree['id']:
            w['name'] = 'Search'
            w['auto_name'] = False
            w['tabs'][0]['name'] = 'Implementation & Review'
    for p in state['panes']:
        if p['id'] in (pane, second):
            p['agent_provider'] = 'claude' if p['id'] == pane else 'codex'
            p['agent_role'] = 'worker' if p['id'] == pane else 'reviewer'
            p['title'] = 'Implementation' if p['id'] == pane else 'Review'
    print('Prepared real Claude implementation and Codex review in a private Git worktree.', flush=True)
    return {'State': state, 'selected_workspace': worktree['id'],
            'git_summaries': {worktree['id']: {'added': added, 'removed': removed}}}


if __name__ == '__main__':
    main()
