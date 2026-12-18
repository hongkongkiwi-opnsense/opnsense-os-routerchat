#!/usr/bin/env python3
"""Build a FreeBSD pkgng .pkg archive from the staged plugin tree.

This reproduces the archive layout produced by `pkg create` (zstd-compressed
ustar containing +COMPACT_MANIFEST, +MANIFEST and files, each with a
BLAKE2b base32 `2$...` checksum) so release packages can be built on macOS or
Linux without a FreeBSD host. On FreeBSD, the CI/release workflow can still
validate the result with the real `pkg` tooling.
"""
from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import pathlib
import subprocess
import sys
import tarfile

try:
    import compression.zstd as _zstd
except Exception:  # Python < 3.14
    _zstd = None


NAME = "os-routerchat"
ORIGIN = "www/os-routerchat"
COMMENT = "RouterChat: ChatOps assistant for OPNsense with reviewed, reversible change plans"
WWW = "https://github.com/hongkongkiwi-selfhosted/opnsense-os-routerchat"
MAINTAINER = "andy@starship.nexus"
DESC = (
    "On-router OPNsense chat operations assistant: inspect, explain and apply router "
    "configuration through reviewed plans with snapshots, verification, rollback and "
    "optional voice/Jev acceleration."
)
CATEGORIES = ["www"]
LICENSES = ["BSD2CLAUSE"]

POST_INSTALL = "\n".join(
    [
        "if ! pw usershow routerchat >/dev/null 2>&1; then if ! pw groupshow routerchat >/dev/null 2>&1; then pw groupadd routerchat; fi; pw useradd routerchat -g routerchat -d /var/db/routerchat -s /usr/sbin/nologin -c RouterChat; fi",
        "mkdir -p /var/db/routerchat /var/run/routerchat /usr/local/etc/routerchat /usr/local/share/routerchat/web",
        "chown routerchat:routerchat /var/db/routerchat /var/run/routerchat",
        "chmod 700 /var/db/routerchat",
        "chmod 755 /var/run/routerchat",
        "chmod 0755 /usr/local/opnsense/scripts/OPNsense/RouterChat/routerchatd /usr/local/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py /usr/local/etc/rc.d/routerchat",
        "chown root:wheel /etc/rc.conf.d/routerchat 2>/dev/null || true",
        "chmod 600 /etc/rc.conf.d/routerchat 2>/dev/null || true",
        "if [ -f /usr/local/etc/rc.d/configd ]; then /usr/local/etc/rc.d/configd restart; fi",
        "if [ -f /usr/local/opnsense/mvc/script/run_migrations.php ]; then /usr/local/opnsense/mvc/script/run_migrations.php OPNsense/RouterChat; fi",
        "if [ -x /usr/local/sbin/configctl ]; then /usr/local/sbin/configctl template reload OPNsense/RouterChat >/dev/null 2>&1 || true; /usr/local/sbin/configctl routerchat reload_service >/dev/null 2>&1 || true; fi",
        "rm -f /tmp/opnsense_menu_cache.xml /tmp/opnsense_acl_cache.json",
        "if [ -f /usr/local/etc/rc.d/lighttpd ]; then /usr/local/etc/rc.d/lighttpd restart >/dev/null 2>&1 || true; fi",
        "if [ -f /usr/local/etc/rc.configure_plugins ]; then /usr/local/etc/rc.configure_plugins POST_INSTALL; fi",
        "",
    ]
)
PRE_DEINSTALL = "\n".join(
    [
        "if [ -x /usr/local/etc/rc.d/routerchat ]; then /usr/local/etc/rc.d/routerchat onestop >/dev/null 2>&1 || true; fi",
        "if [ -x /usr/local/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py ]; then rm -f /var/run/routerchat/routerchat-internal.sock /var/run/routerchat/routerchat.sock /var/run/routerchat/routerchat.pid; fi",
        "",
    ]
)
POST_DEINSTALL = "\n".join(
    [
        "rm -f /etc/rc.conf.d/routerchat /usr/local/etc/routerchat/config.toml",
        "rm -rf /usr/local/share/routerchat /usr/local/etc/routerchat",
        "rm -f /tmp/opnsense_menu_cache.xml /tmp/opnsense_acl_cache.json",
        "if [ -f /usr/local/etc/rc.configure_plugins ]; then /usr/local/etc/rc.configure_plugins POST_DEINSTALL; fi",
        "if [ -f /usr/local/etc/rc.d/lighttpd ]; then /usr/local/etc/rc.d/lighttpd restart >/dev/null 2>&1 || true; fi",
        "",
    ]
)

