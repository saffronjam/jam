#!/usr/bin/env python3
"""Read-only identity of the current user's managed Linux Jam server."""
import base64
import fcntl
import json
import os
import pathlib
import platform
import shlex
import shutil
import socket
import struct
import subprocess
import sys


def inspect():
    base = pathlib.Path(os.environ.get('XDG_DATA_HOME', pathlib.Path.home() / '.local/share')) / 'jam/servers'
    path = pathlib.Path(os.environ.get('XDG_RUNTIME_DIR', '/run/user/' + str(os.getuid()))) / ('jam-' + str(os.getuid())) / 'jamd.sock'
    result = {'running': False, 'arch': os.uname().machine, 'identity': None, 'info': None, 'recovery': None}
    result.update(platform='linux', socket=str(path), installed=False, persistent=False)
    os_release = pathlib.Path('/etc/os-release')
    if not os_release.exists():
        os_release = pathlib.Path('/usr/lib/os-release')
    fields = {}
    if os_release.is_file():
        for line in os_release.read_text().splitlines():
            key, _, value = line.partition('=')
            if key in ('ID', 'PRETTY_NAME'):
                fields[key] = ' '.join(shlex.split(value))
    result.update(distro=fields.get('ID', 'linux'), system=fields.get('PRETTY_NAME', 'Linux'))
    for receipt in sorted((base / 'transactions').glob('*.json')):
        value = json.loads(receipt.read_text())
        if value.get('phase') not in ('committed', 'rolled_back'):
            result['recovery'] = {'id': value['id'], 'phase': value['phase']}
            break
    manifest = base / 'current/manifest.json'
    if (base / 'current').is_symlink() or (base / 'current').exists():
        # A partial or invalid installation must never look like an empty host.
        result['installed'] = True
        result['installed_info'] = json.loads(manifest.read_text())
        result['installed_version'] = result['installed_info'].get('release_version')
    elif not result['recovery'] and (pathlib.Path.home() / '.config/systemd/user/jamd.service').exists():
        raise RuntimeError('Jam service exists without its installation')
    libc, version = platform.libc_ver()
    if (libc != 'glibc' or tuple(map(int, version.split('.')[:2])) < (2, 36)
            or not all(shutil.which(x) for x in ('loginctl', 'systemctl', 'tar'))):
        result['problem'] = 'Jam requires glibc 2.36 or later, tar and systemd user services.'
    else:
        linger = subprocess.run(['loginctl', 'show-user', str(os.getuid()), '-p', 'Linger', '--value'],
                                capture_output=True, text=True, timeout=5)
        manager = subprocess.run(['systemctl', '--user', 'show-environment'], stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL, timeout=5)
        if linger.returncode or manager.returncode:
            result['problem'] = 'The systemd user service manager is unavailable.'
        result['persistent'] = linger.stdout.strip() == 'yes'
    with socket.socket(socket.AF_UNIX) as connection:
        connection.settimeout(3)
        try:
            connection.connect(str(path))
        except (FileNotFoundError, ConnectionRefusedError):
            return result
        result['running'] = True
        pid, uid, _ = struct.unpack('3i', connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED, 12))
        if uid != os.getuid() or pid <= 1:
            raise RuntimeError('Server ownership could not be verified')
        exe = pathlib.Path('/proc/' + str(pid) + '/exe').resolve(strict=True)
        expected = (base / 'current/jamd').resolve(strict=True)
        if exe != expected:
            raise RuntimeError('The socket is not owned by the managed Jam server')
        info = json.loads(subprocess.check_output([str(exe), '--build-info'], text=True, timeout=5))
        unit = pathlib.Path.home() / '.config/systemd/user/jamd.service'
        import hashlib
        result['identity'] = {'pid': pid, 'start': pathlib.Path('/proc/' + str(pid) + '/stat').read_text().rsplit(')', 1)[1].split()[19],
                              'executable': str(exe), 'unit': hashlib.sha256(unit.read_bytes()).hexdigest()}
        result['info'] = info
        metadata = path.parent / 'release.json'
        if metadata.exists():
            running = json.loads(metadata.read_text())
            if running.get('pid') == pid:
                result['runtime_version'] = running.get('release_version')
    return result


def start_installed(expected):
    base = pathlib.Path(os.environ.get('XDG_DATA_HOME', pathlib.Path.home() / '.local/share')) / 'jam/servers'
    with (base / '.install.lock').open('r+') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        host = inspect()
        if (host['running'] or host.get('problem') or host.get('recovery') or not host['installed']
                or host['installed_info'] != expected['installed_info']):
            sys.exit('Installation changed. Inspect again')
        subprocess.run(['systemctl', '--user', 'start', 'jamd.service'], check=True, timeout=30)


if __name__ == '__main__':
    if len(sys.argv) == 2:
        start_installed(json.loads(base64.b64decode(sys.argv[1], validate=True)))
    else:
        print(json.dumps(inspect()))
