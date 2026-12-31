"""Types into a hidden Windows console to check `mediarr admin create`.

Usage: python -I scripts/console_check.py PATH_TO_BINARY

Uses temporary directories and made-up credentials only. Checks that nothing typed as a
password reaches the screen, that Ctrl+C cancels, and that the console mode is restored.
It cannot show what a person's terminal emulator itself does.
"""

import ctypes
import msvcrt
import os
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes
from pathlib import Path

PASSWORD = "zebra-quilt-canary-7391"
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
kernel32.CreateFileW.restype = wintypes.HANDLE


class Coord(ctypes.Structure):
    _fields_ = [("x", wintypes.SHORT), ("y", wintypes.SHORT)]


class BufferInfo(ctypes.Structure):
    _fields_ = [("size", Coord), ("cursor", Coord), ("attributes", wintypes.WORD),
                ("window", wintypes.SHORT * 4), ("maximum", Coord)]


class KeyEvent(ctypes.Structure):
    _fields_ = [("down", wintypes.BOOL), ("repeat", wintypes.WORD), ("key", wintypes.WORD),
                ("scan", wintypes.WORD), ("char", wintypes.WCHAR), ("control", wintypes.DWORD)]


class Record(ctypes.Structure):
    class Event(ctypes.Union):
        _fields_ = [("key", KeyEvent), ("padding", ctypes.c_byte * 16)]

    _fields_ = [("type", wintypes.WORD), ("event", Event)]


