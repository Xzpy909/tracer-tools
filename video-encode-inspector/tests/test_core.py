"""python -m unittest discover tests. The last test encodes, and needs FFmpeg, the encoders and a graphics card
(or SCORER, see fake_ffvship.py)."""

import os
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from inspector import encoders, frames, log, matching, metrics, regions, source  # noqa: E402
from inspector.session import Session  # noqa: E402
from inspector.tools import Problem, Task, find  # noqa: E402


class Matching(unittest.TestCase):
    def test_finds_the_closest_quality(self):
        for goal in (3.0, 7.77, 11.9):
            for start in (1, 30, 63):
                seen = []

                def measure(q):
                    seen.append(q)
                    return 12 - 0.15 * q - 0.0004 * q * q
                best = matching.search(0, 63, 1, start, goal, measure, 0.0)
                exact = min(range(64), key=lambda q: abs(12 - 0.15 * q - 0.0004 * q * q - goal))
                self.assertEqual(best, exact)
                self.assertEqual(len(seen), len(set(seen)))

    def test_target_out_of_reach(self):
        self.assertEqual(matching.search(1, 70, 0.25, 30, 99, lambda q: 10 - q / 10, 0.01), 1)
        self.assertEqual(matching.search(1, 70, 0.25, 30, -99, lambda q: 10 - q / 10, 0.01), 70)


class Tracer(unittest.TestCase):
    def test_speed(self):
        with tempfile.TemporaryDirectory() as folder:
            for name, text, help, given, expected in (
                    ("new", b"--speed", "  --quantizer 1-255   Smaller\n  --speed 0-9         0 makes", {"speed": 9}, ["--speed", 9]),
                    ("before-9", b"--speed", "  --speed 0-7         0 makes", {"speed": 9}, ["--speed", 7]),
                    ("before-help", b"--speed", "Error: Os { code: 2 }", {"speed": 9}, ["--speed", 7]),
                    ("default", b"--speed", "  --speed 0-9         0 makes", {}, ["--speed", 2]),
                    ("before-speeds", b"--quantizer", "", {"speed": 5}, [])):
                program = Path(folder) / f"av1enc-{name}.exe"
                program.write_bytes(text)
                encoder = encoders.Encoder("tracer", program, True)
                with mock.patch.object(encoders, "output", lambda _, text=help: text):
                    encoder.params()                     # remembers the highest speed
                command, = encoder.commands(encoder.options({"q": 80, "extra": "--bits 10", **given}), {}, "out.ivf", None)
                self.assertEqual(command, [program, "--quantizer", 80, *expected, "--bits", "10", "-", "out.ivf"])


class H264(unittest.TestCase):
    @unittest.skipUnless(find("ffmpeg"), "no FFmpeg")
    def test_order_and_colors(self):
        """A raw stream has no times, and B-frames are stored in another order than they are shown."""
        with tempfile.TemporaryDirectory() as folder:
            source_file, stream, mkv = (Path(folder) / n for n in ("a.mkv", "a.h264", "b.mkv"))
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=2", "-pix_fmt", "yuv420p10le", "-c:v", "ffv1", str(source_file)], check=True)
            encoder = encoders.Encoder("x264", Path(find("ffmpeg")), True)
            clip = {"file": str(source_file), "frames": 50, "fps": [25, 1], "primaries": 9, "transfer": 16, "matrix": 9}
            opts = encoder.options({"q": 5, "extra": "-bf 8 -x264-params b-adapt=0:b-pyramid=normal"})
            encoders.encode(Task(), find("ffmpeg"), encoder, opts, clip, stream, "")
            self.assertEqual(len(encoders.wrap_h264(clip, stream, mkv)), 50)
            made = source.probe(find("ffmpeg"), mkv)
            self.assertEqual([made[k] for k in ("primaries", "transfer", "matrix")], [9, 16, 9])
            info, all_frames = {"matrix": 9, "primaries": 1, "transfer": 1}, frames.Frames()
            for n in (0, 1, 7, 23, 49):
                a, b = (frames.rgba(all_frames.get(f, n), info).astype(int) for f in (source_file, mkv))
                self.assertLess(np.abs(a - b).mean(), 2, n)
            all_frames.clear()


