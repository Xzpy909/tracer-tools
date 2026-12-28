"""Scores from FFVship, which runs on the graphics card."""

import json
import math

from .tools import Problem

METRICS = {"ssimu2": "SSIMULACRA2", "butter": "Butteraugli", "cvvdp": "CVVDP"}


def score(task, ffvship, metric, clip, encoded, target, text):
    """Runs one metric. Gives a list with a number for each frame; for CVVDP one number for the whole clip."""
    task.say(text)
    target.unlink(missing_ok=True)
    command = [ffvship, "--source", clip["file"], "--encoded", encoded, "--metric", METRICS[metric], "--json", target]
    if clip["copy"]:                                  # never leave an index next to the user's own file
        command.append("--cache-index")
    said = task.run(command, "FFVship")
    try:
        rows = json.loads(target.read_text("utf-8"))
    except (OSError, ValueError):
        raise Problem(f"FFVship gave no {METRICS[metric]} scores.\n{said}".strip()) from None
    finally:
        target.unlink(missing_ok=True)
    return read(rows, metric, clip["frames"])


def read(rows, metric, count):
    """FFVship writes a list with a row for each frame: one number, or for Butteraugli the 2-norm, 3-norm and worst spot."""
    rows = [row if isinstance(row, list) else [row] for row in rows]
    if not rows or not all(row and all(isinstance(v, (int, float)) for v in row) for row in rows):
        raise Problem(f"FFVship's {METRICS[metric]} answer has another form than expected.")
    if metric == "cvvdp":
        return round(float(rows[-1][-1]), 4)          # each number covers all frames up to its own
    if len(rows) != count:
        raise Problem(f"FFVship scored {len(rows)} frames, but the clip has {count}.")
    clean = [[float(v) if math.isfinite(v) else 0.0 for v in row] for row in rows]
    if metric == "ssimu2":
        return [round(row[0], 3) for row in clean]
    if len(clean[0]) < 3:
        raise Problem("FFVship's Butteraugli answer has no worst-spot value.")
    return {"norm": [round(row[1], 3) for row in clean], "worst": [round(row[2], 3) for row in clean]}
