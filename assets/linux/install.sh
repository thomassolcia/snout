#!/bin/sh
# Puts Snout on a Linux that does not use .deb packages.
#   sudo sh install.sh          installs, or updates what is already installed
#   sudo sh install.sh remove   takes out the program and the index
# With DESTDIR the program goes to a separate folder, and the service is not started.
set -eu
cd "$(dirname "$0")"
root=${DESTDIR:-}
stop() {
    echo "$1" >&2
    exit 1
}

[ -n "$root" ] || [ "$(id -u)" = 0 ] || stop "Run it with sudo: the service has to be installed by the administrator."
if [ -z "$root" ] && dpkg -s snout >/dev/null 2>&1; then
    stop "Snout is already installed from the .deb package. Use apt to update or remove it."
fi
has_systemd() { [ -z "$root" ] && [ -d /run/systemd/system ]; }

case ${1:-install} in
install)
    for program in usr/bin/snout usr/bin/snout-cli usr/lib/snout/snout-service; do
        lacks=$(LC_ALL=C ldd "$program" 2>&1 | grep "not found" || true)
        [ -z "$lacks" ] || stop "$program needs a library that is missing:
$lacks"
    done
    # The file of a running program cannot be rewritten, but it can be replaced by another. That is what install does.
    find usr -type f | while read -r file; do
        mode=644
        [ ! -x "$file" ] || mode=755
        install -D -m "$mode" "$file" "$root/$file"
    done
    # Desktops only look for new icons when the date of this folder changes.
    touch "$root/usr/share/icons/hicolor"
    if has_systemd; then
        systemctl daemon-reload
        systemctl enable --quiet snout
        systemctl restart snout
    fi
    echo "Snout is installed."
    ;;
remove)
    if has_systemd; then
        systemctl disable --quiet --now snout 2>/dev/null || true
    fi
    find usr -type f | while read -r file; do
        rm -f "$root/$file"
    done
    rm -rf "$root/var/lib/snout"
    rmdir "$root/usr/lib/snout" "$root/usr/share/doc/snout" 2>/dev/null || true
    if has_systemd; then
        systemctl daemon-reload
    fi
    echo "Snout was removed."
    ;;
*) stop "Usage: sudo sh install.sh [remove]" ;;
esac
