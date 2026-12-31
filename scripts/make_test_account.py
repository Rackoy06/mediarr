"""Creates a made-up administrator in a disposable directory, for browser_check.mjs.

Usage: python -I scripts/make_test_account.py PATH_TO_BINARY DIRECTORY NAME

The made-up password is read as one line from standard input, so that it is not on a
command line. This is a test fixture, not a way to set up Mediarr: never give it a real
password. It refuses a directory outside the temporary directory. To create a real
account, type `mediarr admin create` at a terminal yourself.
"""

import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from console_check import Console  # noqa: E402


def main():
    binary, directory, name = sys.argv[1:]
    if Path(tempfile.gettempdir()).resolve() not in Path(directory).resolve().parents:
        raise SystemExit("refused: the directory is not under the temporary directory")
    password = sys.stdin.readline().rstrip("\r\n")
    with Console() as console:
        answer = console.line(password)
        code, screen = console.run(binary, directory, [
            ("User name:", console.line(name)), ("Password:", answer),
            ("Password again:", answer)])
        if code != 0:
            raise SystemExit(screen)


if __name__ == "__main__":
    main()
