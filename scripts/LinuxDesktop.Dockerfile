FROM registry.fedoraproject.org/fedora:44
RUN dnf -y install --setopt=install_weak_deps=False \
        python3 gcc gcc-c++ clang clang-libs pkgconf-pkg-config gtk4-devel libadwaita-devel gstreamer1-devel git \
        xorg-x11-server-Xvfb xorg-x11-xauth dbus-daemon \
    && dnf clean all
