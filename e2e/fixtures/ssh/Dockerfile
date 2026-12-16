FROM ubuntu:24.04
ENV container=docker
# Ubuntu mirrors can replace a package between reading the index and
# downloading it. Refresh the signed indexes once on a failed download.
RUN set -eu; export DEBIAN_FRONTEND=noninteractive; \
    set -- systemd systemd-sysv dbus-user-session libpam-systemd openssh-server python3 git ca-certificates sudo polkitd; \
    fetch_packages() { \
        apt-get -o Acquire::http::No-Cache=true --error-on=any update && \
        apt-get install -y --no-install-recommends --download-only "$@"; \
    }; \
    fetch_packages "$@" || fetch_packages "$@"; \
    apt-get install -y --no-install-recommends --no-download "$@" \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --create-home --uid 1001 --shell /bin/bash fixture \
    && echo 'fixture:fixture-local-only' | chpasswd \
    && printf '%s\n' \
        'fixture ALL=(root) NOPASSWD: /usr/bin/loginctl disable-linger fixture, /usr/bin/systemctl stop ssh.socket ssh.service' \
        'fixture ALL=(root) NOPASSWD: /usr/bin/install -m 755 /home/fixture/fixture-systemctl /usr/local/bin/systemctl' > /etc/sudoers.d/fixture \
    && chmod 440 /etc/sudoers.d/fixture \
    && mkdir -p /run/sshd /var/lib/systemd/linger \
    && touch /var/lib/systemd/linger/fixture \
    && systemctl enable ssh \
    && rm -f /etc/ssh/ssh_host_*_key /etc/ssh/ssh_host_*_key.pub
RUN printf '%s\n' 'UsePAM yes' 'PasswordAuthentication yes' 'PermitRootLogin no' \
    'AllowUsers fixture' > /etc/ssh/sshd_config.d/fixture.conf
STOPSIGNAL SIGRTMIN+3
COPY start.sh /usr/local/bin/jam-fixture-init
CMD ["/bin/sh", "/usr/local/bin/jam-fixture-init"]
# The distro unit requires mount namespaces unavailable to rootless Podman.
# Run the real policy service as its unprivileged user inside the peer.
RUN printf '%s\n' '[Service]' 'Type=dbus' 'BusName=org.freedesktop.PolicyKit1' \
        'ExecStart=/usr/lib/polkit-1/polkitd --no-debug' 'User=polkitd' \
        'NoNewPrivileges=yes' 'CapabilityBoundingSet=' 'UMask=0077' \
        > /etc/systemd/system/polkit.service \
    && echo 'fixture ALL=(root) NOPASSWD: /usr/bin/journalctl --no-pager -u ssh.service -u ssh.socket -n 100' >> /etc/sudoers.d/fixture \
    && visudo -c
