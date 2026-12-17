#!/usr/bin/env python3
"""Offline tests for the configd helper (routerchat-ctl.py) over a fake socket."""
import argparse
import importlib.util
import json
import pathlib
import socket
import sys
import tempfile
import threading

ROOT = pathlib.Path(__file__).resolve().parent.parent
CTL_PATH = ROOT / "src/opnsense/scripts/OPNsense/RouterChat/routerchat-ctl.py"

spec = importlib.util.spec_from_file_location("routerchat_ctl", CTL_PATH)
ctl = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ctl)


class FakeDaemon:
    def __init__(self, path, response_body, status="200 OK", chunked=False):
        self.path = path
        self.response_body = response_body
        self.status = status
        self.chunked = chunked
        self.requests = []
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.bind(str(path))
        self.sock.listen(5)
        self.thread = threading.Thread(target=self.run, daemon=True)

    def start(self):
        self.thread.start()

    def run(self):
        try:
            conn, _ = self.sock.accept()
        except OSError:
            return
        with conn:
            data = b""
            while b"\r\n\r\n" not in data:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                data += chunk
            head, _, body = data.partition(b"\r\n\r\n")
            # Content-Length body may arrive in a second recv.
            headers = head.decode("latin1").split("\r\n")
            request_line = headers[0]
            clen = 0
            for h in headers[1:]:
                if h.lower().startswith("content-length:"):
                    clen = int(h.split(":", 1)[1].strip())
            while len(body) < clen:
                chunk = conn.recv(4096)
                if not chunk:
                    break
                body += chunk
            self.requests.append(
                {"line": request_line, "body": body.decode("utf-8", errors="replace")}
            )
            payload = json.dumps(self.response_body).encode()
            if self.chunked:
                framed = b""
                mid = max(1, len(payload) // 2)
                for part in (payload[:mid], payload[mid:]):
                    framed += f"{len(part):x}\r\n".encode() + part + b"\r\n"
                framed += b"0\r\n\r\n"
                raw = (
                    f"HTTP/1.1 {self.status}\r\nContent-Type: application/json\r\n"
                    "Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
                ).encode() + framed
            else:
                raw = (
                    f"HTTP/1.1 {self.status}\r\nContent-Type: application/json\r\n"
                    f"Content-Length: {len(payload)}\r\nConnection: close\r\n\r\n"
                ).encode() + payload
            conn.sendall(raw)

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass


def with_daemon(response, **kwargs):
    tmp = tempfile.TemporaryDirectory()
    path = pathlib.Path(tmp.name) / "routerchat-internal.sock"
    daemon = FakeDaemon(path, response, **kwargs)
    ctl.SOCKET_PATH = str(path)
    daemon.start()
    return tmp, daemon


def main():
    failures = []

    def check(cond, msg):
        if not cond:
            failures.append(msg)

    # Successful mint over Unix socket.
    tmp, daemon = with_daemon(
        {"token": "tok-123", "user": "alice", "scopes": ["ask", "configure"], "ttl_secs": 3600}
    )
    try:
        result = ctl.cmd_mint(argparse.Namespace(user="alice", scopes="ask,configure"))
        check(result.get("ok") is True, f"mint should succeed: {result}")
        check(result.get("token") == "tok-123", "mint token mismatch")
        check(result.get("ttl_secs") == 3600, "mint ttl mismatch")
        check(result.get("user") == "alice", "mint user mismatch")
        req = daemon.requests[0]
        check(req["line"].startswith("POST /mint "), f"unexpected request line: {req['line']}")
        body = json.loads(req["body"])
        check(body == {"user": "alice", "scopes": ["ask", "configure"]}, f"unexpected mint body: {body}")
    finally:
        daemon.close()
        tmp.cleanup()

    # Validation fails before touching the socket.
    res = ctl.cmd_mint(argparse.Namespace(user="bad user", scopes="ask"))
    check(res.get("ok") is False, "bad username should fail")
    res = ctl.cmd_mint(argparse.Namespace(user="alice", scopes="ask,root"))
    check(res.get("ok") is False, "unknown scope should fail")

    # Error envelope from daemon propagates as ok=false.
    tmp, daemon = with_daemon({"error": "token mint refused"}, status="400 Bad Request")
    try:
        res = ctl.cmd_mint(argparse.Namespace(user="alice", scopes="ask"))
        check(res.get("ok") is False, f"daemon error should be surfaced: {res}")
        check("token mint refused" in res.get("error", ""), "error message lost")
    finally:
        daemon.close()
        tmp.cleanup()

    # Status works, including a chunked response body.
    tmp, daemon = with_daemon(
        {"ok": True, "service": "routerchat", "version": "0.1.0"}, chunked=True
    )
    try:
        res = ctl.cmd_status(None)
        check(res.get("ok") is True, f"status should succeed: {res}")
        check(res["data"]["service"] == "routerchat", "status payload mismatch")
    finally:
        daemon.close()
        tmp.cleanup()

    # Missing socket -> actionable error, ok=false.
    ctl.SOCKET_PATH = "/tmp/does-not-exist-routerchat.sock"
    res = ctl.cmd_status(None)
    check(res.get("ok") is False, "missing socket should fail")
    check("not reachable" in res.get("error", ""), "missing socket error message")

    # chunked decoder edge cases.
    check(ctl.decode_chunked(b"3\r\nabc\r\n0\r\n\r\n") == b"abc", "chunked decode single chunk")
    check(ctl.decode_chunked(b"2\r\nhi\r\n2\r\n!!\r\n0\r\n\r\n") == b"hi!!", "chunked decode multi")

    # config.xml enabled parsing.
    old_xml = ctl.CONFIG_XML
    try:
        with tempfile.TemporaryDirectory() as td:
            p = pathlib.Path(td) / "config.xml"
            p.write_text("<opnsense><OPNsense><RouterChat><general><enabled>0</enabled></general></RouterChat></OPNsense></opnsense>")
            ctl.CONFIG_XML = str(p)
            check(ctl.read_enabled() is False, "enabled=0 should parse false")
            p.write_text("<opnsense><OPNsense><RouterChat><general><enabled>1</enabled></general></RouterChat></OPNsense></opnsense>")
            check(ctl.read_enabled() is True, "enabled=1 should parse true")
            p.write_text("<opnsense></opnsense>")
            check(ctl.read_enabled() is True, "missing node should default enabled")
    finally:
        ctl.CONFIG_XML = old_xml

    # apply without rc script reports an error instead of crashing.
    old_rc = ctl.RC_SCRIPT
    try:
        ctl.RC_SCRIPT = "/tmp/routerchat-rc-missing"
        res = ctl.cmd_apply(None)
        check(res.get("ok") is False, "apply without rc script should fail")
    finally:
        ctl.RC_SCRIPT = old_rc

    if failures:
        print("FAILURES:")
        for f in failures:
            print(" -", f)
        return 1
    print("test_routerchat_ctl: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
