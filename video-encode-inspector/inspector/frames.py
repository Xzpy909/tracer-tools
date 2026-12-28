"""Exact frames of the clip and of the encodes, as RGBA for the screen."""

import threading
from collections import OrderedDict

import av
import numpy as np

CONVERTING = threading.Lock()
CACHE = 700 << 20                    # bytes of decoded frames to keep, so that a region can loop


class Reader:
    """Gives any frame of a file by its number."""

    def __init__(self, path):
        self.path = str(path)
        self.lock = threading.Lock()
        with av.open(self.path) as file:
            stamps = [(p.pts, p.is_keyframe) for p in file.demux(video=0) if p.pts is not None]
        self.stamps = sorted(s for s, _ in stamps)
        self.places = {s: i for i, s in enumerate(self.stamps)}
        self.file, self.frames, self.at = None, None, -1
        self.start = [i for i, s in enumerate(self.stamps) if s in {t for t, key in stamps if key}] or [0]

    def close(self):
        with self.lock:
            if self.file:
                self.file.close()
                self.file = None

    def _seek(self, n):
        if self.file is None:
            self.file = av.open(self.path)
            self.file.streams.video[0].codec_context.thread_type = "AUTO"
        self.file.seek(self.stamps[n], stream=self.file.streams.video[0], backward=True)
        self.frames = self.file.decode(video=0)
        self.at = -1

    def read(self, n, passed):
        """Frame `n`. The frames that are decoded on the way go to `passed(number, frame)`."""
        with self.lock:
            key = max((s for s in self.start if s <= n), default=0)
            if self.file is None or self.at < 0 or n <= self.at or key > self.at + 1:
                self._seek(n)
            for frame in self.frames:
                self.at = self.places.get(frame.pts, self.at + 1)
                passed(self.at, frame)
                if self.at >= n:
                    return frame
            self.at = -1
        raise IndexError(f"Frame {n} can't be decoded")


class Frames:
    """All open files, with a cache of decoded frames."""

    def __init__(self):
        self.lock = threading.Lock()
        self.readers, self.kept, self.size = {}, OrderedDict(), 0

    def clear(self):
        with self.lock:
            readers, self.readers = self.readers, {}
            self.kept.clear()
            self.size = 0
        for reader in readers.values():
            reader.close()

    def get(self, path, n):
        path = str(path)
        with self.lock:
            if (path, n) in self.kept:
                self.kept.move_to_end((path, n))
                return self.kept[path, n]
            if path not in self.readers:
                self.readers[path] = Reader(path)
            reader = self.readers[path]
        return reader.read(n, lambda i, frame: self._keep((path, i), frame))

    def _keep(self, key, frame):
        with self.lock:
            if key in self.kept:
                return
            self.kept[key] = frame
            self.size += weight(frame)
            while self.size > CACHE and len(self.kept) > 1:
                self.size -= weight(self.kept.popitem(last=False)[1])


def weight(frame):
    return sum(p.buffer_size for p in frame.planes)


def at_second(path, second, exact=True):
    """A frame of any video by its time. Without `exact` it is the key frame before it, which is much faster."""
    with av.open(str(path)) as file:
        stream = file.streams.video[0]
        stream.codec_context.thread_type = "AUTO"
        if not exact:
            stream.codec_context.skip_frame = "NONKEY"
        begin = stream.start_time or 0
        target = begin + int(second / stream.time_base)
        file.seek(target, stream=stream, backward=True)
        last = None
        for frame in file.decode(stream):
            last = frame
            if not exact or frame.pts is None or frame.pts >= target:
                break
        if last is None:
            raise IndexError("No frame there")
        return last


# ---- colors ----

def pq(x):
    """SMPTE ST 2084: signal to light, where 1 is 10000 nits."""
    p = np.power(x, 32 / 2523)
    return np.power(np.maximum(p - 0.8359375, 0) / (18.8515625 - 18.6875 * p), 16384 / 2610)


def hlg(x):
    """ARIB STD-B67: signal to scene light from 0 to 1, with a rough display curve for 1000 nits."""
    low, high = x * x / 3, (np.exp((x - 0.55991073) / 0.17883277) + 0.28466892) / 12
    return np.power(np.where(x <= 0.5, low, high), 1.2) * 0.1


