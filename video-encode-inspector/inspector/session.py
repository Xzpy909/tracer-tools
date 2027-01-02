"""What the page can ask for: the open video, its clip, the encodes with their scores, and the regions."""

import csv
import hashlib
import json
import os
import shutil
import threading
from pathlib import Path

from . import builds, encoders, frames, matching, metrics, regions, source
from .log import log
from .tools import ROOT, Cancelled, Problem, Task, find, popen


def write(path, value):
    """Writes a JSON file in one step, so that a crash never leaves half of one."""
    part = path.with_suffix(".part")
    part.write_text(json.dumps(value), "utf-8")
    os.replace(part, path)


def read(path, default=None):
    try:
        return json.loads(path.read_text("utf-8"))
    except (OSError, ValueError):
        return default


def short(*values):
    return hashlib.sha256(json.dumps(values, sort_keys=True, default=str).encode()).hexdigest()[:16]


class Session:
    def __init__(self, root=ROOT):
        self.root, self.folder, self.work = root, root / "encoders", root / "work"
        self.settings = read(root / "settings.json", {})
        self.lock = threading.RLock()
        self.frames = frames.Frames()
        self.video = self.clip = None
        self.task, self.job = None, {"id": 0, "running": False, "problem": None, "result": None}
        self.dialogs = None                # the window puts its file dialogs here
        self.initial = []

    # ---- programs and settings ----

    def program(self, name):
        near = {"ffvship": ("FFVship", [self.folder, self.root / "../FFVship_nvidia", self.root / "../FFVship"]),
                "ffmpeg": ("ffmpeg", [self.folder]), "mpv": ("mpv", [self.folder])}
        title, folders = near[name]
        return find(title, self.settings.get("programs", {}).get(name, ""), folders)

    def need(self, name):
        path = self.program(name)
        if not path:
            raise Problem(f"{name} was not found. Set where it is under Encoders.")
        return path

    def do_state(self):
        return {"settings": self.settings.get("page", {}), "initial": self.initial, "window": self.dialogs is not None}

    def do_encoders(self):
        found = encoders.available(self.folder, self.program("ffmpeg"))
        given = self.settings.get("programs", {})
        return {"list": [e.describe() for e in found.values()], "stamp": encoders.stamp(self.folder, self.program("ffmpeg")), "folder": str(self.folder),
                "sources": {kind: self.source(kind) for kind in builds.SOURCES},
                "programs": {n: {"given": given.get(n, ""), "found": str(self.program(n) or "")} for n in ("ffvship", "ffmpeg", "mpv")}}

    def source(self, kind):
        """The branch, commit or folder that a tracer is built from."""
        return self.settings.get("sources", {}).get(kind) or (self.settings.get("source") if kind == "tracer" else "") or "main"

    def do_encoders_stamp(self):
        return encoders.stamp(self.folder, self.program("ffmpeg"))

    def do_log(self, text):
        """A mistake in the page."""
        log.info("page: %s", str(text)[:2000])
        return True

    def do_save_settings(self, page):
        self.settings["page"] = page
        self.save_settings()
        return True

    def do_set_program(self, name, path):
        self.settings.setdefault("programs", {})[name] = path.strip().strip('"')
        self.save_settings()
        if path.strip() and not self.program(name):
            raise Problem(f"There is no such program: {path}")
        return self.do_encoders()

    def save_settings(self):
        with self.lock:
            write(self.root / "settings.json", self.settings)

    # ---- work that takes time: one at a time ----

    def begin(self, work):
        with self.lock:
            if self.job["running"]:
                raise Problem("Something is still running. Stop it first.")
            task = self.task = Task()
            job = self.job = {"id": self.job["id"] + 1, "running": True, "problem": None, "result": None, "stopped": False}

        def run():
            try:
                job["result"] = work(task)
            except Cancelled:
                job["stopped"] = True
            except Problem as e:
                job["problem"] = str(e)
            except Exception as e:                          # the page has to hear of every end
                job["problem"] = f"{type(e).__name__}: {e}"
                log.exception("Job %s failed", job["id"])
            finally:
                task.stop()
                log.info("Job %s ended: %s", job["id"], job["problem"] or ("stopped" if job["stopped"] else "done"))
                job["running"] = False
        threading.Thread(target=run, daemon=True).start()
        return job["id"]

    def do_job(self):
        task = self.task
        return {**self.job, "text": task.text if task else "",
                "part": task.progress() if task else 0}

    def do_stop(self):
        if self.task and self.job["running"]:
            self.task.stop()
        return True

    # ---- the video and the clip ----

    def do_open(self, path):
        info = source.probe(self.need("ffmpeg"), path)
        stat = Path(path).stat()
        info["stamp"] = [stat.st_mtime_ns, stat.st_size]
        info["as_is"] = source.fits_as_is(info)
        with self.lock:
            if self.job["running"]:
                raise Problem("Stop the encoding before you open another video.")
            self.video, self.clip = info, None
        self.frames.clear()
        return info

    def do_make_clip(self, start, count):
        """`count` 0 is the whole video."""
        video, ffmpeg = self.video, self.need("ffmpeg")
        if not video:
            raise Problem("Open a video first.")
        start, count = max(0.0, float(start)), max(0, int(count))
        whole = not count
        return self.begin(lambda task: self.make_clip(task, ffmpeg, video, start, count, whole))

    def make_clip(self, task, ffmpeg, video, start, count, whole):
        copy = not (whole and video["as_is"])
        folder = self.work / short(video["path"], video["stamp"], "as is" if not copy else [start, count])
        clip = read(folder / "clip.json")
        if not clip or not Path(clip["file"]).is_file():
            folder.mkdir(parents=True, exist_ok=True)
            file = Path(video["path"])
            if copy:
                file, part = folder / "clip.mkv", folder / "clip.part"
                count = count or video["frames"]
                free, need = shutil.disk_usage(folder).free, video["w"] * video["h"] * 1.5 * count
                if need > free:
                    raise Problem(f"The clip can need {need / 2**30:.0f} GB and the disk has {free / 2**30:.0f} GB left. Make it shorter.")
                try:
                    task.steps = 2
                    source.cut(task, ffmpeg, video, 0 if whole else start, count, part)
                    os.replace(part, file)
                finally:
                    part.unlink(missing_ok=True)
                task.done = 1
            found = source.count_frames(ffmpeg, file)
            if found < 2:
                raise Problem("That clip has no frames. Is it after the end of the video?")
            clip = {"id": folder.name, "file": str(file), "copy": copy, "name": video["name"], "path": video["path"],
                    "start": 0 if whole else start, "frames": found, "fps": video["fps"],
                    "w": video["w"] // 2 * 2, "h": video["h"] // 2 * 2,
                    **{k: video[k] for k in ("primaries", "transfer", "matrix")}}
            grays = frames.small_grays(file, clip, task, "Finding cuts")
            if len(grays) != found:
                raise Problem(f"Only {len(grays)} of {found} frames can be decoded. Make a clip instead of using the video as it is.")
            clip["cuts"] = regions.scene_cuts(grays)
            write(folder / "clip.json", clip)
        self.frames.clear()
        self.clip = clip
        return {**clip, "notes": read(folder / "notes.json", {"verdicts": {}, "added": []})}

    def need_clip(self):
        if not self.clip:
            raise Problem("Make a clip first.")
        return self.clip

    def folder_of(self, clip):
        return self.work / clip["id"]

    def do_save_notes(self, notes):
        write(self.folder_of(self.need_clip()) / "notes.json", notes)
        return True

    # ---- encodes ----

    def key(self, encoder, opts):
        return short(encoder.kind, encoder.stamp, encoder.program.name, encoder.options(opts))

    def do_results(self, lanes):
        """The finished encodes for these settings, or null."""
        clip, found = self.need_clip(), encoders.available(self.folder, self.program("ffmpeg"))
        return {id: self.result(clip, self.key(found[id], opts)) if id in found else None for id, opts in lanes.items()}

    def result(self, clip, key):
        folder = self.folder_of(clip)
        value = read(folder / f"{key}.json")
        return value if value and "ssimu2" in value and "cvvdp" in value and (folder / f"{key}.mkv").is_file() else None

    def do_run(self, lanes, mode, reference):
        """Encodes and scores with every encoder in `lanes`. With `mode` size or score, the others are matched to
        the reference; a list of ids matches only those."""
        clip, ffmpeg, ffvship = self.need_clip(), self.need("ffmpeg"), self.need("ffvship")
        found = encoders.available(self.folder, self.program("ffmpeg"))
        lanes = {id: found[id].options(opts) for id, opts in lanes.items() if id in found}
        if not lanes:
            raise Problem("There are no encoders. Copy them into the encoders folder.")
        if any(found[id].codec == "AV2" for id in lanes):
            self.av2dec()
        if reference not in lanes:
            reference, mode = next(iter(lanes)), "set"
        return self.begin(lambda task: self.run(task, ffmpeg, ffvship, clip, found, lanes, mode, reference))

    def run(self, task, ffmpeg, ffvship, clip, found, lanes, mode, reference):
        order = [reference] + [id for id in lanes if id != reference]
        task.steps = len(order) * 3
        out, target = {}, None
        for n, id in enumerate(order):
            encoder, opts = found[id], lanes[id]
            task.done = n * 3
            if id != reference and mode in ("size", "score"):
                opts = self.match(task, ffmpeg, ffvship, clip, encoder, opts, mode, target)
            task.done = n * 3 + 1
            value = self.encode(task, ffmpeg, clip, encoder, opts, encoder.name)
            self.unpack(task, ffmpeg, clip, value, encoder.name)
            task.done = n * 3 + 2
            for metric in ("ssimu2", "butter", "cvvdp"):
                self.score(task, ffmpeg, ffvship, clip, value, metric, encoder.name)
            if id == reference:
                target = value
            out[id] = opts
        return {"opts": out}

    def match(self, task, ffmpeg, ffvship, clip, encoder, opts, by, target):
        q = encoder.params()[0]
        tries, unpacked = [0], []

        def measure(value):
            tries[0] += 1
            task.span = (1 - 0.7 ** (tries[0] - 1), 1 - 0.7 ** tries[0])
            text = f"{encoder.name}, matching the {by}: try {tries[0]}"
            result = self.encode(task, ffmpeg, clip, encoder, {**opts, "q": value}, text)
            if by == "size":
                return matching.size_measure(result["size"])
            if "ssimu2" not in result and self.unpack(task, ffmpeg, clip, result, text):
                unpacked.append(result["key"])
            scores = self.score(task, ffmpeg, ffvship, clip, result, "ssimu2", text)
            return sum(scores) / len(scores)
        if by == "size":
            goal, close = matching.size_measure(target["size"]), 0.005
        else:
            goal, close = sum(target["ssimu2"]) / len(target["ssimu2"]), 0.05
        try:
            best = encoder.options({**opts, "q": matching.search(q["min"], q["max"], q["step"], opts["q"], goal, measure, close)})
            unpacked = [key for key in unpacked if key != self.key(encoder, best)]
        finally:
            for key in unpacked:                          # they are large, and the small file can be unpacked again
                (self.folder_of(clip) / f"{key}.mkv").unlink(missing_ok=True)
        task.span = (0.0, 1.0)
        return best

    def av2dec(self):
        path = find("av2dec", "", [self.folder])
        if not path:
            raise Problem("av2dec was not found, and AV2 can't be shown without it. Rebuild av2-tracer under Encoders.")
        return path

    def unpack(self, task, ffmpeg, clip, record, text):
        """AV2 is stored as it is, and a second time without compression for everything that looks at the frames."""
        folder = self.folder_of(clip)
        mkv = folder / f"{record['key']}.mkv"
        if mkv.is_file():
            return False
        encoders.unpack_av2(task, ffmpeg, self.av2dec(), clip, folder / f"{record['key']}.ivf", mkv, f"{text}: unpacking")
        return True

    def encode(self, task, ffmpeg, clip, encoder, opts, text):
        """Gives the record of an encode, and makes the encode if it is not there yet."""
        opts = encoder.options(opts)
        key, folder = self.key(encoder, opts), self.folder_of(clip)
        record, mkv = read(folder / f"{key}.json"), folder / f"{key}.mkv"
        raw = folder / (f"{key}.h264" if encoder.codec == "H.264" else f"{key}.ivf")
        packed = encoder.codec == "AV2"
        if record and (raw if packed else mkv).is_file():
            return record
        good = False
        try:
            seconds = encoders.encode(task, ffmpeg, encoder, opts, clip, raw, text)
            sizes = encoders.wrap_h264(clip, raw, mkv) if encoder.codec == "H.264" else encoders.packet_sizes(raw)
            if not packed and len(sizes) != clip["frames"]:
                raise Problem(f"{encoder.name} wrote {len(sizes)} frames, but the clip has {clip['frames']}.")
            if encoder.codec == "AV1":
                encoders.wrap(task, ffmpeg, clip, raw, mkv)
            good = True
        except BaseException:
            mkv.unlink(missing_ok=True)
            raise
        finally:
            if not (packed and good):
                raw.unlink(missing_ok=True)
        record = {"key": key, "kind": encoder.kind, "name": encoder.name, "version": encoder.version, "opts": opts,
                  "size": sum(sizes), "seconds": round(seconds, 3)}
        write(folder / f"{key}.json", record)
        return record

    def score(self, task, ffmpeg, ffvship, clip, record, metric, text):
        if metric not in record:
            folder = self.folder_of(clip)
            record[metric] = metrics.score(task, ffvship, metric, clip, folder / f"{record['key']}.mkv",
                                           folder / "scores.tmp", f"{text}: {metrics.METRICS[metric]}")
            write(folder / f"{record['key']}.json", record)
        return record[metric]

    # ---- regions and pictures ----

    def do_regions(self, subject, rivals):
        clip = self.need_clip()
        subject, rivals = self.result(clip, subject), [r for r in (self.result(clip, k) for k in rivals) if r]
        if not subject:
            return []
        return regions.find(subject, rivals, clip["cuts"], clip["fps"][0] / clip["fps"][1])

    def file(self, key):
        clip = self.need_clip()
        if key == "src":
            return clip["file"]
        path = self.folder_of(clip) / f"{key}.mkv"
        if not key.isalnum() or not path.is_file():
            raise Problem("This encode is not there any more.")
        return path

    def picture(self, key, n, width=None, quick=False):
        return frames.rgba(self.frames.get(self.file(key), n), self.need_clip(), width, quick)

    def film(self, second, width, exact):
        if not self.video:
            raise Problem("Open a video first.")
        picture = frames.rgba(frames.at_second(self.video["path"], second, exact), self.video, width)
        return frames.np.rot90(picture, self.video["turn"] // 90).copy() if self.video["turn"] else picture

    def do_blocks(self, n, subject, rivals):
        return regions.worst_blocks(self.picture("src", n), self.picture(subject, n), [self.picture(k, n) for k in rivals])

    # ---- the way out ----

    def do_pick(self):
        return self.dialogs.open() if self.dialogs else None

    def do_export(self, rows, subject):
        """`rows` are the regions with verdicts and notes. A .csv gets the list, a .mkv the encode with chapters."""
        clip = self.need_clip()
        name = Path(clip["name"]).stem + " regions"
        path = self.dialogs.save(name + ".csv") if self.dialogs else str(self.folder_of(clip) / (name + ".csv"))
        if not path:
            return None
        path, fps = Path(path), clip["fps"][0] / clip["fps"][1]
        if path.suffix.lower() == ".mkv":
            lines = [";FFMETADATA1"]
            for r in sorted(rows, key=lambda r: r["from"]):
                title = "".join("\\" + c if c in "=;#\\\n" else c for c in f"{r['reasons']} {r['note']}".strip())
                lines += ["[CHAPTER]", "TIMEBASE=1/1000", f"START={round(r['from'] / fps * 1000)}",
                          f"END={round((r['to'] + 1) / fps * 1000)}", f"title={title}"]
            meta = self.folder_of(clip) / "chapters.txt"
            meta.write_text("\n".join(lines) + "\n", "utf-8")
            try:
                Task().run([self.need("ffmpeg"), "-loglevel", "error", "-y", "-i", self.file(subject), "-f", "ffmetadata", "-i", meta,
                            "-map", "0", "-map_metadata", 1, "-map_chapters", 1, "-c", "copy", path], "FFmpeg")
            finally:
                meta.unlink(missing_ok=True)
        else:
            with open(path, "w", newline="", encoding="utf-8-sig") as file:
                table = csv.writer(file)
                table.writerow(["From", "To", "Worst", "Worst in the original video", "Worst frame", "Reasons", "Verdict", "Note"])
                for r in rows:
                    table.writerow([clock(r["from"] / fps), clock((r["to"] + 1) / fps), clock(r["worst"] / fps),
                                    clock(clip["start"] + r["worst"] / fps), r["worst"], r["reasons"], r["verdict"], r["note"]])
        return {"path": str(path)}

    def do_mpv(self, a, b, start, end):
        """Both sides next to each other in mpv, with the region in a loop."""
        clip = self.need_clip()
        fps = clip["fps"][0] / clip["fps"][1]
        loop = [f"--ab-loop-a={start / fps:.3f}", f"--ab-loop-b={(end + 1) / fps:.3f}", f"--start={start / fps:.3f}"]
        popen([self.need("mpv"), self.file(a), f"--external-file={self.file(b)}", "--lavfi-complex=[vid1][vid2]hstack[vo]", *loop])
        return True

    def do_reveal(self, path):
        """Opens a folder of the app, or the folder with an exported file."""
        folder = Path(path)
        folder = folder if folder.is_dir() else folder.parent
        if path == str(self.folder):
            folder.mkdir(exist_ok=True)
        if os.name == "nt":
            popen(["explorer", folder])
        return True

    # ---- builds of the tracers, and the space on the disk ----

    def do_rebuild(self, kind, text):
        source = self.settings.setdefault("sources", {})[kind] = text.strip() or "main"
        self.save_settings()
        return self.begin(lambda task: builds.rebuild(task, self.root, self.folder, kind, source))

    def do_keep(self, kind, name):
        found = encoders.available(self.folder, self.program("ffmpeg")).get(kind)
        if not found:
            raise Problem(f"There is no build of {encoders.NAMES[kind]} to keep.")
        builds.keep(self.folder, kind, found.program, name)
        return self.do_encoders()

    def do_space(self):
        return sum(f.stat().st_size for f in self.work.rglob("*") if f.is_file()) if self.work.is_dir() else 0

    def do_clear_work(self):
        """Deletes all clips and encodes but those of the open clip."""
        with self.lock:
            if self.job["running"]:
                raise Problem("Something is still running. Stop it first.")
            for folder in self.work.iterdir() if self.work.is_dir() else []:
                if folder.is_dir() and folder.name not in ("webview", "logs") and not (self.clip and folder.name == self.clip["id"]):
                    shutil.rmtree(folder, ignore_errors=True)
        return self.do_space()


def clock(seconds):
    minutes, seconds = divmod(round(seconds * 1000), 60000)
    return f"{minutes // 60}:{minutes % 60:02}:{seconds // 1000:02}.{seconds % 1000:03}"
