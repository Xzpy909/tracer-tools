"""Videos: what they are, and cutting a clip out of them."""

import json
from fractions import Fraction
from pathlib import Path

from .tools import EXE, Problem, output

# FFmpeg's names of the numbers that AV1 stores (ITU-T H.273)
PRIMARIES = {"bt709": 1, "bt470m": 4, "bt470bg": 5, "smpte170m": 6, "smpte240m": 7, "film": 8, "bt2020": 9,
             "smpte428": 10, "smpte431": 11, "smpte432": 12}
TRANSFER = {"bt709": 1, "bt470m": 4, "gamma22": 4, "bt470bg": 5, "gamma28": 5, "smpte170m": 6, "smpte240m": 7,
            "linear": 8, "iec61966-2-1": 13, "bt2020-10": 14, "bt2020-12": 15, "smpte2084": 16, "arib-std-b67": 18}
MATRIX = {"gbr": 0, "bt709": 1, "fcc": 4, "bt470bg": 5, "smpte170m": 6, "smpte240m": 7, "bt2020nc": 9}


def probe(ffmpeg, path):
    """The facts about a video that the rest needs."""
    ffprobe = Path(ffmpeg).with_name("ffprobe" + EXE)
    text = output([ffprobe, "-v", "error", "-select_streams", "v:0", "-show_streams", "-show_format", "-of", "json", path])
    try:
        found = json.loads(text)
        stream = found["streams"][0]
    except (ValueError, KeyError, IndexError):
        raise Problem(f"{Path(path).name} has no video that FFmpeg can read. {text.strip()[:300]}") from None
    turn = next((round(float(d.get("rotation", 0))) % 360 for d in stream.get("side_data_list", []) if "rotation" in d), 0)
    fps, exact = frame_rate(stream)
    seconds = float(stream.get("duration") or found["format"].get("duration") or 0)
    width, height = int(stream["width"]), int(stream["height"])
    if turn in (90, 270):                             # a phone video: FFmpeg turns it upright
        width, height = height, width
    layout = stream.get("pix_fmt", "")
    high = height >= 720
    guess = (1, 1, 1) if high else (6, 6, 6)          # what players assume for untagged videos
    primaries = PRIMARIES.get(stream.get("color_primaries"), guess[0])
    transfer = TRANSFER.get(stream.get("color_transfer"), guess[1])
    matrix = MATRIX.get(stream.get("color_space"), guess[2])
    tagged = all(stream.get(k) in table for k, table in (("color_primaries", PRIMARIES), ("color_transfer", TRANSFER), ("color_space", MATRIX)))
    rgb = layout.startswith(("rgb", "bgr", "gbr", "argb", "abgr", "pal8"))
    frames = int(stream.get("nb_frames") or 0) or round(seconds * fps)
    return {
        "path": str(path), "name": Path(path).name, "w": width, "h": height, "fps": [fps.numerator, fps.denominator],
        "seconds": seconds or float(frames / fps), "frames": frames, "layout": layout, "codec": stream.get("codec_name", ""),
        "primaries": primaries, "transfer": transfer, "matrix": 1 if rgb else matrix,
        "full": stream.get("color_range") == "pc" and not rgb,
        "turn": turn, "rgb": rgb, "tagged": tagged, "steady": exact, "interlaced": stream.get("field_order", "progressive") not in ("progressive", "unknown"),
    }


def frame_rate(stream):
    """The frame rate, and whether all frames keep to it."""
    def fraction(key):
        try:
            return Fraction(stream.get(key) or 0)
        except (ValueError, ZeroDivisionError):
            return Fraction(0)
    nominal, average = fraction("r_frame_rate"), fraction("avg_frame_rate")
    if not average:
        average = nominal
    if not average:
        raise Problem("The frame rate of this video is unknown.")
    if nominal and abs(nominal / average - 1) < Fraction(1, 200):
        return nominal, True
    return average.limit_denominator(1001), False


def fits_as_is(info):
    """Whether the encoders and FFVship can read the file itself, so that no copy is needed."""
    return (info["layout"] in ("yuv420p", "yuv420p10le") and info["tagged"] and info["steady"] and not info["interlaced"] and not info["turn"]
            and not info["full"] and info["w"] % 2 == 0 and info["h"] % 2 == 0)


def name_of(table, number):
    return next(name for name, n in table.items() if n == number)


def cut(task, ffmpeg, info, start, count, target):
    """Writes `count` frames from second `start` on as a file without loss, with 10 bits per sample and 4:2:0."""
    fps = Fraction(*info["fps"])
    filters = []
    if info["interlaced"]:
        filters.append("bwdif=mode=send_frame")
    filters.append(f"fps={fps.numerator}/{fps.denominator}")
    if info["w"] % 2 or info["h"] % 2:
        filters.append("crop=trunc(iw/2)*2:trunc(ih/2)*2")
    if info["rgb"]:
        filters.append("scale=out_color_matrix=bt709:out_range=tv")
    elif info["full"]:
        filters.append("scale=in_range=pc:out_range=tv")
    filters.append("format=yuv420p10le")
    # the frames themselves have to carry the colors: without tags FFVship guesses, and it can guess something else
    filters.append(f"setparams=range=tv:color_primaries={name_of(PRIMARIES, info['primaries'])}"
                   f":color_trc={name_of(TRANSFER, info['transfer'])}:colorspace={name_of(MATRIX, info['matrix'])}")
    # half a frame early, so that rounding never loses the first one
    seek = max(0.0, start - 0.5 / float(fps)) if start > 0 else 0
    command = [ffmpeg, "-hide_banner", "-loglevel", "error", "-nostats", "-progress", "pipe:1", "-y",
               *(["-ss", f"{seek:.6f}"] if seek else []), "-i", info["path"], "-map", "0:v:0", "-frames:v", count,
               "-vf", ",".join(filters), "-c:v", "ffv1", "-level", 3, "-g", 1, "-slices", 12, "-slicecrc", 0,
               "-color_primaries", info["primaries"], "-color_trc", info["transfer"], "-colorspace", info["matrix"],
               "-color_range", "tv", "-f", "matroska", target]
    task.run(command, "FFmpeg", on_progress(task, "Making the clip", count))


def on_progress(task, text, count):
    """Reads FFmpeg's -progress lines."""
    def line(words):
        key, _, value = words.partition("=")
        if key == "frame" and value.strip().isdigit():
            task.text, task.part = text, min(1.0, int(value) / max(1, count))
        return bool(value) and key.replace("_", "").isalnum() and " " not in key
    return line


def count_frames(ffmpeg, path):
    ffprobe = Path(ffmpeg).with_name("ffprobe" + EXE)
    text = output([ffprobe, "-v", "error", "-select_streams", "v:0", "-count_packets", "-show_entries",
                   "stream=nb_read_packets", "-of", "csv=p=0", path], timeout=600)
    digits = text.strip().split(",")[0].split()
    if not digits or not digits[0].isdigit():
        raise Problem(f"The frames of {Path(path).name} can't be counted. {text.strip()[:300]}")
    return int(digits[0])
