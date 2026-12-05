#!/usr/bin/env python3
"""Smoke-test an isolated NAS container stack (never a production database)."""

import argparse
import json
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path


def request(base, path, payload=None, token=None, headers=None):
    headers = {"Content-Type": "application/json", **(headers or {})}
    if token:
        headers["Authorization"] = "Bearer " + token
    req = urllib.request.Request(
        base.rstrip("/") + path,
        data=json.dumps(payload).encode() if payload is not None else None,
        headers=headers,
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as reply:
            return reply.status, reply.headers, reply.read()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", required=True)
    parser.add_argument("--env-file", type=Path)
    parser.add_argument("--web-dir", type=Path)
    parser.add_argument("--after-restart", action="store_true")
    parser.add_argument("--expect-database-down", action="store_true")
    parser.add_argument("--setup-code-command", help="prints the one-time setup code (e.g. docker compose exec ... cat)")
    args = parser.parse_args()

    if args.expect_database_down:
        assert request(args.url, "/api/health")[0] == 200, "Liveness must remain available"
        status, _, body = request(args.url, "/api/ready")
        assert status == 503 and json.loads(body)["ok"] is False, "Readiness must detect database failure"
        print("Database failure correctly returns 503 readiness and 200 liveness")
        return

    if not args.env_file or not args.web_dir:
        parser.error("--env-file and --web-dir are required for bootstrap checks")
    for attempt in range(60):
        try:
            status, _, body = request(args.url, "/api/ready")
            if status == 200 and json.loads(body).get("ok") is True:
                break
        except (OSError, ValueError):
            pass
        time.sleep(2)
    else:
        raise RuntimeError("The isolated deployment never became ready")

    status, headers, body = request(args.url, "/")
    assert status == 200 and "text/html" in headers.get("Content-Type", "")
    assert b"Service 5 Management" in body, "The compiled frontend must be served"
    wasm = next(args.web_dir.rglob("*.wasm"))
    status, headers, body = request(args.url, "/" + wasm.relative_to(args.web_dir).as_posix())
    assert status == 200 and body.startswith(b"\x00asm"), "The real WebAssembly bundle must be served"
    assert "application/wasm" in headers.get("Content-Type", "")
    options = json.loads(request(args.url, "/api/auth/options")[2])
    assert not options.get("demo_accounts") and not options.get("demo_password"), "Demo accounts must stay hidden"

    env = dict(
        line.split("=", 1)
        for line in args.env_file.read_text().splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    )
    # This isolated stack's administrator; the password only needs to be stable across the restart check.
    admin = {"name": "CI Administrator", "username": "ci.admin", "password": "ci-admin-" + env["SITEMONITOR_DATA_KEY"][:24]}
    for name in ("marco", "victoria", "jun", "ana"):
        assert request(args.url, "/api/auth/login", {"username": name, "password": "SiteMonitor-demo"})[0] == 401, \
            "Production must never contain demo accounts"
    https = {"X-Forwarded-Proto": "https"}
    if args.after_restart:
        assert options.get("setup_needed") is False, "First-time setup must not reopen after recreation"
        status, _, _ = request(args.url, "/api/setup", {**admin, "code": "ANY"}, headers=https)
        assert status == 403, "Setup must stay closed once done"
    else:
        assert options.get("setup_needed") is True, "A fresh production database must wait for first-time setup"
        if not args.setup_code_command:
            parser.error("--setup-code-command is required for the first-time setup check")
        code = subprocess.run(args.setup_code_command, shell=True, check=True, capture_output=True, text=True).stdout.strip()
        status, _, _ = request(args.url, "/api/setup", {**admin, "code": code})
        assert status == 403, "Production setup must be refused over plain HTTP"
        status, _, body = request(args.url, "/api/setup", {**admin, "code": code}, headers=https)
        assert status == 200, "The installer must be able to create the first administrator over HTTPS"
        user = json.loads(body)["user"]
        assert user["role"] == "OfficeAdmin" and not user["must_change_password"], "Setup creates a ready Office Admin"
    status, _, body = request(args.url, "/api/auth/login", {"username": admin["username"], "password": admin["password"]})
    assert status == 200, "The administrator created at setup must be able to sign in"
    print("Rust server, database, WebAssembly, first-time setup and production account checks passed")


if __name__ == "__main__":
    main()