B32 = "ybndrfg8ejkmcpqxot1uwisza345h769"


def legacy_base32(data: bytes) -> str:
    """pkg's historical *_BASE32 encoder (LSB-first, z-base-32 alphabet)."""
    out: list[str] = []
    remain = -1
    for i, byte in enumerate(data):
        m = i % 5
        if m == 0:
            x = byte
            remain = byte >> 5
            out.append(B32[x & 0x1F])
        elif m == 1:
            x = remain | (byte << 3)
            out.append(B32[x & 0x1F])
            out.append(B32[(x >> 5) & 0x1F])
            remain = x >> 10
        elif m == 2:
            x = remain | (byte << 1)
            out.append(B32[x & 0x1F])
            remain = x >> 5
        elif m == 3:
            x = remain | (byte << 4)
            out.append(B32[x & 0x1F])
            out.append(B32[(x >> 5) & 0x1F])
            remain = (x >> 10) & 0x3
        elif m == 4:
            x = remain | (byte << 2)
            out.append(B32[x & 0x1F])
            out.append(B32[(x >> 5) & 0x1F])
            remain = -1
    if remain >= 0:
        out.append(B32[remain])
    return "".join(out)


def file_sum(path: pathlib.Path) -> str:
    data = path.read_bytes()
    return "2$" + legacy_base32(hashlib.blake2b(data).digest())


def arch_for_abi(abi: str) -> str:
    # FreeBSD:14:amd64 -> freebsd:14:x86:64
    parts = abi.split(":")
    if len(parts) != 3:
        return "freebsd:14:x86:64"
    major = parts[1]
    machine = parts[2]
    if machine in ("amd64", "x86_64"):
        arch = "x86:64"
    elif machine in ("arm64", "aarch64"):
        arch = "aarch64"
    elif machine == "i386":
        arch = "x86:32"
    else:
        arch = machine
    return f"freebsd:{major}:{arch}"


def zstd_compress(data: bytes, level: int = 19) -> bytes:
    if _zstd is not None and hasattr(_zstd, "compress"):
        try:
            return _zstd.compress(data, level=level)
        except TypeError:
            return _zstd.compress(data)
    if _zstd is not None and hasattr(_zstd, "ZstdCompressor"):
        return _zstd.ZstdCompressor(level=level).compress(data)
    proc = subprocess.run(
        ["zstd", "-q", "-c", f"-{level}"],
        input=data,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"zstd failed: {proc.stderr.decode(errors='replace')}")
    return proc.stdout


