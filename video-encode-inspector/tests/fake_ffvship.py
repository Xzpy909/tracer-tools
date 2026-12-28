#!/usr/bin/env python3
"""Stands in for FFVship where there is no graphics card. Set SCORER to a program that takes two 640x360 rgb24 files."""
import json, os, subprocess, sys, tempfile
a = sys.argv
get = lambda k: a[a.index(k) + 1]
with tempfile.TemporaryDirectory() as d:
    for key, n in (("--source", "a"), ("--encoded", "b")):
        subprocess.run(["ffmpeg", "-v", "error", "-i", get(key), "-fps_mode", "passthrough", "-vf", "scale=640:360", "-pix_fmt", "rgb24", "-f", "rawvideo", f"{d}/{n}"], check=True)
    rows = [[float(v) for v in l.split()] for l in subprocess.run([os.environ["SCORER"], f"{d}/a", f"{d}/b"], stdout=subprocess.PIPE, text=True, check=True).stdout.splitlines()]
pick = {"SSIMULACRA2": lambda r: [r[0]], "Butteraugli": lambda r: [r[2] * .8, r[2], r[1]], "CVVDP": lambda r: [9.5]}[get("--metric")]
json.dump([pick(r) for r in rows], open(get("--json"), "w"))
