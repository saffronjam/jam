#!/usr/bin/env python3
"""Run inside the Linux build container; produce a verified, self-contained archive."""
import argparse, hashlib, json, os, pathlib, platform, shutil, subprocess, tarfile
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--fixture-services', action='store_true')
args = parser.parse_args()
features = ['--features', 'jam-core/fixture-services'] if args.fixture_services else []
root = pathlib.Path(__file__).resolve().parent.parent
# Cargo limits Rust jobs separately. Zig sizes its own worker pool from CPU
# affinity and can otherwise start a compiler per host CPU in a small container.
jobs = os.environ.get('CARGO_BUILD_JOBS', '')
if jobs.isdecimal() and int(jobs) > 0:
    os.sched_setaffinity(0, sorted(os.sched_getaffinity(0))[:int(jobs)])
os.environ.setdefault('JAM_BOOTSTRAP_CACHE', str(root / '.cache' / ('remote-' + platform.machine())))
subprocess.run(['python3', 'scripts/bootstrap.py'], cwd=root, check=True)
os.environ['PATH'] = str(pathlib.Path(os.environ['JAM_BOOTSTRAP_CACHE']) / 'zig') + ':' + os.environ['PATH']
# The fixture producer builds six variants. Keep the snapshot writer and
# server in one Cargo graph so we compile jam-core only once per variant.
extra = ['-p', 'jam-core', '--bins', '--example', 'snapshot_fixture'] if args.fixture_services else []
subprocess.run(['cargo', 'build', '--locked', '--release', '-p', 'jam', *extra, *features], cwd=root, check=True)
arch = os.environ.get('CARGO_BUILD_TARGET', platform.machine()).split('-')[0]
if arch != platform.machine():
    prefix = pathlib.Path('/usr') / (arch + '-linux-gnu')
    runner = f'qemu-{arch} -L {prefix}'
    os.environ['CARGO_TARGET_' + os.environ['CARGO_BUILD_TARGET'].upper().replace('-', '_') + '_RUNNER'] = runner
target = pathlib.Path(os.environ.get('CARGO_TARGET_DIR', root / 'target')) / os.environ.get('CARGO_BUILD_TARGET', '') / 'release'
runner = os.environ.get('CARGO_TARGET_' + os.environ.get('CARGO_BUILD_TARGET', '').upper().replace('-', '_') + '_RUNNER', '').split()
if args.fixture_services:
    snapshot = [*runner, target / 'examples/snapshot_fixture']
else:
    snapshot = ['cargo', 'run', '--locked', '--release', '-p', 'jam-core', '--example', 'snapshot_fixture', '--']
fixture = root / 'build/remote' / (arch + '.snapshot')
fixture.parent.mkdir(parents=True, exist_ok=True)
subprocess.run([*snapshot, 'write', str(fixture)], cwd=root, check=True)
local = fixture.parent / 'local.snapshot'
if local.exists():
    subprocess.run([*snapshot, 'verify', str(local)], cwd=root, check=True)
out = root / 'build/remote' / arch
out.mkdir(parents=True, exist_ok=True)
for name in ['jam', 'jamd']:
    shutil.copy2(target / name, out / name)
shutil.copy2(root / 'skills/jam/SKILL.md', out / 'SKILL.md')
shutil.copy2(root / 'scripts/remote-install.py', out / 'install.py')
shutil.copy2(root / 'scripts/server-inspect.py', out / 'server-inspect.py')
subprocess.run(['python3', 'scripts/release/notices.py'], cwd=root, check=True)
shutil.copy2(root / 'build/DEPENDENCIES.txt', out / 'DEPENDENCIES.txt')
shutil.copy2(root / 'LICENSE', out / 'LICENSE')
files = {name: hashlib.sha256((out / name).read_bytes()).hexdigest() for name in ['jam','jamd','SKILL.md']}
build = hashlib.sha256(json.dumps(files, sort_keys=True).encode()).hexdigest()[:24]
server_info = json.loads(subprocess.check_output(runner + [str(out / 'jamd'), '--build-info'], text=True))
manifest = {'release_version':server_info['release_version'], 'arch':arch, 'build':build, 'files': files, 'server_build':server_info['build'], 'protocol':server_info['protocol']}
(out / 'manifest.json').write_text(json.dumps(manifest))
(out.parent / (arch + '.json')).write_text(json.dumps(manifest))
with tarfile.open(out.parent / (arch + '.tar.gz'), 'w:gz', compresslevel=1 if args.fixture_services else 9) as archive:
    for path in out.iterdir(): archive.add(path, arcname=path.name)
