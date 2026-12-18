#!/usr/bin/env python3
"""Unit test for scripts/make_pkg.py's cross-platform FreeBSD .pkg builder."""
from __future__ import annotations

import hashlib
import io
import json
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))
import make_pkg  # noqa: E402


def decompress_pkg(data: bytes) -> bytes | None:
    try:
        import compression.zstd as zstd

        return zstd.decompress(data)
    except Exception:
        pass
    if shutil.which("zstd") or shutil.which("unzstd"):
        proc = subprocess.run(
            ["zstd", "-d", "-q", "-c"],
            input=data,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        if proc.returncode == 0:
            return proc.stdout
    return None


def main() -> int:
    failures: list[str] = []

    # Known legacy-z-base-32 checksum vector (verified against a real pkg archive).
    sample = b"hello routerchat\n"
    digest = hashlib.blake2b(sample).digest()
    encoded = make_pkg.legacy_base32(digest)
    expected = "js63foggnura16iqf3m8j18hzfefkggfuik96h4s9jzhf7h1ch5fhcg8kpoyscbniyjeuziauhn6zc3yd58u9qqrnjr4rg7a4g53h7y"
    if encoded != expected:
        failures.append(f"legacy base32 checksum mismatch: {encoded}")
    if make_pkg.arch_for_abi("FreeBSD:14:amd64") != "freebsd:14:x86:64":
        failures.append("arch_for_abi amd64 mapping wrong")
    if make_pkg.arch_for_abi("FreeBSD:15:amd64") != "freebsd:15:x86:64":
        failures.append("arch_for_abi FreeBSD 15 mapping wrong")

    with tempfile.TemporaryDirectory() as tmp:
        tmp_path = pathlib.Path(tmp)
        stage = tmp_path / "stage"
        bin_dir = stage / "usr/local/bin"
        bin_dir.mkdir(parents=True)
        script = bin_dir / "hello"
        script.write_bytes(sample)
        script.chmod(0o755)
        etc = stage / "etc"
        etc.mkdir()
        (etc / "hello.conf").write_text("ok\n")
        (stage / "+MANIFEST").write_text("stale")
        out = tmp_path / "out"

        proc = subprocess.run(
            [
                sys.executable,
                str(ROOT / "scripts/make_pkg.py"),
                "--stage",
                str(stage),
                "--out-dir",
                str(out),
                "--version",
                "9.9.9",
                "--abi",
                "FreeBSD:14:amd64",
            ],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            print(proc.stdout)
            print(proc.stderr)
            return 1
        pkg = out / "os-routerchat-9.9.9.pkg"
        if not pkg.is_file():
            failures.append("package file missing")
        raw = pkg.read_bytes() if pkg.is_file() else b""
        if not raw.startswith(b"\x28\xb5\x2f\xfd"):
            failures.append("package is not zstd-compressed")
        dec = decompress_pkg(raw)
        if dec is None:
            print("test_pkg_builder: skipped archive inspection (no zstd decompressor available)")
        else:
            tar = tarfile.open(fileobj=io.BytesIO(dec), mode="r:")
            names = tar.getnames()
            if names[:2] != ["+COMPACT_MANIFEST", "+MANIFEST"]:
                failures.append(f"unexpected metadata order: {names[:2]}")
            if "/usr/local/bin/hello" not in names:
                failures.append("staged file missing from archive")
            manifest = json.loads(tar.extractfile("+MANIFEST").read())
            compact = json.loads(tar.extractfile("+COMPACT_MANIFEST").read())
            if manifest.get("version") != "9.9.9" or manifest.get("abi") != "FreeBSD:14:amd64":
                failures.append("manifest version/abi wrong")
            if "files" in compact or "scripts" in compact:
                failures.append("compact manifest must not include files/scripts")
            if sorted(manifest.keys()) != sorted(
                ["abi", "arch", "categories", "comment", "desc", "files", "flatsize", "licenses",
                 "maintainer", "name", "origin", "prefix", "scripts", "version", "www"]
            ):
                failures.append("manifest key set differs from pkgng layout")
            entry = manifest["files"].get("/usr/local/bin/hello")
            if not entry:
                failures.append("file entry missing from manifest")
            else:
                expected_sum = "2$" + make_pkg.legacy_base32(hashlib.blake2b(sample).digest())
                if entry.get("sum") != expected_sum:
                    failures.append("checksum mismatch in manifest")
                if entry.get("perm") != "0755":
                    failures.append("executable mode not preserved")
            if manifest.get("flatsize") != len(sample) + len(b"ok\n"):
                failures.append("flatsize mismatch")
            for key in ["post-install", "pre-deinstall", "post-deinstall"]:
                if key not in manifest.get("scripts", {}):
                    failures.append(f"missing install script {key}")
            if tar.extractfile("/usr/local/bin/hello").read() != sample:
                failures.append("packed file content mismatch")

        sha = out / "os-routerchat-9.9.9.pkg.sha256"
        if not sha.is_file() or hashlib.sha256(raw).hexdigest() not in sha.read_text():
            failures.append("sha256 sidecar missing or wrong")

    if failures:
        print("test_pkg_builder: FAILURES")
        for f in failures:
            print(" -", f)
        return 1
    print("test_pkg_builder: all checks passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
