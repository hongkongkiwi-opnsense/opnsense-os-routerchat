#!/bin/sh
# 1-line installer for os-routerchat on OPNsense (run as root).
# The tarball carries no binaries; prefer the signed .pkg from
# opnsense-packages or scripts/build-pkg.sh. This script is for development
# checkouts that already contain dist/routerchatd-freebsd-amd64 and ui/build.
set -eu
REPO_URL="${ROUTERCHAT_REPO_URL:-https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat}"
BRANCH="${ROUTERCHAT_BRANCH:-main}"
TMPDIR="$(mktemp -d /tmp/routerchat-plugin-install.XXXXXX)"
trap 'rm -rf "$TMPDIR"' EXIT

echo "==> Downloading opnsense-os-routerchat..."
fetch -o "$TMPDIR/src.tar.gz" "${REPO_URL}/archive/refs/heads/${BRANCH}.tar.gz" || \
    curl -fL "$REPO_URL/archive/refs/heads/${BRANCH}.tar.gz" -o "$TMPDIR/src.tar.gz"
tar -xzf "$TMPDIR/src.tar.gz" -C "$TMPDIR"
SRC_DIR="$(find "$TMPDIR" -maxdepth 1 -type d -name 'opnsense-os-routerchat-*' | head -n 1)"
[ -n "$SRC_DIR" ] || { echo "ERROR: failed to extract source archive" >&2; exit 1; }

echo "==> Installing plugin files..."
cp -R "$SRC_DIR/src/opnsense" /usr/local/
mkdir -p /usr/local/etc
cp -R "$SRC_DIR/src/usr/local/etc/"* /usr/local/etc/
find /usr/local/opnsense /usr/local/etc/rc.d -name __pycache__ -type d -exec rm -rf {} + 2>/dev/null || true

if [ -f "$SRC_DIR/dist/routerchatd-freebsd-amd64" ]; then
    install -m 0755 "$SRC_DIR/dist/routerchatd-freebsd-amd64" \
        /usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd
elif [ "$(uname -s)" = "FreeBSD" ] && command -v cargo >/dev/null 2>&1; then
    (cd "$SRC_DIR/daemon" && cargo build --release --locked)
    install -m 0755 "$SRC_DIR/daemon/target/release/routerchatd" \
        /usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd
else
    echo "ERROR: no FreeBSD routerchatd binary in the tarball and not on FreeBSD." >&2
    echo "       Use the .pkg from opnsense-packages or scripts/build-pkg.sh." >&2
    exit 1
fi

if [ -f "$SRC_DIR/ui/build/index.html" ]; then
    mkdir -p /usr/local/share/routerchat/web
    cp -R "$SRC_DIR/ui/build/"* /usr/local/share/routerchat/web/
else
    echo "ERROR: ui/build missing in the tarball; build the SPA first (scripts/build-ui.sh)." >&2
    exit 1
fi

if ! pw usershow routerchat >/dev/null 2>&1; then
    pw groupshow routerchat >/dev/null 2>&1 || pw groupadd routerchat
    pw useradd routerchat -g routerchat -d /var/db/routerchat -s /usr/sbin/nologin -c "RouterChat daemon"
fi
mkdir -p /var/db/routerchat /var/run/routerchat /usr/local/etc/routerchat
chown routerchat:routerchat /var/db/routerchat /var/run/routerchat
chmod 700 /var/db/routerchat
chmod 755 /var/run/routerchat
chmod 0755 /usr/local/opnsense/scripts/OPNsense/RouterChat/* \
    /usr/local/etc/rc.d/routerchat 2>/dev/null || true

echo "==> Reloading OPNsense services..."
if [ -f /usr/local/etc/rc.d/configd ]; then
    /usr/local/etc/rc.d/configd restart
fi
if [ -f /usr/local/opnsense/mvc/script/run_migrations.php ]; then
    /usr/local/opnsense/mvc/script/run_migrations.php OPNsense/RouterChat || true
fi
if [ -x /usr/local/sbin/configctl ]; then
    /usr/local/sbin/configctl template reload OPNsense/RouterChat >/dev/null 2>&1 || true
    /usr/local/sbin/configctl routerchat reload_service >/dev/null 2>&1 || true
fi
rm -f /tmp/opnsense_menu_cache.xml /tmp/opnsense_acl_cache.json
if [ -f /usr/local/etc/rc.d/lighttpd ]; then
    /usr/local/etc/rc.d/lighttpd restart >/dev/null 2>&1 || true
fi
if [ -f /usr/local/etc/rc.configure_plugins ]; then
    /usr/local/etc/rc.configure_plugins POST_INSTALL
fi
echo "==> Installed. Open Services -> RouterChat and set the OPNsense API credentials in its settings."
