"""Building the tracers from a branch, a commit or a folder, and keeping builds to compare with."""

import json
import os
import re
import shutil
from pathlib import Path

from .encoders import KINDS, NAMES
from .tools import EXE, Problem, output

OWNER = "https://github.com/Xzpy909/"
# for each tracer, its example programs, and their names in the encoders folder
SOURCES = {"tracer": {"av1enc": "av1enc"}, "r264": {"encode": "r264enc"}, "av2": {"av2enc": "av2enc", "av2dec": "av2dec"}}


def rebuild(task, root, folder, kind, source):
    """Builds a tracer and puts its programs into the encoders folder."""
    name, programs = NAMES[kind], SOURCES[kind]
    git, cargo = shutil.which("git"), shutil.which("cargo")
    if not cargo:
        raise Problem("cargo was not found. Install Rust, or copy " + KINDS[kind] + EXE + " into the encoders folder.")
    source = source.strip() or "main"
    if Path(source).is_dir():
        code = Path(source)
    elif re.search(r"[\\/]{2}|^[A-Za-z]:|^[\\/~.]", source):
        raise Problem(f"There is no folder {source}")
    else:
        if not git:
            raise Problem("git was not found, so only a folder on this computer can be built.")
        code = root / "build" / name
        task.say(f"Getting {name}")
        if not (code / ".git").is_dir():
            code.parent.mkdir(parents=True, exist_ok=True)
            task.run([git, "clone", "--quiet", OWNER + name, code], "git")
        task.run([git, "-C", code, "fetch", "--quiet", "--tags", "origin"], "git")
        names = [f"origin/{source}", source]
        commit = next((c for c in (output([git, "-C", code, "rev-parse", "--verify", "--quiet", "--end-of-options",
                                           n + "^{commit}"]).strip() for n in names) if re.fullmatch(r"[0-9a-f]{40,}", c)), None)
        if not commit:
            raise Problem(f"{name} has no branch or commit {source}")
        task.run([git, "-C", code, "checkout", "--quiet", "--force", "--detach", commit], "git")
    task.say(f"Building {name}")
    target = root / "build" / "target"
    environment = {k: v for k, v in os.environ.items() if k not in ("RUSTFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET")}
    environment["RUSTFLAGS"] = "-C target-cpu=native"      # the build stays on this computer
    # the encoder of r264-tracer is behind a switch while it is not finished
    switch = ["--features", "unstable-encoder"] if "unstable-encoder" in (code / "Cargo.toml").read_text("utf-8") else []
    task.run([cargo, "build", "--release", *(w for p in programs for w in ("--example", p)), *switch, "--color", "never", "--manifest-path",
              code / "Cargo.toml", "--target-dir", target], "cargo", env=environment)
    version = output([git, "-C", code, "describe", "--always", "--dirty=+", "--exclude=*"]).strip() if git else ""
    folder.mkdir(exist_ok=True)
    for program, title in programs.items():
        shutil.copyfile(target / "release" / "examples" / (program + EXE), folder / (title + EXE))
        (folder / (title + EXE)).chmod(0o755)
    (folder / (KINDS[kind] + ".json")).write_text(json.dumps({"version": version if re.fullmatch(r"[0-9a-f]+\+?", version) else ""}), "utf-8")


def keep(folder, kind, program, name):
    """Copies the current build under a name."""
    name = name.strip()
    if not re.fullmatch(r"[\w][\w .-]{0,39}", name):
        raise Problem("A name can have letters, numbers, spaces, dots, - and _, and at most 40 of them.")
    place = folder / f"{KINDS[kind]}-{name}{EXE}"
    if place.exists():
        raise Problem(f"There is a build named {name} already.")
    folder.mkdir(exist_ok=True)
    shutil.copy2(program, place)
    note = program.with_suffix(".json")
    if note.is_file():
        shutil.copy2(note, place.with_suffix(".json"))
