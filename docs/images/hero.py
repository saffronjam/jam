"""Public sample data for the README. Only the three visible PTYs need real processes."""
from pathlib import Path
import shutil
import uuid


# True-color terminal transcripts. No interactive shell or agent runs these commands.
RESET = '\033[0m'
DIM = '\033[38;2;138;154;180m'
BOLD = '\033[1m'
PEACH = '\033[38;2;255;164;119m'
GREEN = '\033[38;2;113;221;169m'
BLUE = '\033[38;2;130;187;255m'
LILAC = '\033[38;2;193;165;255m'
ADD = '\033[48;2;18;53;46m'
REMOVE = '\033[48;2;63;31;43m'
CLEAR = '\033[K'
INK = '\033[39m'


def addition(number, code):
    return f'{ADD}     {GREEN}{number}  + {INK}{code}{CLEAR}{RESET}'


IMPLEMENT = f"""
  {PEACH}❯{RESET} {BOLD}Add an elevation profile to the trail page. Mark the summit.{RESET}

  {GREEN}●{RESET} {BOLD}Read{RESET}({BLUE}src/trails/profile.ts{RESET})
  {GREEN}●{RESET} {BOLD}Update{RESET}({BLUE}src/trails/profile.ts{RESET})
    {DIM}⎿  Added 5 lines, removed 1 line{RESET}
     {DIM}28{RESET}    const points = sample(track)
{REMOVE}     {PEACH}29  - return {{ points }}{CLEAR}{RESET}
{addition(29, f'{LILAC}const{INK} summit = points.{BLUE}reduce{INK}((peak, p) =>')}
{addition(30, '  p.elevation > peak.elevation ? p : peak,')}
{addition(31, '  points[0]')}
{addition(32, ')')}
{addition(33, f'{LILAC}return{INK} {{ points, summit }}')}
     {DIM}34{RESET}  }}

  {GREEN}●{RESET} {BOLD}Wrote{RESET} {BLUE}trail.html{RESET} {DIM}· Sunset Ridge, 12.4 km{RESET}

  {PEACH}✳ Checking the mobile layout…{RESET} {DIM}(42s · 2.8k tokens){RESET}
  {DIM}{'─' * 85}{RESET}
  {LILAC}⏵⏵ accept edits on{RESET}  {DIM}· esc to interrupt{RESET}"""

REVIEW = f"""
  {BLUE}›{RESET} {BOLD}Review the summit marker.{RESET}

  {BLUE}•{RESET} {BOLD}Explored{RESET}
    {DIM}└ Read{RESET} profile.ts, profile.test.ts

  {BLUE}•{RESET} Two points share the highest
    elevation. The strict {LILAC}>{RESET} keeps the
    first one, as the spec requires.

  {GREEN}✓{RESET} No issues found. {DIM}· 18s{RESET}

  {DIM}{'─' * 38}{RESET}
  {BLUE}›{RESET} {DIM}Ask Codex a follow-up{RESET}"""

TESTS = f"""
  {BLUE}atlas{RESET} {LILAC}git:(feat/profile){RESET}
  {GREEN}❯{RESET} pnpm test

  {LILAC}{BOLD}RUN{RESET}  {DIM}v3.2.4{RESET}  ~/Projects/atlas

  {GREEN}✓{RESET} profile.test.ts   {DIM}(12 tests)  8ms{RESET}
  {GREEN}✓{RESET} distance.test.ts  {DIM}(8 tests)   4ms{RESET}
  {GREEN}✓{RESET} trail.test.tsx    {DIM}(6 tests)  32ms{RESET}

  {DIM}Test Files{RESET}  {GREEN}{BOLD}3 passed{RESET}   {DIM}(3){RESET}
       {DIM}Tests{RESET}  {GREEN}{BOLD}26 passed{RESET}  {DIM}(26){RESET}
    {DIM}Duration{RESET}  482ms

  {GREEN}❯{RESET}"""


