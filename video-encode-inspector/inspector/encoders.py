"""The encoders: which programs there are, their settings, and running them.

Every program in the encoders folder whose name starts with av1enc, aomenc or SvtAv1EncApp is an encoder, so a new
version of one only has to be copied there. Its folder can hold it in a folder of its own, for example with its DLLs.
Without a program for aom or SVT-AV1, the ones inside FFmpeg are used.
To give an encoder another setting, add it to `params` and use it in `command`.
"""

import functools
import json
import os
import re
import shlex
import subprocess
import time
from pathlib import Path

from .source import on_progress
from .tools import EXE, Problem, Tail, find, output

KINDS = {"tracer": "av1enc", "aom": "aomenc", "svt": "SvtAv1EncApp"}
NAMES = {"tracer": "av1-tracer", "aom": "aom", "svt": "SVT-AV1"}


class Encoder:
    def __init__(self, kind, program, current):
        stat = program.stat()
        self.kind, self.program = kind, program
        self.inside = program.stem.lower() == "ffmpeg"
        self.stamp = f"{stat.st_mtime_ns}-{stat.st_size}"
        self.version = version(kind, program)
        name = NAMES[kind] + ("-HDR" if kind == "svt" and "HDR" in self.version else "")
        self.id = kind if current else f"{kind}@{program.stem}"
        if self.inside:
            name += " (FFmpeg)"
        self.name = name if current else f"{name} ({extra_name(kind, program) or self.version or program.stem})"

    def params(self):
        """The settings, in the form that the page shows them (as in the image encode inspector)."""
        extra = {"key": "extra", "label": "More options", "type": "text", "default": ""}
        if self.kind == "tracer":
            fastest = max_speed(self.program, self.stamp)
            speed = [number("speed", "Speed", 0, fastest, 1, 2)] if fastest else []
            return [number("q", "Quantizer", 1, 255, 1, 100), *speed, extra]
        if self.kind == "aom":
            return [number("q", "Quality", 0, 63, 1, 30), number("speed", "Speed", 0, 8, 1, 4),
                    choice("passes", "Passes", [("1", "One"), ("2", "Two")], "2"), extra]
        hdr = "HDR" in self.version
        tunes = [("0", "VQ"), ("1", "PSNR")] + ([("6", "Grain")] if hdr else [("2", "SSIM")])
        return [number("q", "Quality", 1, 70 if hdr else 63, 0.25 if hdr else 1, 30),
                number("speed", "Preset", 0, 10, 1, 4), choice("tune", "Tune", tunes, "1"), extra]

    def options(self, given):
        """The settings with everything that is missing filled in, and nothing else."""
        out = {}
        for p in self.params():
            value = given.get(p["key"], p["default"])
            if p["type"] == "number":
                value = min(p["max"], max(p["min"], round(float(value) / p["step"]) * p["step"]))
                value = int(value) if value == int(value) else value
            elif p["type"] == "choice" and value not in [o[0] for o in p["options"]]:
                value = p["default"]
            out[p["key"]] = value
        out["extra"] = str(out["extra"]).strip()
        return out

    def describe(self):
        return {"id": self.id, "kind": self.kind, "name": self.name, "version": self.version, "params": self.params()}

    def commands(self, opts, clip, target, scratch):
        """The command lines, one for each pass. Each one gets the whole clip as y4m."""
        try:
            extra = shlex.split(opts["extra"].replace("\\", "\\\\"))
        except ValueError as e:
            raise Problem(f"{self.name}: the options can't be read: {e}") from e
        if self.kind == "tracer":
            speed = ["--speed", opts["speed"]] if "speed" in opts else []      # av1enc wants its options in this order
            return [[self.program, "--quantizer", opts["q"], *speed, *extra, "-", target]]
        if self.inside:
            return self.inside_ffmpeg(opts, extra, target, scratch)
        if self.kind == "aom":
            common = [self.program, "--codec=av1", "--end-usage=q", f"--cq-level={opts['q']}", f"--cpu-used={opts['speed']}",
                      "--bit-depth=10", "--row-mt=1", f"--threads={min(16, os.cpu_count() or 4)}", "--kf-max-dist=240", "--ivf", *extra]
            if opts["passes"] == "1":
                return [[*common, "--passes=1", "-o", target, "-"]]
            return [[*common, "--passes=2", f"--pass={n}", f"--fpf={scratch}", "-o", target, "-"] for n in (1, 2)]
        return [[self.program, "-i", "stdin", "--preset", opts["speed"], "--tune", opts["tune"], "--crf", opts["q"],
                 "--input-depth", 10, "--keyint", 240, "--color-primaries", clip["primaries"], "--transfer-characteristics", clip["transfer"],
                 "--matrix-coefficients", clip["matrix"], "--progress", 0, *extra, "-b", target]]

    def inside_ffmpeg(self, opts, extra, target, scratch):
        common = [self.program, "-hide_banner", "-loglevel", "error", "-y", "-f", "yuv4mpegpipe", "-i", "-", "-g", 240, "-crf", opts["q"]]
        if self.kind == "svt":
            return [[*common, "-c:v", "libsvtav1", "-preset", opts["speed"], "-svtav1-params", f"tune={opts['tune']}",
                     *extra, "-f", "ivf", target]]
        common += ["-c:v", "libaom-av1", "-b:v", 0, "-cpu-used", opts["speed"], "-row-mt", 1, "-threads", min(16, os.cpu_count() or 4), *extra]
        if opts["passes"] == "1":
            return [[*common, "-f", "ivf", target]]
        return [[*common, "-pass", n, "-passlogfile", scratch, "-f", "ivf", target if n == 2 else os.devnull] for n in (1, 2)]


def number(key, label, low, high, step, default):
    return {"key": key, "label": label, "type": "number", "min": low, "max": high, "step": step, "default": default}


