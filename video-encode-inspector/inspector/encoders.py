"""The encoders: which programs there are, their settings, and running them.

Every program in the encoders folder whose name starts with one of `KINDS` is an encoder, so a new version of one only
has to be copied there. Its folder can hold it in a folder of its own, for example with its DLLs.
Without a program for aom or SVT-AV1, the ones inside FFmpeg are used. x264 is always the one inside FFmpeg.
To give an encoder another setting, add it to `params` and use it in `command`.
"""

import functools
import json
import os
import re
import shlex
import subprocess
import time
from fractions import Fraction
from pathlib import Path

import av

from .source import MATRIX, PRIMARIES, TRANSFER, name_of, on_progress
from .tools import EXE, Problem, Tail, find, output

KINDS = {"tracer": "av1enc", "aom": "aomenc", "svt": "SvtAv1EncApp", "r264": "r264enc", "x264": None, "av2": "av2enc", "svtav2": "svtav2"}
NAMES = {"tracer": "av1-tracer", "aom": "aom", "svt": "SVT-AV1", "r264": "r264-tracer", "x264": "x264", "av2": "av2-tracer", "svtav2": "SVT-AV2"}
CODECS = {"tracer": "AV1", "aom": "AV1", "svt": "AV1", "r264": "H.264", "x264": "H.264", "av2": "AV2", "svtav2": "AV2"}
OWN = ("tracer", "r264", "av2")          # the tracers; the others are their rivals


class Encoder:
    def __init__(self, kind, program, current):
        stat = program.stat()
        self.kind, self.program, self.codec = kind, program, CODECS[kind]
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
        if self.kind == "r264":
            return [number("q", "Quality", 0, 51, 0.25, 23), extra]
        if self.kind == "x264":
            return [number("q", "Quality", 0, 51, 0.25, 23), number("speed", "Preset", 0, 9, 1, 5),
                    choice("tune", "Tune", [("none", "None"), ("film", "Film"), ("animation", "Anime"), ("grain", "Grain")], "none"), extra]
        if self.kind == "svtav2":
            return [number("q", "Quality", 1, 255, 1, 120), number("speed", "Preset", -2, 5, 1, 5),
                    choice("tune", "Tune", [("0", "VQ"), ("1", "PSNR"), ("2", "SSIM")], "1"), extra]
        if self.kind in ("tracer", "av2"):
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
        return {"id": self.id, "kind": self.kind, "codec": self.codec, "own": self.kind in OWN, "name": self.name, "version": self.version, "params": self.params()}

    def commands(self, opts, clip, target, scratch):
        """The command lines, one for each pass. Each one gets the whole clip as y4m."""
        try:
            extra = shlex.split(opts["extra"].replace("\\", "\\\\"))
        except ValueError as e:
            raise Problem(f"{self.name}: the options can't be read: {e}") from e
        if self.kind in ("tracer", "av2"):
            speed = ["--speed", opts["speed"]] if "speed" in opts else []      # av1enc wants its options in this order
            return [[self.program, "--quantizer", opts["q"], *speed, *extra, "-", target]]
        if self.kind == "r264":
            return [[self.program, "-", target, "--quality", opts["q"], "--key-frames", 240,
                     "--colours", f"{clip['primaries']}:{clip['transfer']}:{clip['matrix']}", *extra]]
        if self.kind == "svtav2":
            return [[self.program, "-i", "stdin", "--preset", opts["speed"], "--tune", opts["tune"], "--crf", opts["q"],
                     "--input-depth", 10, "--keyint", 240, "--progress", 0, *extra, "-b", target]]
        if self.kind == "x264":
            tune = [] if opts["tune"] == "none" else ["-tune", opts["tune"]]
            # the colors are only noted in the stream: as options of FFmpeg they would make it convert the picture
            tags = (f"h264_metadata=colour_primaries={clip['primaries']}:transfer_characteristics={clip['transfer']}"
                    f":matrix_coefficients={clip['matrix']}:video_full_range_flag=0")
            return [[self.program, "-hide_banner", "-loglevel", "error", "-y", "-f", "yuv4mpegpipe", "-i", "-", "-g", 240, "-crf", opts["q"],
                     "-c:v", "libx264", "-preset", opts["speed"], *tune, "-bsf:v", tags, *extra, "-f", "h264", target]]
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
        elif kind in OWN:
            try:
                text = json.loads(note.read_text("utf-8"))["version"]
            except (OSError, ValueError, KeyError):
                pass
        elif kind == "aom":
            found = re.search(r"AV1 Encoder v?(\S+)", output([program, "--help"]))
            text = found[1] if found else ""
        elif kind == "svtav2":
            found = re.search(r"SVT-AV2 v?(\S+)", output([program, "--version"]))
            text = found[1] if found else ""
        else:
            found = re.search(r"SVT-AV1(\S*) v?(\S+)", output([program, "--version"]))
            text = f"{found[2]}{' HDR' if 'HDR' in found[1] else ''}" if found else ""
        VERSIONS[key] = text
    return VERSIONS[key]


