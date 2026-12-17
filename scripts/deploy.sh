#!/usr/bin/env sh
# Deploy os-routerchat plugin files to an OPNsense host over SSH.
# Usage: ./scripts/deploy.sh [root@192.168.30.1]
# Builds the daemon/UI first when the tools are available, then syncs the
# plugin tree, daemon binary, SPA assets and reloads the plugin.
set -eu
HOST="${1:-root@192.168.30.1}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
STAGE_DIR="$(mktemp -d /tmp/routerchat-deploy-stage.XXXXXX)"
trap 'rm -rf "$STAGE_DIR"' EXIT

mkdir -p "$STAGE_DIR"
# Plugin tree.
cp -R "$REPO_ROOT/src/opnsense" "$STAGE_DIR/"
mkdir -p "$STAGE_DIR/usr/local/etc"
cp -R "$REPO_ROOT/src/usr/local/etc/"* "$STAGE_DIR/usr/local/etc/"
find "$STAGE_DIR" -name __pycache__ -type d -exec rm -rf {} + 2>/dev/null || true

# Daemon binary.
STAGED_BIN="$STAGE_DIR/opnsense/scripts/OPNsense/RouterChat/routerchatd"
BIN_SRC="$REPO_ROOT/dist/routerchatd-freebsd-amd64"
if [ -f "$BIN_SRC" ]; then
    mkdir -p "$(dirname "$STAGED_BIN")"
    install -m 0755 "$BIN_SRC" "$STAGED_BIN"
elif [ "$(uname -s)" = "FreeBSD" ] && command -v cargo >/dev/null 2>&1; then
    (cd "$REPO_ROOT/daemon" && cargo build --release --locked)
    install -m 0755 "$REPO_ROOT/daemon/target/release/routerchatd" "$STAGED_BIN"
else
    echo "ERROR: dist/routerchatd-freebsd-amd64 missing; run scripts/build-freebsd.sh first." >&2
    exit 1
fi

# SPA assets.
if [ ! -f "$REPO_ROOT/ui/build/index.html" ]; then
    sh "$REPO_ROOT/scripts/build-ui.sh"
fi
mkdir -p "$STAGE_DIR/usr/local/share/routerchat/web"
cp -R "$REPO_ROOT/ui/build/"* "$STAGE_DIR/usr/local/share/routerchat/web/"

echo "==> Stopping existing RouterChat service on $HOST (if any)..."
ssh "$HOST" '/usr/local/etc/rc.d/routerchat onestop >/dev/null 2>&1 || true'

echo "==> Syncing plugin files to $HOST:/usr/local/ ..."
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata --uid 0 --gid 0 --uname root --gname wheel \
    -C "$STAGE_DIR" -cf - opnsense \
    -C "$STAGE_DIR/usr/local" etc share | \
    ssh "$HOST" "tar --no-same-owner -C /usr/local -xf -"

echo "==> Provisioning and reloading..."
ssh "$HOST" /bin/sh <<'EOF'
set -e
if ! pw usershow routerchat >/dev/null 2>&1; then
    pw groupshow routerchat >/dev/null 2>&1 || pw groupadd routerchat
    pw useradd routerchat -g routerchat -d /var/db/routerchat -s /usr/sbin/nologin -c "RouterChat daemon"
fi
mkdir -p /var/db/routerchat /var/run/routerchat /usr/local/etc/routerchat
chown routerchat:routerchat /var/db/routerchat /var/run/routerchat
chmod 700 /var/db/routerchat
chmod 755 /var/run/routerchat
chmod 0755 /usr/local/opnsense/scripts/OPNsense/RouterChat/* /usr/local/etc/rc.d/routerchat 2>/dev/null || true
if [ -f /usr/local/etc/rc.d/configd ]; then /usr/local/etc/rc.d/configd restart; fi
if [ -f /usr/local/opnsense/mvc/script/run_migrations.php ]; then
    /usr/local/opnsense/mvc/script/run_migrations.php OPNsense/RouterChat
fi
if [ -x /usr/local/sbin/configctl ]; then
    /usr/local/sbin/configctl template reload OPNsense/RouterChat >/dev/null 2>&1 || true
    /usr/local/sbin/configctl routerchat reload_service >/dev/null 2>&1 || true
fi
rm -f /tmp/opnsense_menu_cache.xml /tmp/opnsense_acl_cache.json
if [ -f /usr/local/etc/rc.d/lighttpd ]; then /usr/local/etc/rc.d/lighttpd restart >/dev/null 2>&1 || true; fi
if [ -f /usr/local/etc/rc.configure_plugins ]; then /usr/local/etc/rc.configure_plugins POST_INSTALL; fi
EOF
echo "==> Deployed. Open Services -> RouterChat."