def tone_table(transfer):
    """From 12-bit HDR signal to light for the screen: white at 203 nits, brighter parts roll off."""
    x = np.arange(4096) / 4095
    light = (pq(x) if transfer == 16 else hlg(x)) * 10000 / 203
    knee, top = 0.6, 10000 / 203
    span = 1 - knee
    over = np.maximum(light - knee, 0)
    bent = knee + span * (over * (1 + over * span / (top - knee) ** 2)) / (over + span)
    return np.minimum(np.where(light > knee, bent, light), 1).astype(np.float32)


WIDE_TO_709 = np.array([[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]], np.float32)
SCREEN = None                        # from the square root of light to an sRGB byte
TABLES = {}


def screen_table():
    global SCREEN
    if SCREEN is None:
        light = (np.arange(4096) / 4095) ** 2
        SCREEN = np.round(255 * np.where(light <= 0.0031308, light * 12.92, 1.055 * np.maximum(light, 1e-9) ** (1 / 2.4) - 0.055)).astype(np.uint8)
    return SCREEN


# the matrix numbers of AV1 to swscale's
SCALER = {1: 1, 4: 4, 5: 5, 6: 5, 7: 7, 9: 9}


def convert(frame, **options):
    """The frame as an array. One at a time: before PyAV 18.1, two threads that convert the same frame crash the program,
    and newer ones can mix up its colors. swscale has threads of its own, so this costs little."""
    with CONVERTING:
        return frame.to_ndarray(**options)


def rgba(frame, info, width=None, quick=False):
    """The frame as an array of RGBA bytes, optionally made smaller. HDR is made to fit an ordinary screen.
    `quick` cuts the last bits off instead of rounding them, for playing."""
    options = {"src_colorspace": SCALER.get(info["matrix"], 1), "src_color_range": 2 if info.get("full") else 1}
    if frame.format.is_rgb:
        options = {}                                  # only the preview of a video that is stored as RGB
    if width and width < frame.width:
        options.update(width=width, height=max(2, round(frame.height * width / frame.width / 2) * 2), interpolation="AREA")
    if frame.format.is_rgb:
        return convert(frame, format="rgba", **options)
    if info["transfer"] not in (16, 18):
        # swscale's direct way to 8 bits is up to 2 steps too dark, so it goes through 16
        deep = convert(frame, format="rgb48le", **options)
        out = np.empty((*deep.shape[:2], 4), np.uint8)
        out[..., :3] = deep.view(np.uint8)[..., 1::2] if quick else (deep - (deep >> 8) + 128) >> 8
        out[..., 3] = 255
        return out
    if info["transfer"] not in TABLES:
        TABLES[info["transfer"]] = tone_table(info["transfer"])
    light = TABLES[info["transfer"]][convert(frame, format="rgb48le", **options) >> 4]
    if info["primaries"] == 9:
        light = np.clip(light @ WIDE_TO_709.T, 0, 1)
    out = np.empty((*light.shape[:2], 4), np.uint8)
    out[..., :3] = screen_table()[(np.sqrt(light) * 4095 + 0.5).astype(np.uint16)]
    out[..., 3] = 255
    return out


def bmp(picture):
    """A picture file from RGBA bytes, for the thumbnails."""
    h, w = picture.shape[:2]
    body = picture[..., [2, 1, 0, 3]].tobytes()
    sizes = [2, 54 + len(body), 54, 40]
    head = b"BM" + sizes[1].to_bytes(4, "little") + bytes(4) + sizes[2].to_bytes(4, "little") + sizes[3].to_bytes(4, "little")
    head += w.to_bytes(4, "little") + (-h).to_bytes(4, "little", signed=True) + (1).to_bytes(2, "little") + (32).to_bytes(2, "little")
    return head + bytes(4) + len(body).to_bytes(4, "little") + bytes(16) + body


def small_grays(path, info, task, text):
    """A tiny gray picture of every frame, for finding cuts."""
    out = []
    with av.open(str(path)) as file:
        stream = file.streams.video[0]
        stream.codec_context.thread_type = "AUTO"
        for frame in file.decode(stream):
            out.append(frame.to_ndarray(format="gray", width=64, height=36, interpolation="AREA"))
            if len(out) % 16 == 0:
                task.say(text, min(1, len(out) / max(1, info["frames"])))
    return out
