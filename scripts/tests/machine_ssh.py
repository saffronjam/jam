#!/usr/bin/env python3
"""Exercise Add Machine using real loopback SSH and an isolated macOS account profile."""
import importlib.util
import os
from pathlib import Path
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'scripts'))
spec = importlib.util.spec_from_file_location('package_macos', ROOT / 'scripts/package-macos.py')
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)


def run(root):
    contents = root / 'bundle/Contents'
    for source, rel in [('target/debug/jamd', 'MacOS/jamd'), ('target/debug/jam', 'Resources/bin/jam'),
                        ('skills/jam/SKILL.md', 'Resources/bin/SKILL.md')]:
        path = contents / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / source, path)
    package.mac_server_payload(contents)
    for name in ['host', 'client']:
        subprocess.run(['ssh-keygen', '-q', '-t', 'ed25519', '-N', '', '-f', root/name], check=True)
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        port = sock.getsockname()[1]
    home = root/'home'
    home.mkdir(mode=0o700)
    env = {'HOME': home, 'JAM_SOCKET':root/'host.sock', 'JAM_STATE_DIR':root/'host-state',
           'SHELL':'/bin/sh', 'XDG_CONFIG_HOME':root/'config',
           'JAM_DAEMON':home/'Applications/Jam.app/Contents/MacOS/jamd'}
    command = root/'host-command'
    command.write_text('#!/bin/sh\n' + ''.join(f'export {k}={shlex.quote(str(v))}\n' for k,v in env.items())
                       + 'cd "$HOME"\nexec /bin/sh -c "$SSH_ORIGINAL_COMMAND"\n')
    command.chmod(0o700)
    config = root/'sshd_config'
    config.write_text(f'''ListenAddress 127.0.0.1
Port {port}
HostKey {root}/host
AuthorizedKeysFile {root}/client.pub
StrictModes no
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM no
PidFile {root}/sshd.pid
ForceCommand {command}
''')
    (root/'known').write_text(f'[127.0.0.1]:{port} ' + (root/'host.pub').read_text())
    (root/'ssh_config').write_text(f'''Host fixture
  HostName 127.0.0.1
  Port {port}
  IdentitiesOnly yes
  IdentityFile {root}/client
  UserKnownHostsFile {root}/known
''')
    wrapper = root/'ssh'
    wrapper.write_text(f'#!/bin/sh\nexec /usr/bin/ssh -F {root}/ssh_config "$@"\n')
    wrapper.chmod(0o700)
    with (root/'sshd.log').open('w+') as log:
        sshd = subprocess.Popen(['/usr/sbin/sshd', '-D', '-e', '-f',config], stderr=log)
        try:
            deadline = time.monotonic() + 8
            while time.monotonic()<deadline and sshd.poll() is None:
                attempt = subprocess.run([wrapper, '-oBatchMode=yes','fixture','true'], capture_output=True)
                if attempt.returncode == 0:
                    break
                time.sleep(.15)
            else:
                log.seek(0)
                raise RuntimeError('Private SSH fixture failed: ' + log.read())
            subprocess.run(['cargo','test','--locked','-p','jam-core','--lib',
                            'remote::machine::tests::mac_ssh_lifecycle','--','--ignored','--exact'],
                           cwd=ROOT, env={**os.environ,'JAM_STATE_DIR':str(root/'client-state'),
                           'JAM_MACHINE_FIXTURE':str(root)}, check=True)
        finally:
            subprocess.run([ROOT/'target/debug/jam','daemon','stop'],
                           env={**os.environ, **{k:str(v) for k,v in env.items()}},
                           stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL, timeout=10)
            sshd.terminate()
            sshd.wait(timeout=10)


if __name__ == '__main__':
    subprocess.run(['cargo','build','--locked','-p','jam'],cwd=ROOT,check=True)
    with tempfile.TemporaryDirectory(dir='/tmp',prefix='jam-ssh-') as name:
        run(Path(name))
