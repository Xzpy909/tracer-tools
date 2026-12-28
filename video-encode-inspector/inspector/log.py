"""The log: one file for each start in work/logs, so that a crash and what led to it can be read later."""

import faulthandler
import logging
import platform
import sys
import time
from importlib import metadata

from .tools import ROOT

FOLDER = ROOT / "work" / "logs"
KEEP = 20                            # files
END = "Closed"                       # the last line of a run that did not crash
log = logging.getLogger("inspector")


def begin(folder=FOLDER):
    """Opens the log of this start. Without a console (pythonw), everything that is printed goes there too."""
    folder.mkdir(parents=True, exist_ok=True)
    before = sorted(folder.glob("*.txt"))
    for old in before[:max(0, len(before) - KEEP + 1)]:
        old.unlink(missing_ok=True)
    path = folder / time.strftime("%Y-%m-%d %H-%M-%S.txt")
    file = open(path, "a", encoding="utf-8", errors="replace", buffering=1)     # every line is written at once
    handler = logging.StreamHandler(file)
    handler.setFormatter(logging.Formatter("%(asctime)s.%(msecs)03d  %(message)s", "%H:%M:%S"))
    log.addHandler(handler)
    log.setLevel(logging.INFO)
    log.propagate = False
    faulthandler.enable(file)        # writes what every thread was doing when the program crashes
    if sys.stderr is None:
        sys.stdout = sys.stderr = file
    log.info("Python %s on %s, %s", platform.python_version(), platform.platform(), ", ".join(map(version, ("av", "numpy", "pywebview"))))
    if before and before[-1] in folder.glob("*.txt") and not ended(before[-1]):
        log.info("The run before did not close normally, see %s", before[-1].name)
    return path


def end():
    log.info(END)


def ended(path):
    lines = path.read_text("utf-8", "replace").splitlines()
    return any(line.endswith("  " + END) for line in lines[-3:])


def version(name):
    try:
        return f"{name} {metadata.version(name)}"
    except metadata.PackageNotFoundError:
        return f"{name} ?"