def add_tar_bytes(
    tar: tarfile.TarFile,
    name: str,
    data: bytes,
    mode: int,
    mtime: int,
) -> None:
    info = tarfile.TarInfo(name=name)
    info.size = len(data)
    info.mode = mode
    info.mtime = mtime
    info.uid = 0
    info.gid = 0
    info.uname = "root"
    info.gname = "wheel"
    info.type = tarfile.REGTYPE
    tar.addfile(info, io.BytesIO(data))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--stage", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--version", required=True)
    ap.add_argument("--abi", default="FreeBSD:14:amd64")
    args = ap.parse_args()

    stage = pathlib.Path(args.stage)
    out_dir = pathlib.Path(args.out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)

    metadata_names = {"+MANIFEST", "+COMPACT_MANIFEST", "plist", "manifest.json"}
    files = sorted(
        p
        for p in stage.rglob("*")
        if p.is_file() and p.name not in metadata_names and "__pycache__" not in p.parts
    )
    if not files:
        print(f"ERROR: stage {stage} has no files", file=sys.stderr)
        return 1

    source_epoch: int | None = None
    if os.environ.get("SOURCE_DATE_EPOCH"):
        try:
            source_epoch = int(os.environ["SOURCE_DATE_EPOCH"])
        except ValueError:
            source_epoch = None

    file_meta: dict[str, dict[str, object]] = {}
    flatsize = 0
    for path in files:
        rel = path.relative_to(stage).as_posix()
        pkg_path = rel if rel.startswith("/") else "/" + rel
        st = path.stat()
        size = st.st_size
        flatsize += size
        mtime = source_epoch if source_epoch is not None else int(st.st_mtime)
        file_meta[pkg_path] = {
            "sum": file_sum(path),
            "uname": "root",
            "gname": "wheel",
            "perm": f"{st.st_mode & 0o777:04o}",
            "mtime": mtime,
        }

    full_manifest = {
        "name": NAME,
        "origin": ORIGIN,
        "version": args.version,
        "comment": COMMENT,
        "maintainer": MAINTAINER,
        "www": WWW,
        "abi": args.abi,
        "arch": arch_for_abi(args.abi),
        "prefix": "/",
        "flatsize": flatsize,
        "licenses": LICENSES,
        "desc": DESC,
        "categories": CATEGORIES,
        "files": file_meta,
        "scripts": {
            "post-install": POST_INSTALL,
            "pre-deinstall": PRE_DEINSTALL,
            "post-deinstall": POST_DEINSTALL,
        },
    }
    compact_manifest = {
        k: full_manifest[k]
        for k in (
            "name",
            "origin",
            "version",
            "comment",
            "maintainer",
            "www",
            "abi",
            "arch",
            "prefix",
            "flatsize",
            "licenses",
            "desc",
            "categories",
        )
    }
    compact_bytes = json.dumps(compact_manifest, separators=(",", ":")).encode()
    manifest_bytes = json.dumps(full_manifest, separators=(",", ":")).encode()

    tar_buf = io.BytesIO()
    try:
        tar = tarfile.open(fileobj=tar_buf, mode="w", format=tarfile.USTAR_FORMAT)
        add_tar_bytes(tar, "+COMPACT_MANIFEST", compact_bytes, 0o644, 0)
        add_tar_bytes(tar, "+MANIFEST", manifest_bytes, 0o644, 0)
        for path in files:
            rel = path.relative_to(stage).as_posix()
            pkg_path = rel if rel.startswith("/") else "/" + rel
            st = path.stat()
            mtime = source_epoch if source_epoch is not None else int(st.st_mtime)
            add_tar_bytes(tar, pkg_path, path.read_bytes(), st.st_mode & 0o777, mtime)
        tar.close()
    except ValueError as exc:
        # Very long paths can exceed ustar limits; libarchive/pkg support PAX.
        print(f"warning: ustar rejected a path ({exc}); retrying with PAX format", file=sys.stderr)
        tar_buf = io.BytesIO()
        tar = tarfile.open(fileobj=tar_buf, mode="w", format=tarfile.PAX_FORMAT)
        add_tar_bytes(tar, "+COMPACT_MANIFEST", compact_bytes, 0o644, 0)
        add_tar_bytes(tar, "+MANIFEST", manifest_bytes, 0o644, 0)
        for path in files:
            rel = path.relative_to(stage).as_posix()
            pkg_path = rel if rel.startswith("/") else "/" + rel
            st = path.stat()
            mtime = source_epoch if source_epoch is not None else int(st.st_mtime)
            add_tar_bytes(tar, pkg_path, path.read_bytes(), st.st_mode & 0o777, mtime)
        tar.close()

    archive = zstd_compress(tar_buf.getvalue())
    out_path = out_dir / f"{NAME}-{args.version}.pkg"
    out_path.write_bytes(archive)
    digest = hashlib.sha256(archive).hexdigest()
    (out_dir / f"{NAME}-{args.version}.pkg.sha256").write_text(f"{digest}  {out_path.name}\n")

    # Also keep expanded manifests in the stage for inspection/CI validation.
    (stage / "+MANIFEST").write_bytes(manifest_bytes)
    (stage / "+COMPACT_MANIFEST").write_bytes(compact_bytes)
    print(f"built {out_path} ({len(archive)} bytes, {len(files)} files, flatsize {flatsize})")
    print(f"sha256 {digest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
