#!/usr/bin/env sh
# Build routerchatd for FreeBSD amd64 (OPNsense 24/25/26).
#
# On FreeBSD this builds natively with cargo. On macOS/Linux it cross-compiles
# with rustup + rust-lld + a cached minimal FreeBSD sysroot, like the sibling
# opnsense-os-* plugins. The daemon is pure Rust + ring + bundled SQLite: no
# OpenSSL, no aws-lc-rs, no cmake.
set -eu
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET="x86_64-unknown-freebsd"
OUT_DIR="$REPO_ROOT/dist"
BIN_NAME="routerchatd"
SYSROOT_DIR="${FREEBSD_SYSROOT:-$REPO_ROOT/.freebsd-sysroot}"
FREEBSD_REL="${FREEBSD_REL:-14.4-RELEASE}"
BASE_TXZ_URL="https://download.freebsd.org/releases/amd64/${FREEBSD_REL}/base.txz"

mkdir -p "$OUT_DIR"
if [ "$(uname -s)" = "FreeBSD" ]; then
  echo "==> Building natively on FreeBSD..."
  (cd "$REPO_ROOT/daemon" && cargo build --release --locked)
  cp "$REPO_ROOT/daemon/target/release/$BIN_NAME" "$OUT_DIR/$BIN_NAME-freebsd-amd64"
  chmod +x "$OUT_DIR/$BIN_NAME-freebsd-amd64"
  file "$OUT_DIR/$BIN_NAME-freebsd-amd64" | head -1 || true
  ls -lh "$OUT_DIR/$BIN_NAME-freebsd-amd64"
  exit 0
fi

if [ -z "${FREEBSD_SYSROOT:-}" ] && [ ! -f "$SYSROOT_DIR/usr/include/stdio.h" ]; then
  for sibling in opnsense-os-stealth-tunnels opnsense-os-proxycheap opnsense-os-whatsapp-bridge opnsense-os-unifi-frontend; do
    candidate="$REPO_ROOT/../$sibling/.freebsd-sysroot"
    if [ -f "$candidate/usr/lib/crt1.o" ] && [ -f "$candidate/lib/librt.so.1" ] \
       && [ -f "$candidate/usr/include/stdio.h" ]; then
      SYSROOT_DIR="$candidate"
      echo "==> Reusing cached FreeBSD sysroot at $SYSROOT_DIR"
      break
    fi
  done
fi
if ! rustup target list --installed 2>/dev/null | grep -q "^${TARGET}$"; then
  echo "==> Installing Rust target ${TARGET}..."
  rustup target add "$TARGET"
fi
RUST_LLD="$(find "$(rustc --print sysroot)" -name 'rust-lld' -type f 2>/dev/null | head -n 1 || true)"
[ -n "$RUST_LLD" ] || { echo "ERROR: rust-lld not found" >&2; exit 1; }

if [ ! -f "$SYSROOT_DIR/usr/lib/crt1.o" ] || [ ! -f "$SYSROOT_DIR/lib/librt.so.1" ] \
   || [ ! -f "$SYSROOT_DIR/usr/include/stdio.h" ]; then
  echo "==> Downloading minimal FreeBSD ${FREEBSD_REL} sysroot..."
  rm -rf "$SYSROOT_DIR"
  mkdir -p "$SYSROOT_DIR"
  curl -fL "$BASE_TXZ_URL" | tar -xJf - -C "$SYSROOT_DIR" \
    './usr/lib/crt*.o' './usr/lib/Scrt*.o' './usr/lib/libc.so*' \
    './usr/lib/libc_nonshared.a' './usr/lib/libssp_nonshared.a' \
    './usr/lib/libm.so*' './usr/lib/libthr.so*' './usr/lib/libpthread.so*' \
    './usr/lib/librt.so*' './usr/lib/libutil.so*' './usr/lib/libgcc_s.so*' \
    './usr/lib/libcompiler_rt.a' './usr/lib/libgcc.a' './lib/libc.so*' \
    './lib/libm.so*' './lib/librt.so*' './lib/libthr.so*' './lib/libutil.so*' \
    './lib/libgcc_s.so*' './usr/include/*' 2>/dev/null || true
  [ -f "$SYSROOT_DIR/usr/lib/crt1.o" ] || { echo "ERROR: sysroot extract failed" >&2; exit 1; }
  [ -f "$SYSROOT_DIR/usr/include/stdio.h" ] || { echo "ERROR: sysroot has no C headers" >&2; exit 1; }
fi