INSIDE = {"aom": "libaom-av1", "svt": "libsvtav1", "x264": "libx264"}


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
        for kind, start in ((k, s) for k, s in KINDS.items() if s):
            those = [p for p in inside if p.is_file() and p.name.lower().startswith(start.lower())
                     and p.suffix.lower() == EXE]
            found += [(kind, p) for p in sorted(those, key=lambda p: (p.stem.lower() != start.lower(), len(p.parts), p.name.lower()))]
    for kind, start in KINDS.items():
        if not any(k == kind for k, _ in found):
            path = find(start) if start else None
            if path:
                found.append((kind, path))
            elif ffmpeg and kind in INSIDE and INSIDE[kind] in inside_list(ffmpeg):
                found.append((kind, ffmpeg))
    found.sort(key=lambda f: list(KINDS).index(f[0]))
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
    """Encodes the clip into an IVF file, or a raw stream for H.264. Gives the seconds that all passes took."""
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
                                 "-pix_fmt", "yuv420p" if encoder.codec == "H.264" else "yuv420p10le", "-f", "yuv4mpegpipe", "-"],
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
    """The bytes of every packet in an IVF file: one for each shown frame, but AV2 can show frames without a packet."""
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


def wrap_h264(clip, stream, mkv):
    """Puts a raw H.264 stream into an MKV. Gives the bytes of every packet.

    The stream has no times, and FFmpeg does not find them for all orders of B-frames. So the frames are decoded once,
    which shows at which place each packet belongs."""
    with av.open(str(stream), format="h264") as file:
        video = file.streams.video[0]
        packets = [p for p in file.demux(video) if p.size]
        decoder = av.CodecContext.create("h264", "r")
        decoder.extradata = video.codec_context.extradata
        places = {}
        for n, packet in enumerate(packets):
            packet.pts = packet.dts = n
        for packet in [*packets, None]:
            for frame in decoder.decode(packet):
                places[frame.pts] = len(places)
        if len(places) != len(packets):
            raise Problem(f"Only {len(places)} of {len(packets)} frames of the H.264 stream can be decoded.")
        late = max(n - places[n] for n in range(len(packets)))      # decoding has to come before showing
        tick = 1 / Fraction(*clip["fps"])
        with av.open(str(mkv), "w", format="matroska") as out:
            track = out.add_stream_from_template(video)
            track.time_base = tick
            for n, packet in enumerate(packets):
                packet.stream, packet.time_base = track, tick
                packet.pts, packet.dts = places[n], n - late
                out.mux(packet)
    return [p.size for p in packets]


def unpack_av2(task, ffmpeg, av2dec, clip, ivf, mkv, text):
    """Decodes AV2 into an MKV without loss, because neither FFmpeg nor FFVship can read AV2 yet."""
    task.say(text)
    tags = (f"setparams=range=tv:color_primaries={name_of(PRIMARIES, clip['primaries'])}"
            f":color_trc={name_of(TRANSFER, clip['transfer'])}:colorspace={name_of(MATRIX, clip['matrix'])}")
    reader = task.start([av2dec, ivf, "-"], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    problems = Tail(reader.stderr)
    part = mkv.with_suffix(".part")
    try:
        try:
            child = task.start([ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-progress", "pipe:1", "-y",
                                "-f", "rawvideo", "-pix_fmt", "yuv420p10le", "-video_size", f"{clip['w']}x{clip['h']}",
                                "-framerate", f"{clip['fps'][0]}/{clip['fps'][1]}", "-i", "-", "-vf", tags,
                                "-c:v", "ffv1", "-level", 3, "-g", 1, "-slices", 12, "-slicecrc", 0, "-f", "matroska", part],
                               stdin=reader.stdout, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        finally:
            reader.stdout.close()
        task.finish(child, Tail(child.stdout, on_progress(task, text, clip["frames"])), "FFmpeg")
        task.finish(reader, problems, "av2dec")
        found = re.search(r"(\d+) frames", problems.text())
        if not found or int(found[1]) != clip["frames"]:
            raise Problem(f"{found[1] if found else 'No'} frames of the AV2 video can be decoded, but the clip has {clip['frames']}.")
        os.replace(part, mkv)
    finally:
        part.unlink(missing_ok=True)
