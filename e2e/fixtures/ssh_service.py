"""Fresh OpenSSH and systemd per case, on a private rootless Podman peer."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import re
import select
import signal
import socket
import subprocess
import threading
import uuid


def engine_environment():
    values = json.loads(os.environ["JAM_E2E_ENGINE_ENV"])
    allowed = {"HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_RUNTIME_DIR"}
    if set(values) - allowed:
        raise ValueError("Unexpected container engine environment override")
    environment = os.environ.copy()
    for key, value in values.items():
        if value is None:
            environment.pop(key, None)
        else:
            environment[key] = value
    return environment


@contextmanager
def container(engine, image, public_key, env=None):
    """The client can supply only an ephemeral SSH public key."""
    if not re.fullmatch(r"ssh-ed25519 [A-Za-z0-9+/=]+", public_key):
        raise ValueError("Invalid fixture public key")
    name = "jam-e2e-" + uuid.uuid4().hex

    def command(*args, stdin=None):
        output = subprocess.run([engine, *args], input=stdin, env=env, text=True,
                                stdout=subprocess.PIPE, timeout=30, check=True)
        return output.stdout.strip()

    try:
        command("run", "--detach", "--rm", "--pull=never", "--name", name,
                "--memory=256m", "--cpus=1", "--systemd=always", "--hostname", "jam-fixture",
                "--publish", "127.0.0.1::22", image)
        command("exec", "-i", "--user", "fixture", name, "sh", "-ec",
                'umask 077; mkdir -p ~/.ssh; cat > ~/.ssh/authorized_keys', stdin=public_key + "\n")
        command("exec", name, "sh", "-ec",
                'until systemctl is-active --quiet ssh 2>/dev/null; do sleep .1; done')
        port = int(command("port", name, "22/tcp").rsplit(":", 1)[1])
        host = command("exec", name, "cat", "/etc/ssh/ssh_host_ed25519_key.pub")
        yield {"port": port, "host": host}
    finally:
        command("rm", "--force", "--ignore", name)


@contextmanager
def lease(path, public_key):
    # The desktop container never receives credentials for a container engine.
    # Closing the connection also tears down the peer if its caller crashes.
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(55)
        client.connect(str(path))
        client.sendall(public_key.encode() + b"\n")
        with client.makefile("rb") as stream:
            yield json.loads(stream.readline(2048))
            client.shutdown(socket.SHUT_WR)
            if stream.readline(10) != b"done\n":
                raise RuntimeError("The SSH peer did not shut down cleanly")


def serve(root, engine, image, socket_path, forward, ready):
    stopped = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopped.set())
    signal.signal(signal.SIGINT, lambda *_: stopped.set())
    ssh = root / "home/.ssh"
    ssh.mkdir(mode=0o700)
    key = ssh / "id_ed25519"
    subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "", "-f", key],
                   check=True, timeout=10)
    public = key.with_suffix(".pub").read_text().strip()
    peer = (lease(socket_path, public) if socket_path else
            container(engine, image, public, engine_environment()))
    with peer as connection:
        port = connection["port"]
        (ssh / "known_hosts").write_text(f"[127.0.0.1]:{port} {connection['host']}\n")
        config = ssh / "config"
        config.write_text(
            f"Host jam-fixture\n  HostName 127.0.0.1\n  Port {port}\n  User fixture\n"
            f"  IdentityFile {key}\n  IdentitiesOnly yes\n  IdentityAgent none\n"
            f"  UserKnownHostsFile {ssh / 'known_hosts'}\n  GlobalKnownHostsFile /dev/null\n"
            "  StrictHostKeyChecking yes\n  UpdateHostKeys no\n"
        )
        config.chmod(0o600)
        client = ["/usr/bin/ssh", "-F", config, "-oBatchMode=yes", "-oConnectTimeout=5"]
        subprocess.run([*client, "jam-fixture",
                        'test "$(hostname)" = jam-fixture && systemctl --user is-active default.target'],
                       check=True, timeout=15)
        tunnel = None
        try:
            if forward:
                # The local HTTPS service binds only loopback on both machines.
                tunnel = subprocess.Popen([*client, "-oExitOnForwardFailure=yes",
                                           "-R", "127.0.0.1:49651:127.0.0.1:49651",
                                           "jam-fixture", "echo ready; cat"],
                                          stdin=subprocess.PIPE, stdout=subprocess.PIPE)
                if not select.select([tunnel.stdout], [], [], 15)[0] or tunnel.stdout.readline() != b"ready\n":
                    raise RuntimeError("Provider tunnel did not start")
            ready.write_text(json.dumps({"backend": "podman", "destination": "jam-fixture"}))
            while not stopped.wait(0.5):
                if tunnel and tunnel.poll() is not None:
                    raise RuntimeError("Provider tunnel exited unexpectedly")
        finally:
            if tunnel:
                tunnel.terminate()
                tunnel.wait(timeout=5)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--engine")
    parser.add_argument("--image")
    parser.add_argument("--socket", type=Path)
    parser.add_argument("--forward-provider", action="store_true")
    parser.add_argument("--ready", type=Path, required=True)
    args = parser.parse_args()
    serve(args.root, args.engine, args.image, args.socket, args.forward_provider, args.ready)


if __name__ == "__main__":
    main()