def choice(key, label, options, default):
    return {"key": key, "label": label, "type": "choice", "options": options, "default": default}


def extra_name(kind, program):
    """`before-rdo` for `av1enc-before-rdo.exe`."""
    return re.sub(r"^[ ._-]+", "", program.stem[len(KINDS[kind]):])


@functools.lru_cache
def max_speed(program, stamp):
    """The highest speed of an av1enc, or 0 if it has no speed levels. Builds without --help go up to 7, and those from
    before the levels don't have the name of the option in them."""
    if b"--speed" not in program.read_bytes():
        return 0
    found = re.search(r"--speed\S*\s+0-(\d+)", output([program, "--help"]))
    return int(found[1]) if found else 7


VERSIONS = {}


def version(kind, program):
    stat = program.stat()
    note = program.with_suffix(".json")
    key = (str(program), stat.st_mtime_ns, note.stat().st_mtime_ns if note.is_file() else 0)
    if key not in VERSIONS:
        text = ""
        if program.stem.lower() == "ffmpeg":
            pass
        elif kind == "tracer":
            try:
                text = json.loads(note.read_text("utf-8"))["version"]
            except (OSError, ValueError, KeyError):
                pass
        elif kind == "aom":
            found = re.search(r"AV1 Encoder v?(\S+)", output([program, "--help"]))
            text = found[1] if found else ""
        else:
            found = re.search(r"SVT-AV1(\S*) v?(\S+)", output([program, "--version"]))
            text = f"{found[2]}{' HDR' if 'HDR' in found[1] else ''}" if found else ""
        VERSIONS[key] = text
    return VERSIONS[key]


INSIDE = {"aom": "libaom-av1", "svt": "libsvtav1"}


@functools.lru_cache
def inside_list(ffmpeg):
    return output([ffmpeg, "-hide_banner", "-encoders"])


def programs(folder, ffmpeg=None):
    """The encoder programs in the folder and in the folders in it, and for each kind that is missing, one on PATH
    or in FFmpeg."""
    found = []
    if folder.is_dir():
        inside = [p for p in folder.iterdir()]
        inside += [p for d in inside if d.is_dir() for p in d.iterdir()]
        for kind, start in KINDS.items():
            those = [p for p in inside if p.is_file() and p.name.lower().startswith(start.lower())
                     and p.suffix.lower() == EXE]
            found += [(kind, p) for p in sorted(those, key=lambda p: (p.stem.lower() != start.lower(), len(p.parts), p.name.lower()))]
    for kind, start in KINDS.items():
        if not any(k == kind for k, _ in found):
            path = find(start)
            if path:
                found.append((kind, path))
            elif ffmpeg and kind in INSIDE and INSIDE[kind] in inside_list(ffmpeg):
                found.append((kind, ffmpeg))
    return found


def available(folder, ffmpeg=None):
    """The encoders by their id. The first program of a kind is the current one."""
    out = {}
    for kind, program in programs(folder, ffmpeg):
        encoder = Encoder(kind, program, kind not in out)
        out.setdefault(encoder.id, encoder)
    return out


def stamp(folder, ffmpeg=None):
    """Changes when a program is added, replaced or removed."""
    return "|".join(f"{p}:{p.stat().st_mtime_ns}" for _, p in programs(folder, ffmpeg))


def encode(task, ffmpeg, encoder, opts, clip, target, text):
    """Encodes the clip into an IVF file. Gives the seconds that all passes took."""
    scratch = target.with_suffix(".log")
    commands = encoder.commands(opts, clip, target, scratch)
    seconds = 0.0
    try:
        for n, command in enumerate(commands):
            words = text + (f", pass {n + 1}" if len(commands) > 1 else "")
            task.say(words)
            start = time.perf_counter()
            reader = task.start([ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-progress", "pipe:2",
                                 "-i", clip["file"], "-map", "0:v:0", "-frames:v", clip["frames"], "-fps_mode", "passthrough", "-strict", -1,
                                 "-pix_fmt", "yuv420p10le", "-f", "yuv4mpegpipe", "-"],
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            problems = Tail(reader.stderr, on_progress(task, words, clip["frames"]))
            try:
                child = task.start(command, stdin=reader.stdout, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
            finally:
                reader.stdout.close()              # the encoder has it now, so FFmpeg notices when the encoder stops
            task.finish(child, Tail(child.stdout), encoder.name)
            seconds += time.perf_counter() - start
            task.finish(reader, problems, "FFmpeg")
    finally:
        for file in target.parent.glob(scratch.name + "*"):
            file.unlink(missing_ok=True)
    if not target.is_file():
        raise Problem(f"{encoder.name} wrote no file.")
    return seconds


def packet_sizes(path):
    """The bytes of every packet in an IVF file: one for each shown frame."""
    sizes = []
    with open(path, "rb") as file:
        head = file.read(32)
        if head[:4] != b"DKIF":
            raise Problem(f"{path.name} is not an IVF file.")
        file.seek(int.from_bytes(head[6:8], "little"))
        while len(head := file.read(12)) == 12:
            size = int.from_bytes(head[:4], "little")
            sizes.append(size)
            file.seek(size, 1)
    return sizes


def wrap(task, ffmpeg, clip, ivf, mkv):
    """Puts the video into an MKV with the right color tags. av1enc writes none, and FFVship and players need them."""
    tags = (f"av1_metadata=color_primaries={clip['primaries']}:transfer_characteristics={clip['transfer']}"
            f":matrix_coefficients={clip['matrix']}:color_range=tv")
    task.run([ffmpeg, "-hide_banner", "-loglevel", "error", "-y", "-i", ivf, "-c", "copy", "-bsf:v", tags, "-f", "matroska", mkv], "FFmpeg")