LINKER_WRAPPER="$SYSROOT_DIR/freebsd-lld.sh"
cat > "$LINKER_WRAPPER" <<EOF
#!/usr/bin/env sh
if [ "\${1:-}" = "-flavor" ]; then
    f1="\$1"; f2="\$2"; shift 2
    exec "$RUST_LLD" "\$f1" "\$f2" \\
        "$SYSROOT_DIR/usr/lib/Scrt1.o" \\
        "$SYSROOT_DIR/usr/lib/crti.o" \\
        "$SYSROOT_DIR/usr/lib/crtbeginS.o" \\
        "\$@" \\
        "$SYSROOT_DIR/usr/lib/crtendS.o" \\
        "$SYSROOT_DIR/usr/lib/crtn.o"
else
    exec "$RUST_LLD" \\
        "$SYSROOT_DIR/usr/lib/Scrt1.o" \\
        "$SYSROOT_DIR/usr/lib/crti.o" \\
        "$SYSROOT_DIR/usr/lib/crtbeginS.o" \\
        "\$@" \\
        "$SYSROOT_DIR/usr/lib/crtendS.o" \\
        "$SYSROOT_DIR/usr/lib/crtn.o"
fi
EOF
chmod +x "$LINKER_WRAPPER"

CROSS_CC="${ROUTERCHAT_CROSS_CC:-}"
if [ -z "$CROSS_CC" ]; then
    for c in clang /opt/homebrew/opt/llvm/bin/clang /usr/local/opt/llvm/bin/clang; do
        if command -v "$c" >/dev/null 2>&1; then
            CROSS_CC="$(command -v "$c")"
            break
        fi
    done
fi
[ -n "$CROSS_CC" ] || { echo "ERROR: no C compiler for the cross build (ring/sqlite need one)." >&2; exit 1; }

SYSROOT_HOST="$(rustc --print sysroot)"
CROSS_AR="${ROUTERCHAT_CROSS_AR:-}"
if [ -z "$CROSS_AR" ]; then
    for c in "$SYSROOT_HOST/lib/rustlib/aarch64-apple-darwin/bin/llvm-ar" \
             "$SYSROOT_HOST/lib/rustlib/x86_64-apple-darwin/bin/llvm-ar" \
             llvm-ar /opt/homebrew/opt/llvm/bin/llvm-ar \
             /opt/homebrew/opt/binutils/bin/ar; do
        if [ -x "$c" ] || command -v "$c" >/dev/null 2>&1; then
            CROSS_AR="$(command -v "$c" 2>/dev/null || echo "$c")"
            break
        fi
    done
fi
[ -n "$CROSS_AR" ] || CROSS_AR="ar"

echo "==> Cross-compiling $BIN_NAME for ${TARGET} (CC=${CROSS_CC})..."
cd "$REPO_ROOT/daemon"
FREEBSD_VER="$(echo "${FREEBSD_REL}" | cut -d. -f1).0"
TARGET_UPPER="$(echo "$TARGET" | tr 'a-z-' 'A-Z_')"
TARGET_LOWER="$(echo "$TARGET" | tr '-' '_')"
export CARGO_TARGET_${TARGET_UPPER}_LINKER="$LINKER_WRAPPER"
CFLAGS_VALUE="--target=${TARGET}${FREEBSD_VER} --sysroot=${SYSROOT_DIR} -I${SYSROOT_DIR}/usr/include"
while read -r VAR VAL; do
    export "${VAR}_${TARGET_UPPER}=$VAL"
    export "${VAR}_${TARGET_LOWER}=$VAL"
done <<ENVLIST
CC ${CROSS_CC}
AR ${CROSS_AR}
CFLAGS ${CFLAGS_VALUE}
ENVLIST
export RUSTFLAGS="-C linker-flavor=ld.lld -C link-arg=--sysroot=${SYSROOT_DIR} -C link-arg=-L${SYSROOT_DIR}/usr/lib -C link-arg=-L${SYSROOT_DIR}/lib -C link-arg=--dynamic-linker=/libexec/ld-elf.so.1"
cargo build --release --target "$TARGET" --locked
cp "target/${TARGET}/release/$BIN_NAME" "$OUT_DIR/$BIN_NAME-freebsd-amd64"
chmod +x "$OUT_DIR/$BIN_NAME-freebsd-amd64"
file "$OUT_DIR/$BIN_NAME-freebsd-amd64" | head -1 || true
ls -lh "$OUT_DIR/$BIN_NAME-freebsd-amd64"