class MemoryCounters(ctypes.Structure):
    _fields_ = [("size", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
        (name, ctypes.c_size_t) for name in (
            "peak_working_set", "working_set", "peak_paged", "paged", "peak_nonpaged",
            "nonpaged", "pagefile", "peak_pagefile")]


def peak_memory(process):
    counters = MemoryCounters(size=ctypes.sizeof(MemoryCounters))
    require(ctypes.WinDLL("psapi", use_last_error=True).GetProcessMemoryInfo(
        wintypes.HANDLE(int(process._handle)), ctypes.byref(counters), counters.size))
    return counters.peak_working_set


def require(result):
    if not result:
        raise ctypes.WinError(ctypes.get_last_error())
    return result


class Console:
    """A new hidden console, kept open by an idle process, that this script is attached to."""

    def __enter__(self):
        hidden = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=0)
        self.keeper = subprocess.Popen(
            [sys.executable, "-I", "-c", "import time; time.sleep(120)"],
            creationflags=subprocess.CREATE_NEW_CONSOLE, startupinfo=hidden,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        kernel32.FreeConsole()
        for _ in range(100):
            if kernel32.AttachConsole(self.keeper.pid):
                break
            time.sleep(0.05)
        else:
            raise SystemExit("could not attach to the new console")
        self.files = []
        for name in ("CONIN$", "CONOUT$"):
            handle = kernel32.CreateFileW(name, 0xC0000000, 3, None, 3, 0, None)
            assert handle != wintypes.HANDLE(-1).value, name
            self.files.append(msvcrt.open_osfhandle(handle, os.O_RDWR))
        return self

    def __exit__(self, *_):
        for file in self.files:
            os.close(file)
        kernel32.FreeConsole()
        self.keeper.kill()
        self.keeper.wait()

    def handle(self, index):
        return wintypes.HANDLE(msvcrt.get_osfhandle(self.files[index]))

    def mode(self):
        mode = wintypes.DWORD()
        require(kernel32.GetConsoleMode(self.handle(0), ctypes.byref(mode)))
        return mode.value

    def screen(self):
        info = BufferInfo()
        require(kernel32.GetConsoleScreenBufferInfo(self.handle(1), ctypes.byref(info)))
        lines = []
        for row in range(info.cursor.y + 1):
            line = ctypes.create_unicode_buffer(info.size.x + 1)
            read = wintypes.DWORD()
            require(kernel32.ReadConsoleOutputCharacterW(
                self.handle(1), line, info.size.x, Coord(0, row), ctypes.byref(read)))
            lines.append(line.value.rstrip())
        return "\n".join(lines)

    def press(self, char, key=0, control=0):
        records = (Record * 2)()
        for record, down in zip(records, (1, 0)):
            record.type = 1
            record.event.key = KeyEvent(down, 1, key, 0, char, control)
        written = wintypes.DWORD()
        require(kernel32.WriteConsoleInputW(self.handle(0), records, 2, ctypes.byref(written)))

    def type(self, text):
        units = text.encode("utf-16-le")
        for index in range(0, len(units), 2):
            self.press(chr(int.from_bytes(units[index:index + 2], "little")))

    def enter(self):
        self.press("\r", key=0x0D)

    def run(self, binary, directory, steps, command="create"):
        """Answers each expected prompt, then returns the exit code and the screen."""
        before = self.mode()
        # Earlier runs stay on the screen, so a prompt is new only if its count has grown.
        earlier = self.screen()
        process = subprocess.Popen(
            [binary, "admin", command], env=os.environ | {"MEDIARR_CONFIG_DIR": directory},
            stdin=self.files[0], stdout=self.files[1], stderr=self.files[1])
        try:
            for prompt, answer in steps:
                self.wait_for(prompt, earlier.count(prompt), process)
                answer()
            answered = time.monotonic()
            code = process.wait(timeout=20)
            # From the last answer to exit, which for a new account covers the hashing.
            self.seconds, self.peak = time.monotonic() - answered, peak_memory(process)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
        screen = self.screen()
        assert self.mode() == before, f"console mode changed: {before:#x} to {self.mode():#x}"
        return code, screen

    def wait_for(self, prompt, seen, process):
        deadline = time.monotonic() + 20
        while self.screen().count(prompt) <= seen:
            assert process.poll() is None and time.monotonic() < deadline, self.screen()
            time.sleep(0.05)

    def line(self, text):
        def answer():
            self.type(text)
            self.enter()
        return answer


def scenario(binary, check):
    with tempfile.TemporaryDirectory(prefix="mediarr console ") as directory:
        environment = os.environ | {"MEDIARR_CONFIG_DIR": directory}
        # After the first scenario this process has left its own console, so an inherited
        # standard input may no longer be a usable handle.
        subprocess.run([binary, "init"], env=environment, check=True, capture_output=True,
                       stdin=subprocess.DEVNULL, timeout=30)
        with Console() as console:
            check(console, directory)


def main():
    """Runs each scenario in a process of its own.

    A scenario leaves its console for a hidden one, which would take this process's
    terminal, if it has one, away from whoever started it.
    """
    if sys.argv[1] == "--scenario":
        binary = sys.argv[3]
        scenario(binary, scenarios(binary)[int(sys.argv[2])][1])
        return
    binary = str(Path(sys.argv[1]).resolve())
    for index, (label, _) in enumerate(scenarios(binary)):
        worker = subprocess.run(
            [sys.executable, "-I", __file__, "--scenario", str(index), binary],
            stdin=subprocess.DEVNULL, capture_output=True, text=True, encoding="utf-8",
            errors="replace", env=os.environ | {"PYTHONIOENCODING": "utf-8"}, timeout=120)
        if worker.returncode:
            raise SystemExit(f"FAILED  {label}\n{worker.stdout}{worker.stderr}")
        print(f"ok  {label}\n{worker.stdout}", end="", flush=True)
    print("Console checks passed.")


def scenarios(binary):

    def created(console, directory):
        answer = console.line(PASSWORD)
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("Synthetic")), ("Password:", answer),
            ("Password again:", answer)])
        assert code == 0 and "Created the administrator `synthetic`" in screen, screen
        assert "User name: Synthetic" in screen and "canary" not in screen, screen
        assert "built-in rules only" in screen, screen
        print(f"    finished {console.seconds * 1000:.0f} ms after the last answer, "
              f"peak working set {console.peak / 2**20:.1f} MiB")
        code, screen = console.run(binary, directory, [])
        assert code == 1 and "already exists" in screen, screen

    def interrupted(console, directory):
        def partial():
            console.type("canary-partial")
            console.press("\x03", key=0x43, control=0x8)

        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", partial)])
        assert code == 1 and "Cancelled. No account was created." in screen, screen
        assert "canary" not in screen, screen

    def overlong(console, directory):
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")),
            ("Password:", console.line("canary " * 200))])
        assert code == 1 and "at most 256 characters" in screen, screen
        assert "canary" not in screen, screen

    def surrogates(console, directory):
        # Two UTF-16 units each: fourteen must count as fourteen, fifteen as enough.
        short, enough = "\U0001F980\U0001F419" * 7, "\U0001F980\U0001F419" * 7 + "\U0001F980"
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", console.line(short))])
        assert code == 1 and "at least 15" in screen, screen
        answer = console.line(enough)
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", answer),
            ("Password again:", answer)])
        assert code == 0, screen

    def unpaired(console, directory):
        def half():
            console.type("canary-with-half-")
            console.press("\ud83e")
            console.enter()

        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", half)])
        assert code == 1 and "could not be read" in screen, screen
        assert "canary" not in screen, screen

    def reset(console, directory):
        old, new = PASSWORD, "walnut-ferry-canary-4826"
        answer = console.line(old)
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", answer),
            ("Password again:", answer)])
        assert code == 0, screen
        confirm = "reset that account's password:"

        def cancel():
            console.press("\x03", key=0x43, control=0x8)

        code, screen = console.run(binary, directory, [(confirm, cancel)], "reset-password")
        assert code == 1 and "Cancelled. The password was not changed." in screen, screen
        answer = console.line(new)
        code, screen = console.run(binary, directory, [
            (confirm, console.line("synthetic")), ("Password:", answer),
            ("Password again:", answer)], "reset-password")
        assert code == 0 and "Reset the password of `synthetic`" in screen, screen
        assert "canary" not in screen, screen

    def blocklisted(console, directory):
        path = Path(directory, "password-blocklist.txt")
        for content, message in ((f"{PASSWORD}\n", "is listed in"),
                                 ("made-up entry\n\n", "Line 2 of")):
            path.write_text(content, encoding="utf-8")
            code, screen = console.run(binary, directory, [
                ("User name:", console.line("synthetic")), ("Password:", console.line(PASSWORD))])
            assert code == 1 and message in screen and "No account was created." in screen, screen
            assert "canary" not in screen, screen
        path.write_text("made-up entry\n", encoding="utf-8")
        answer = console.line(PASSWORD)
        code, screen = console.run(binary, directory, [
            ("User name:", console.line("synthetic")), ("Password:", answer),
            ("Password again:", answer)])
        assert code == 0 and "(1 lines)" in screen and "canary" not in screen, screen
        assert path.read_text(encoding="utf-8") == "made-up entry\n"

    return [
        ("resets the password after confirmation, without echoing it", reset),
        ("a blocklist file refuses listed passwords and damaged files", blocklisted),
        ("creates one account without echoing the password", created),
        ("Ctrl+C cancels and restores the console", interrupted),
        ("over-long input is refused, not truncated", overlong),
        ("characters outside the BMP are counted once", surrogates),
        ("half a UTF-16 pair is refused", unpaired),
    ]


if __name__ == "__main__":
    main()