def prepare_shell(directory):
    # Jam starts PTYs at 80 columns. Repaint the diff at the final pane width.
    shell = directory / 'fixture-shell'
    shell.write_text(r"""#!/bin/sh
stty -echo
IFS= read -r role
case "$role" in
    implement|review|tests) ;;
    *) exit 1 ;;
esac
paint() {
    printf '\033[?25l\033[2J\033[H'
    cat "../$role"
}
trap paint WINCH
paint
while IFS= read -r line; do :; done
""")
    shell.chmod(0o700)
    for name, text in [('implement', IMPLEMENT), ('review', REVIEW), ('tests', TESTS)]:
        (directory / name).write_text(text)
    return shell


def prepare(directory, jam, wait):
    project = directory / 'atlas'
    project.mkdir()
    shutil.copyfile(Path(__file__).with_name('trail.html'), project / 'trail.html')
    workspace = jam('workspace', 'create', str(project), '--name', 'Elevation')['State']['workspaces'][0]
    worker = workspace['tabs'][0]['root']['Leaf']
    state = jam('pane', 'split', '--pane', worker, '--direction', 'down')['State']
    reviewer = state['workspaces'][0]['tabs'][0]['root']['Split']['b']['Leaf']
    state = jam('pane', 'split', '--pane', reviewer, '--direction', 'right')['State']
    workspace = state['workspaces'][0]
    tab = workspace['tabs'][0]
    split = tab['root']['Split']
    split['ratio'] = 0.55
    tests = split['b']['Split']['b']['Leaf']
    for pane, role, marker in [(worker, 'implement', 'Checking the mobile layout'),
                               (reviewer, 'review', 'No issues found'), (tests, 'tests', '26 passed')]:
        jam('pane', 'send', '--pane', pane, '--text', role, '--enter')
        wait(role, lambda: marker in jam('pane', 'capture', '--pane', pane).get('Capture', ''))

    panes = {p['id']: p for p in state['panes']}
    panes[worker].update(agent_provider='claude', agent_role='worker', status='working',
                         progress=[dict(label='Verifying', percent=75)],
                         links=[dict(id='trail', name='Preview', url='http://localhost:5173/trail')])
    panes[reviewer].update(agent_provider='codex', agent_role='reviewer', status='done')
    panes[tests].update(title='Tests')
    root = '~/Projects/atlas'

    def background_agent(provider, role='worker', status='done'):
        pane = str(uuid.uuid4())
        state['panes'].append(dict(id=pane, cwd=root, status=status, agent_provider=provider,
                                   agent_role=role))
        return pane

    tab.update(name='Elevation profile', tint='#6EA1E6')
    workspace['tabs'].extend([
        dict(id='map', name='Trail map', tint='#B08BDB', root=dict(Leaf=background_agent('codex'))),
        dict(id='server', name='Dev server', tint='#71B9B4', root='Empty'),
        dict(id='shell', name='Shell', root='Empty'),
    ])
    coordinator = background_agent('claude', 'coordinator', 'working')
    workspace.update(parent='atlas', branch='feat/profile', linked_checkout=True, context=None,
                     repository=root, main_path=root, tint='#6EA1E6', active_pane=worker)
    state['workspaces'] = [
        dict(id='atlas', name='Atlas', path=root, repository=root, branch='main', tint='#6EA1E6',
             coordinator=dict(id='lead', pane=coordinator, provider='claude')),
        workspace,
        dict(id='tiles', name='Map tiles', path='~/Worktrees/tiles', parent='atlas',
             repository=root, branch='feat/tiles', linked_checkout=True,
             tabs=[dict(id='tile-cache', name='Tile cache', root=dict(Leaf=background_agent('codex')))]),
        dict(id='api', name='Trail API', path='~/Projects/api', branch='main', tint='#71B9B4'),
        dict(id='import', name='GPX import', path='~/Worktrees/gpx', parent='api',
             branch='fix/gpx', linked_checkout=True),
        dict(id='notes', name='Field notes', path='~/Projects/notes', branch='main', tint='#B08BDB'),
    ]
    return dict(State=state, selected_workspace=workspace['id'], readme_preview='trail.html',
                git_summaries={workspace['id']: dict(added=86, removed=14),
                               'tiles': dict(added=42, removed=6), 'import': dict(added=18, removed=3)})
