#!/bin/sh
# Build a native FreeBSD/OPNsense .pkg archive (os-routerchat-<version>.pkg).
# Run scripts/build-freebsd.sh first (or run this on FreeBSD where the daemon
# can be built in place) and make sure ui/build exists (scripts/build-ui.sh).
# Uses scripts/make_pkg.py (pkgng-compatible zstd/ustar builder) so the package
# can be produced on macOS/Linux as well as FreeBSD.
set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
VERSION="$(awk -F= '/^PLUGIN_VERSION/ {gsub(/[ \t]/, "", $2); print $2; exit}' "$REPO_ROOT/Makefile" 2>/dev/null || echo 0.1.0)"
STAGE="$REPO_ROOT/dist/pkg-stage"
OUT_DIR="$REPO_ROOT/dist"
BIN_SRC="$REPO_ROOT/dist/routerchatd-freebsd-amd64"
WEB_SRC="$REPO_ROOT/ui/build"

rm -rf "$STAGE"
mkdir -p "$STAGE/usr/local/share/routerchat/web" "$OUT_DIR"

# Plugin tree (PHP/MVC, configd actions, templates, scripts, rc.d, lighttpd include).
cp -R "$REPO_ROOT/src/opnsense" "$STAGE/usr/local/"
mkdir -p "$STAGE/usr/local/etc"
cp -R "$REPO_ROOT/src/usr/local/etc/"* "$STAGE/usr/local/etc/"
find "$STAGE" -name __pycache__ -type d -exec rm -rf {} + 2>/dev/null || true

# Daemon binary.
if [ -f "$BIN_SRC" ]; then
    install -m 0755 "$BIN_SRC" "$STAGE/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd"
elif [ "$(uname -s)" = "FreeBSD" ] && command -v cargo >/dev/null 2>&1; then
    (cd "$REPO_ROOT/daemon" && cargo build --release --locked)
    install -m 0755 "$REPO_ROOT/daemon/target/release/routerchatd" \
        "$STAGE/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd"
else
    echo "ERROR: $BIN_SRC missing; run scripts/build-freebsd.sh first." >&2
    exit 1
fi

# SPA assets.
if [ ! -f "$WEB_SRC/index.html" ]; then
    if command -v npm >/dev/null 2>&1; then
        sh "$REPO_ROOT/scripts/build-ui.sh"
    else
        echo "ERROR: ui/build/index.html missing; run scripts/build-ui.sh on a machine with Node." >&2
        exit 1
    fi
fi
cp -R "$WEB_SRC/"* "$STAGE/usr/local/share/routerchat/web/"
chmod -R u=rwX,go=rX "$STAGE/usr/local/share/routerchat/web"

chmod 0755 \
    "$STAGE/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd" \
    "$STAGE/usr/local/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py" \
    "$STAGE/usr/local/etc/rc.d/routerchat" 2>/dev/null || true
chmod 0644 \
    "$STAGE/usr/local/opnsense/service/templates/OPNsense/RouterChat/"* \
    "$STAGE/usr/local/etc/routerchat/README" 2>/dev/null || true

(cd "$STAGE" && find usr -type f | sed 's|^|/|' | sort) > "$STAGE/plist"

if [ -z "${ABI:-}" ]; then
    if [ "$(uname -s)" = "FreeBSD" ]; then
        ABI="FreeBSD:$(freebsd-version | cut -d. -f1):amd64"
    else
        ABI="FreeBSD:14:amd64"
    fi
fi

python3 "$SCRIPT_DIR/make_pkg.py" --stage "$STAGE" --out-dir "$OUT_DIR" --version "$VERSION" --abi "$ABI"
ls -lh "$OUT_DIR"/os-routerchat-*.pkg "$OUT_DIR"/os-routerchat-*.pkg.sha256 2>/dev/null || true