class Log(unittest.TestCase):
    def test_notices_a_crash(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "a.txt"
            path.write_text("10:00:00.000  Python\n10:00:01.000  Closed\n", "utf-8")
            self.assertTrue(log.ended(path))
            path.write_text("10:00:00.000  Python\nWindows fatal exception: access violation\n", "utf-8")
            self.assertFalse(log.ended(path))


class Pictures(unittest.TestCase):
    @unittest.skipUnless(find("ffmpeg"), "no FFmpeg")
    def test_one_frame_for_many(self):
        """The page asks for a frame and for its thumbnail at the same time. This crashed."""
        with tempfile.TemporaryDirectory() as folder:
            video = Path(folder) / "a.mkv"
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=25:d=0.2", "-pix_fmt", "yuv420p10le", "-c:v", "ffv1", str(video)], check=True)
            info, all_frames, bad = {"matrix": 1, "primaries": 1, "transfer": 1}, frames.Frames(), []
            given = [all_frames.get(video, n) for n in range(5)]
            right = [frames.rgba(f, info) for f in given]

            def ask(width):
                for i in range(40):
                    picture = frames.rgba(given[i % 5], info, width)
                    if not width and not np.array_equal(picture, right[i % 5]):
                        bad.append(i)
            threads = [threading.Thread(target=ask, args=(w,)) for w in (None, 108, None, 108)]
            for t in threads:
                t.start()
            for t in threads:
                t.join()
            self.assertEqual(bad, [])
            all_frames.clear()


class Metrics(unittest.TestCase):
    def test_reads_ffvship(self):
        self.assertEqual(metrics.read([[80.1], [70]], "ssimu2", 2), [80.1, 70.0])
        self.assertEqual(metrics.read([[1, 2, 3]], "butter", 1), {"norm": [2.0], "worst": [3.0]})
        self.assertEqual(metrics.read([[9], [8.5]], "cvvdp", 2), 8.5)
        for bad in ([], {"a": 1}, [["x"]], [[1.0]]):
            with self.assertRaises(Problem):
                metrics.read(bad, "ssimu2", 2)


class Regions(unittest.TestCase):
    def test_finds_a_dip_and_stays_in_the_shot(self):
        n = 200
        noise = np.random.default_rng(1).normal(0, 0.2, n)
        score = 80 + noise
        score[96:106] -= 8
        butter = {"norm": [1.0] * n, "worst": list(3 + noise)}
        rival = {"ssimu2": 80 + noise}
        found = regions.find({"ssimu2": score, "butter": butter}, [rival], [100], 24)
        self.assertTrue(96 <= found[0]["worst"] < 106)
        for r in found:
            self.assertFalse(r["from"] < 100 <= r["to"])
            self.assertTrue(r["from"] <= r["worst"] <= r["to"])

    def test_nothing_in_an_even_clip(self):
        flat = {"ssimu2": [80.0] * 50, "butter": {"norm": [1.0] * 50, "worst": [2.0] * 50}}
        self.assertEqual(regions.find(flat, [flat], [], 24), [])

    def test_cuts(self):
        planes = [np.full((36, 64), 50 + i % 3) for i in range(20)] + [np.full((36, 64), 150 + i % 3) for i in range(20)]
        self.assertEqual(regions.scene_cuts(planes), [20])

    def test_blocks(self):
        a = np.zeros((90, 130, 4), np.uint8)
        b = a.copy()
        b[40:60, 70:90] = 90
        self.assertEqual(regions.worst_blocks(a, b, [a])[0], [64, 32, 32, 32])


class Whole(unittest.TestCase):
    """Odd kinds of video, from opening to regions."""

    KINDS = {
        "odd size, 8 bit rgb": (["-vf", "scale=321:181", "-pix_fmt", "gbrp", "-c:v", "ffv1"], "mkv"),
        "hdr10": (["-vf", "format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc", "-c:v", "ffv1"], "mkv"),
        "uneven frame rate": (["-vf", "select='mod(n,5)'", "-fps_mode", "vfr", "-c:v", "mpeg4"], "mp4"),
        "ntsc rate with b-frames": (["-r", "30000/1001", "-c:v", "mpeg4", "-bf", "2"], "mkv"),
        "full range 4:4:4": (["-pix_fmt", "yuvj444p", "-c:v", "mjpeg"], "mov"),
    }

    @unittest.skipUnless(find("ffmpeg"), "no FFmpeg")
    def test_kinds(self):
        for name, (options, kind) in self.KINDS.items():
            with self.subTest(name), tempfile.TemporaryDirectory() as folder:
                video = Path(folder) / f"väg 1.{kind}"
                subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=2", *options, str(video)], check=True)
                session = Session()
                session.work = Path(folder) / "work"
                session.save_settings = lambda: None
                session.do_open(str(video))
                clip = self.wait(session, session.do_make_clip(0.5, 20))
                self.assertEqual(clip["frames"], 20)
                made = source.probe(session.program("ffmpeg"), clip["file"])
                self.assertTrue(made["tagged"])
                self.assertEqual([made[k] for k in ("primaries", "transfer", "matrix")], [clip[k] for k in ("primaries", "transfer", "matrix")])
                if name == "hdr10":
                    self.assertEqual(clip["transfer"], 16)
                self.assertEqual((clip["w"] % 2, clip["h"] % 2), (0, 0))
                self.assertEqual(session.picture("src", 19).shape, (clip["h"], clip["w"], 4))
                whole = self.wait(session, session.do_make_clip(0, 0))
                self.assertGreater(whole["frames"], 35)
                self.wait(session, session.do_make_clip(0.5, 20))
                found = session.do_encoders()["list"]
                if not found or not session.program("ffvship"):
                    continue
                lanes = {e["id"]: {"speed": 8, "passes": "1"} for e in found}
                opts = self.wait(session, session.do_run(lanes, "set", "tracer"))["opts"]
                results = session.do_results(opts)
                for id, r in results.items():
                    self.assertEqual(len(r["ssimu2"]), 20)
                    # the test picture is far too bright as HDR for SSIMULACRA 2, but CVVDP can judge it
                    good = r["cvvdp"] > 9 if name == "hdr10" else np.mean(r["ssimu2"]) > 30
                    self.assertTrue(good, (name, id, np.mean(r["ssimu2"]), r["cvvdp"]))
                    source_picture = session.picture("src", 10)[..., :3].astype(int)
                    self.assertLess(np.abs(session.picture(r["key"], 10)[..., :3] - source_picture).mean(), 8, (name, id))
                session.frames.clear()

    def wait(self, session, _):
        while session.do_job()["running"]:
            time.sleep(0.05)
        self.assertIsNone(session.do_job()["problem"])
        return session.do_job()["result"]


if __name__ == "__main__":
    unittest.main()
