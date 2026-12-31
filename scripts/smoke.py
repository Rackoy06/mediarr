"""Starts a built Mediarr binary with a temporary configuration directory and checks it.

Usage: python scripts/smoke.py PATH_TO_BINARY
"""

import http.client
import json
import os
import re
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

WINDOWS = os.name == "nt"


def get(port, path, method="GET"):
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
    try:
        connection.request(method, path)
        response = connection.getresponse()
        return response.status, response.headers.get("content-type", ""), response.read()
    finally:
        connection.close()


def launch(binary, environment):
    """Starts a server and returns it with its first "listening" or failure line."""
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if WINDOWS else 0
    process = subprocess.Popen([binary], env=environment, stderr=subprocess.PIPE, creationflags=flags)
    watchdog = threading.Timer(10, process.kill)
    watchdog.start()
    try:
        for line in iter(process.stderr.readline, b""):
            text = line.decode()
            if "Mediarr is listening" in text or "Cannot listen on" in text:
                return process, text
        process.wait()
        raise SystemExit(f"server did not start, exit code {process.returncode}")
    except BaseException:
        process.kill()
        process.wait()
        raise
    finally:
        watchdog.cancel()


def start(binary, environment):
    """Starts a server on a port chosen by the operating system."""
    process, line = launch(binary, environment)
    address = re.search(r"address=127\.0\.0\.1:(\d+)", line)
    if not address:
        process.kill()
        process.wait()
        raise SystemExit(f"no address in the server's log line: {line}")
    return process, int(address[1])


def check_default_port(binary, environment):
    environment = {key: value for key, value in environment.items() if key != "MEDIARR_BIND"}
    process, line = launch(binary, environment)
    try:
        if "Cannot listen on" in line:
            process.wait(timeout=5)
            print("SKIP default port: 127.0.0.1:8967 is not available on this machine")
            return
        assert "address=127.0.0.1:8967" in line, line
        assert get(8967, "/api/v1/health")[0] == 200
        assert subprocess.run([binary, "healthcheck"], env=environment, timeout=10).returncode == 0
        stop(process)
        print("ok  default address 127.0.0.1:8967")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()


def stop(process):
    """Asks the server to stop the way a console or Docker would; returns the seconds taken."""
    started = time.monotonic()
    process.send_signal(signal.CTRL_BREAK_EVENT if WINDOWS else signal.SIGTERM)
    log = process.communicate(timeout=9)[1].decode()
    assert process.returncode == 0, (process.returncode, log)
    return time.monotonic() - started, log


def main():
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="mediarr smoke ") as directory:
        environment = os.environ | {
            "MEDIARR_CONFIG_DIR": directory,
            "MEDIARR_BIND": "127.0.0.1:0",
        }
        sentinel = Path(directory, "keep.txt")
        sentinel.write_text("unchanged")

        listed = subprocess.run([binary, "modules"], env=environment, capture_output=True, timeout=10)
        assert listed.returncode == 0 and listed.stdout.startswith(b"0 of 9 modules"), listed
        assert not Path(directory, "mediarr.db").exists()
        print("ok  modules listed without a database")

        refused = subprocess.run([binary], env=environment, capture_output=True, timeout=10)
        assert refused.returncode == 1 and b"mediarr init" in refused.stderr, refused
        assert not Path(directory, "mediarr.db").exists()
        assert subprocess.run([binary, "init"], env=environment, timeout=10).returncode == 0
        print("ok  starts only after init")

        process, port = start(binary, environment)
        try:
            status, kind, body = get(port, "/api/v1/health")
            assert (status, kind, json.loads(body)) == (200, "application/json", {"status": "ok"})
            print("ok  liveness")

            for method, path, expected in [
                ("GET", "/api/v1/missing", 404),
                ("POST", "/api/v1/health", 405),
            ]:
                status, kind, body = get(port, path, method)
                assert (status, kind) == (expected, "application/json"), (path, status, kind)
                assert set(json.loads(body)["error"]) == {"code", "message"}
            print("ok  API errors are JSON")

            status, kind, body = get(port, "/")
            assert status == 200 and kind.startswith("text/html"), (status, kind)
            links = re.findall(r'(?:src|href)="(/[^"]+)"', body.decode())
            assert len(links) >= 3, links
            for link in links:
                assert get(port, link)[0] == 200, link
            print(f"ok  page and {len(links)} linked files")

            for path in ["/../Cargo.toml", "/%2e%2e/Cargo.toml", "/assets/missing.js"]:
                assert get(port, path)[0] == 404, path
            print("ok  missing files and traversal")

            actual = environment | {"MEDIARR_BIND": f"127.0.0.1:{port}"}
            check = subprocess.run([binary, "healthcheck"], env=actual, timeout=10)
            assert check.returncode == 0
            print("ok  healthcheck command")

            taken, _ = stop(process)
            assert taken < 2, taken
            print(f"ok  idle shutdown in {taken:.2f} s, exit 0")

            process, port = start(binary, environment)
            with socket.create_connection(("127.0.0.1", port)) as stuck:
                stuck.sendall(b"GET / HTTP/1.1\r\n")
                time.sleep(0.2)
                taken, _ = stop(process)
            assert taken < 8, taken
            print(f"ok  shutdown with an unfinished request in {taken:.2f} s, exit 0")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()

        check_default_port(binary, environment)

        left = sorted(os.listdir(directory))
        assert left == ["keep.txt", "mediarr.db", "mediarr.lock"], left
        assert sentinel.read_text() == "unchanged"
        print("ok  only the database and lock were added")
    print("Smoke passed.")


if __name__ == "__main__":
    main()
