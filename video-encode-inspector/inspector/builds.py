"""Building av1-tracer from a branch, a commit or a folder, and keeping builds to compare with."""

import json
import os
import re
import shutil
from pathlib import Path

from .tools import EXE, Problem, output

REPOSITORY = "https://github.com/Xzpy909/av1-tracer"


def rebuild(task, root, folder, source):
    """Builds av1enc and puts it into the encoders folder."""
    git, cargo = shutil.which("git"), shutil.which("cargo")
    if not cargo:
        raise Problem("cargo was not found. Install Rust, or copy an av1enc" + EXE + " into the encoders folder.")
    source = source.strip() or "main"
    if Path(source).is_dir():
        code = Path(source)
    elif re.search(r"[\\/]{2}|^[A-Za-z]:|^[\\/~.]", source):
        raise Problem(f"There is no folder {source}")
    else:
        if not git:
            raise Problem("git was not found, so only a folder on this computer can be built.")
        code = root / "build" / "av1-tracer"
        task.say("Getting av1-tracer")
        if not (code / ".git").is_dir():
            code.parent.mkdir(parents=True, exist_ok=True)
            task.run([git, "clone", "--quiet", REPOSITORY, code], "git")
        task.run([git, "-C", code, "fetch", "--quiet", "--tags", "origin"], "git")
        names = [f"origin/{source}", source]
        commit = next((c for c in (output([git, "-C", code, "rev-parse", "--verify", "--quiet", "--end-of-options",
                                           n + "^{commit}"]).strip() for n in names) if re.fullmatch(r"[0-9a-f]{40,}", c)), None)
        if not commit:
            raise Problem(f"av1-tracer has no branch or commit {source}")
        task.run([git, "-C", code, "checkout", "--quiet", "--force", "--detach", commit], "git")
    task.say("Building av1-tracer")
    target = root / "build" / "target"
    environment = {k: v for k, v in os.environ.items() if k not in ("RUSTFLAGS", "CARGO_TARGET_DIR", "CARGO_BUILD_TARGET")}
    environment["RUSTFLAGS"] = "-C target-cpu=native"      # the build stays on this computer
    task.run([cargo, "build", "--release", "--example", "av1enc", "--color", "never", "--manifest-path",
              code / "Cargo.toml", "--target-dir", target], "cargo", env=environment)
    version = output([git, "-C", code, "describe", "--always", "--dirty=+", "--exclude=*"]).strip() if git else ""
    folder.mkdir(exist_ok=True)
    place = folder / ("av1enc" + EXE)
    shutil.copyfile(target / "release" / "examples" / ("av1enc" + EXE), place)
    place.chmod(0o755)
    place.with_suffix(".json").write_text(json.dumps({"version": version if re.fullmatch(r"[0-9a-f]+\+?", version) else ""}), "utf-8")


def keep(folder, program, name):
    """Copies the current build under a name."""
    name = name.strip()
    if not re.fullmatch(r"[\w][\w .-]{0,39}", name):
        raise Problem("A name can have letters, numbers, spaces, dots, - and _, and at most 40 of them.")
    place = folder / f"av1enc-{name}{EXE}"
    if place.exists():
        raise Problem(f"There is a build named {name} already.")
    folder.mkdir(exist_ok=True)
    shutil.copy2(program, place)
    note = program.with_suffix(".json")
    if note.is_file():
        shutil.copy2(note, place.with_suffix(".json"))
