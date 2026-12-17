#!/usr/local/bin/python3
"""Configd helper for the OPNsense os-routerchat plugin.

Bridges configd actions to the RouterChat daemon's private Unix socket and
reloads/stops the service from the rendered plugin settings. Handled errors
are printed as {"ok": false, "error": "..."} on stdout with exit status 0,
because configd's script_output action discards stdout on non-zero exits.
"""
import argparse
import json
import re
import socket
import subprocess
import sys
import xml.etree.ElementTree as ET

SOCKET_PATH = "/var/run/routerchat/routerchat-internal.sock"
RC_SCRIPT = "/usr/local/etc/rc.d/routerchat"
CONFIG_XML = "/conf/config.xml"
USER_RE = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_.@+-]{0,63}$")


def unix_request(method, path, payload=None, timeout=6.0):
    body = b"" if payload is None else json.dumps(payload).encode()
    head = (
        f"{method} {path} HTTP/1.1\r\n"
        "Host: localhost\r\n"
        "Connection: close\r\n"
        "Accept: application/json\r\n"
        "Content-Type: application/json\r\n"
        f"Content-Length: {len(body)}\r\n\r\n"
    ).encode()
    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.settimeout(timeout)
    try:
        sock.connect(SOCKET_PATH)
        sock.sendall(head + body)
        chunks = []
        while True:
            try:
                chunk = sock.recv(65536)
            except socket.timeout:
                break
            if not chunk:
                break
            chunks.append(chunk)
    finally:
        sock.close()
    raw = b"".join(chunks)
    if b"\r\n\r\n" not in raw:
        raise RuntimeError("truncated response from RouterChat daemon")
    header, data = raw.split(b"\r\n\r\n", 1)
    first = header.split(b"\r\n", 1)[0].decode("latin1")
    parts = first.split(" ", 2)
    status = int(parts[1]) if len(parts) > 1 and parts[1].isdigit() else 0
    if b"transfer-encoding: chunked" in header.lower():
        data = decode_chunked(data)
    try:
        decoded = json.loads(data.decode("utf-8") or "{}")
    except Exception:
        decoded = {"raw": data.decode("utf-8", errors="replace")[:2000]}
    if 200 <= status < 300:
        return True, decoded
    return False, decoded


def decode_chunked(data):
    out = bytearray()
    pos = 0
    while pos < len(data):
        end = data.find(b"\r\n", pos)
        if end == -1:
            break
        try:
            size = int(data[pos:end].split(b";", 1)[0], 16)
        except ValueError:
            break
        pos = end + 2
        if size == 0:
            break
        out.extend(data[pos : pos + size])
        pos += size + 2
    return bytes(out)


def cmd_mint(args):
    if not USER_RE.match(args.user):
        return {"ok": False, "error": "invalid username"}
    scopes = [s.strip().lower() for s in args.scopes.split(",") if s.strip()]
    if not scopes:
        return {"ok": False, "error": "at least one scope is required"}
    for scope in scopes:
        if scope not in ("ask", "configure"):
            return {"ok": False, "error": f"unknown scope '{scope}'"}
    try:
        ok, decoded = unix_request("POST", "/mint", {"user": args.user, "scopes": scopes})
    except Exception as exc:
        return {"ok": False, "error": f"RouterChat daemon is not reachable: {exc}"}
    if not ok:
        error = decoded.get("error") if isinstance(decoded, dict) else None
        return {"ok": False, "error": error or "token mint failed"}
    return {
        "ok": True,
        "token": decoded.get("token", ""),
        "user": decoded.get("user", args.user),
        "scopes": decoded.get("scopes", scopes),
        "ttl_secs": decoded.get("ttl_secs", 3600),
    }


def cmd_status(_args):
    try:
        ok, decoded = unix_request("GET", "/healthz", timeout=3.0)
    except Exception as exc:
        return {"ok": False, "error": f"RouterChat daemon is not reachable: {exc}"}
    if not ok:
        return {"ok": False, "error": "status check failed", "data": decoded}
    return {"ok": True, "data": decoded}


def read_enabled():
    try:
        root = ET.parse(CONFIG_XML).getroot()
        node = root.find("./OPNsense/RouterChat/general/enabled")
        if node is None or node.text is None:
            return True
        return node.text.strip() != "0"
    except Exception:
        return True


def cmd_apply(_args):
    enabled = read_enabled()
    if not __import__("os").path.exists(RC_SCRIPT):
        return {"ok": False, "error": "rc.d script is not installed"}
    action = "onerestart" if enabled else "onestop"
    try:
        proc = subprocess.run(
            [RC_SCRIPT, action],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=25,
            check=False,
        )
    except Exception as exc:
        return {"ok": False, "error": str(exc)}
    if proc.returncode != 0:
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        return {"ok": False, "error": f"service {action} failed: {err or proc.returncode}"}
    return {"ok": True, "action": action, "enabled": enabled}


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    p_mint = sub.add_parser("mint")
    p_mint.add_argument("--user", required=True)
    p_mint.add_argument("--scopes", required=True)
    sub.add_parser("status")
    sub.add_parser("apply")
    args = parser.parse_args()
    try:
        if args.command == "mint":
            result = cmd_mint(args)
        elif args.command == "status":
            result = cmd_status(args)
        else:
            result = cmd_apply(args)
    except Exception as exc:
        result = {"ok": False, "error": str(exc)}
    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())
