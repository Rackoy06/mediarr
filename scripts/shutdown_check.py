"""Stops a built Mediarr binary by signal while its database check is running.

Usage: python scripts/shutdown_check.py PATH_TO_BINARY

Windows only, because it makes its account at a console. It uses a temporary directory, a
made-up account and made-up rows, added to the database so that the check takes long enough
to be caught running. If the check is over before the signal, the run fails.
"""

import http.client
import json
import os
import socket
import sqlite3
import subprocess
import sys
import tempfile
from contextlib import closing
from pathlib import Path

from smoke import WINDOWS, launch, stop

PASSWORD = "zebra-quilt-canary-7391"
ROWS = 3_000_000
CHECK = "/api/v1/diagnostics/database-check"


def request(port, method, path, cookie=None, body=None):
    host = f"mediarr.localhost:{port}"
    headers = {"Host": host}
    if method != "GET":
        headers |= {"Origin": f"http://{host}", "X-Mediarr-Request": "1"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    if cookie:
        headers["Cookie"] = cookie
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=20)
    try:
        connection.request(method, path, body, headers)
        response = connection.getresponse()
        return response.status, response.headers, response.read()
    finally:
        connection.close()


def main():
    if not WINDOWS:
        raise SystemExit("NOT VERIFIED: this check runs on Windows only")
    binary = str(Path(sys.argv[1]).resolve())
    helper = Path(__file__).resolve().parent / "make_test_account.py"
    with tempfile.TemporaryDirectory(prefix="mediarr shutdown ") as directory:
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port = probe.getsockname()[1]
        environment = os.environ | {
            "MEDIARR_CONFIG_DIR": directory,
            "MEDIARR_BIND": f"127.0.0.1:{port}",
            "MEDIARR_DEV_SIGNIN": "1",
        }
        subprocess.run([binary, "init"], env=environment, check=True, timeout=30)
        subprocess.run([sys.executable, "-I", "-B", str(helper), binary, directory, "sam"],
                       input=f"{PASSWORD}\n".encode(), check=True, timeout=60)
        Path(directory, "password-blocklist.txt").write_text("made-up entry\n")

        process, _ = launch(binary, environment)
        try:
            body = json.dumps({"username": "sam", "password": PASSWORD})
            status, headers, _ = request(port, "POST", "/api/v1/session", body=body)
            assert status == 200, status
            cookie = headers["set-cookie"].split(";")[0]

            # After start, which would refuse a table it does not know.
            with closing(sqlite3.connect(Path(directory, "mediarr.db"))) as database:
                with database:
                    database.execute("CREATE TABLE filler (x INTEGER PRIMARY KEY, y TEXT UNIQUE)")
                    database.execute(
                        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?) "
                        "INSERT INTO filler SELECT i, hex(randomblob(16)) FROM n", (ROWS,))

            status, _, _ = request(port, "POST", CHECK, cookie, "{}")
            assert status == 202, status
            _, _, found = request(port, "GET", CHECK, cookie)
            assert json.loads(found)["state"] == "running", found

            taken, log = stop(process)
            assert "database check ended outcome=Cancelled" in log, log
            assert "had not stopped" not in log, log
            assert taken < 5, taken
            print(f"ok  stopped during a running check in {taken:.2f} s, exit 0, check cancelled")
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()

        # Needs the directory lock; the filler table is why it does not pass.
        after = subprocess.run([binary, "inspect"], env=environment, capture_output=True, timeout=120)
        assert b"tables are not as expected" in after.stdout + after.stderr, after
        print("ok  the lock was released")
    print("Shutdown check passed.")


if __name__ == "__main__":
    main()
