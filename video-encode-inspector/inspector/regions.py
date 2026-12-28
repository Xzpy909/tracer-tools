"""Finding the moments worth a look.

Every rule compares a frame with the rest of the clip. A fixed limit would flag nothing in one clip and everything in
the next, because an encoder that is behind is usually behind everywhere.
"""

import numpy as np

RULES = {
    "behind": 0.10,        # the part of all frames with the widest gap to the better rival
    "weak": 0.05,          # the part with the lowest scores
    "local": 0.05,         # the part whose worst spot is the furthest above the frame's average
    "sudden": 0.03,        # the part with the largest jumps
    "sudden_min": 1.5,     # smaller jumps than this don't count
    "join": 0.5,           # seconds between flagged frames that still belong together
    "longest": 2.0,        # seconds
    "count": 20,
}
# what another encoder already does better is the most useful to know
WEIGHTS = {"behind": 2.0, "weak": 1.0, "local": 1.0, "sudden": 1.0}


def find(subject, rivals, cuts, fps, rules=None):
    """`subject` and `rivals` hold the scores of an encode each; `cuts` are the first frames of new shots."""
    rules = {**RULES, **(rules or {})}
    s = np.asarray(subject["ssimu2"], float)
    n = len(s)
    if n < 2:
        return []
    shot = np.zeros(n, int)
    for cut in cuts:
        shot[cut:] += 1
    worst, norm = np.asarray(subject["butter"]["worst"], float), np.asarray(subject["butter"]["norm"], float)
    jump = np.abs(np.diff(s, prepend=s[0]))
    jump[[c for c in cuts if c < n]] = 0
    values = {"weak": -s, "local": worst / np.maximum(norm, 0.1), "sudden": jump}
    if rivals:
        values["behind"] = np.max([r["ssimu2"] for r in rivals], axis=0) - s
    found = []
    for reason, value in values.items():
        limit = np.quantile(value, 1 - rules[reason])
        flagged = value >= limit
        flagged &= value > np.median(value)          # a clip where all frames are the same has no worst ones
        if reason == "sudden":
            flagged &= value >= rules["sudden_min"]
        if reason == "behind":
            flagged &= value > 0
        spread = np.std(value) + 1e-9
        for frames in groups(np.flatnonzero(flagged), shot, max(1, round(rules["join"] * fps))):
            at = max(frames, key=lambda i: value[i])
            strength = (value[at] - np.median(value)) / spread * np.sqrt(len(frames)) * WEIGHTS[reason]
            found.append({"reason": reason, "from": int(frames[0]), "to": int(frames[-1]), "worst": int(at),
                          "rank": float(strength), "value": round(float(value[at] if reason != "weak" else s[at]), 2),
                          "peak": round(float(worst[at]), 2)})
    return pick(sorted(found, key=lambda r: -r["rank"]), shot, fps, rules)


def groups(frames, shot, gap):
    current = []
    for i in frames:
        if current and (i - current[-1] > gap or shot[i] != shot[current[-1]]):
            yield current
            current = []
        current.append(i)
    if current:
        yield current


def pick(found, shot, fps, rules):
    """Merges what describes the same moment, and keeps the best, with at least one from every shot."""
    near, half, least = round(0.375 * fps), round(rules["longest"] * fps / 2), max(1, round(0.125 * fps))
    kept = []
    for r in found:
        same = next((k for k in kept if abs(k["worst"] - r["worst"]) <= near and shot[k["worst"]] == shot[r["worst"]]), None)
        why = {"reason": r["reason"], "value": r["value"] if r["reason"] != "local" else r["peak"]}
        if same:
            if why["reason"] not in [w["reason"] for w in same["why"]]:
                same["why"].append(why)
            continue
        inside = np.flatnonzero(shot == shot[r["worst"]])
        start = max(int(inside[0]), min(r["worst"] - least, max(r["from"], r["worst"] - half)))
        end = min(int(inside[-1]), max(r["worst"] + least, min(r["to"], r["worst"] + half)))
        kept.append({"from": start, "to": end, "worst": r["worst"], "rank": round(r["rank"], 2), "why": [why]})
    limit = int(rules["count"])
    out = kept[:limit]
    shots = {shot[k["worst"]] for k in out}
    for k in kept[limit:]:
        if shot[k["worst"]] not in shots:
            shots.add(shot[k["worst"]])
            out.append(k)
    return out


def scene_cuts(planes):
    """The first frames of new shots, from small gray pictures of all frames."""
    if len(planes) < 3:
        return []
    small = np.asarray(planes, np.float32)
    change = np.abs(np.diff(small, axis=0)).mean(axis=(1, 2))
    cuts = []
    for i, c in enumerate(change):
        around = np.concatenate([change[max(0, i - 6):i], change[i + 1:i + 7]])
        if c > 12 and c > 3.5 * (np.median(around) + 0.5):
            cuts.append(i + 1)
    return cuts


def worst_blocks(source, encoded, rivals, size=32, count=3):
    """The blocks of a frame that are the furthest from the source, or fall behind the rivals the most."""
    def error(picture):
        d = (picture[..., :3].astype(np.float32) - source[..., :3]) ** 2
        h, w = d.shape[0] // size * size, d.shape[1] // size * size
        return d[:h, :w].mean(axis=2).reshape(h // size, size, w // size, size).mean(axis=(1, 3))
    lost = error(encoded)
    if rivals:
        lost = lost - np.min([error(r) for r in rivals], axis=0)
    order = np.argsort(-lost, axis=None)[:count]
    return [[int(o % lost.shape[1]) * size, int(o // lost.shape[1]) * size, size, size] for o in order if lost.flat[o] > 0]
