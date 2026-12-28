"""Other programs: finding them, running them without a console window, and stopping them."""

import logging
import os
import shutil
import subprocess
import threading
from collections import deque
from pathlib import Path

log = logging.getLogger("inspector")
ROOT = Path(__file__).resolve().parent.parent
EXE = ".exe" if os.name == "nt" else ""
NO_WINDOW = getattr(subprocess, "CREATE_NO_WINDOW", 0)


class Problem(Exception):
    """Something the user should read."""


class Cancelled(Exception):
    """The user pressed Stop."""


def find(name, given="", folders=()):
    """The path of a program: the one from the settings, one in `folders`, or one on PATH. None if there is none."""
    if given:
        path = Path(given)
        path = path if path.is_absolute() else ROOT / path
        if path.is_dir():
            path = path / (name + EXE)
        return path if path.is_file() else None
    for folder in folders:
        path = Path(folder) / (name + EXE)
        if path.is_file():
            return path
    found = shutil.which(name)
    return Path(found) if found else None


def popen(command, **options):
    return subprocess.Popen([str(c) for c in command], creationflags=NO_WINDOW, **options)


def output(command, timeout=20):
    """What a program prints, or an empty text if it does not work."""
    try:
        done = subprocess.run([str(c) for c in command], creationflags=NO_WINDOW, stdin=subprocess.DEVNULL,
                              stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
        return done.stdout.decode("utf-8", "replace")
    except (OSError, subprocess.TimeoutExpired):
        return ""


class Tail:
    """Reads a stream to its end in a thread, and keeps the last lines for error messages."""

    def __init__(self, stream, on_line=None, count=12):
        self.lines = deque(maxlen=count)
        self.thread = threading.Thread(target=self._read, args=(stream, on_line), daemon=True)
        self.thread.start()

    def _read(self, stream, on_line):
        with stream:
            for raw in stream:
                # aomenc and SVT-AV1 rewrite one line with \r
                line = raw.decode("utf-8", "replace").rstrip().split("\r")[-1].strip()
                if line and not (on_line and on_line(line)):
                    self.lines.append(line)

    def text(self):
        self.thread.join(5)
        return "\n".join(self.lines)


class Task:
    """The running work: its programs can be stopped, and it says how far it is."""

    def __init__(self):
        self.stopped = threading.Event()
        self.children = set()
        self.lock = threading.Lock()
        self.text, self.part, self.done, self.steps = "", 0.0, 0, 1
        self.span = (0.0, 1.0)             # the piece of the current step that `part` is about

    def say(self, text, part=0.0):
        self.text, self.part = text, part
        self.check()

    def progress(self):
        low, high = self.span
        return min(1.0, (self.done + low + (high - low) * self.part) / max(1, self.steps))

    def check(self):
        if self.stopped.is_set():
            raise Cancelled()

    def stop(self):
        self.stopped.set()
        with self.lock:
            for child in self.children:
                if child.poll() is None:
                    child.kill()

    def start(self, command, **options):
        with self.lock:
            self.check()
            try:
                child = popen(command, **options)
            except OSError as e:
                raise Problem(f"{Path(str(command[0])).name} does not start: {e}") from e
            self.children.add(child)
            log.info("started %s: %s", child.pid, subprocess.list2cmdline([str(c) for c in command]))
            return child

    def finish(self, child, tail, name):
        """Waits for a program and complains if it failed."""
        code = child.wait()
        with self.lock:
            self.children.discard(child)
        self.check()
        if code:
            log.info("%s (%s) stopped with code %s", name, child.pid, code)
            raise Problem(f"{name} stopped with code {code}.\n{tail.text()}".strip())

    def run(self, command, name, on_line=None, **options):
        child = self.start(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **options)
        tail = Tail(child.stdout, on_line)
        self.finish(child, tail, name)
        return tail.text()
