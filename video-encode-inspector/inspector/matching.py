"""Finding the quality at which an encoder comes closest to a size or a score."""

import math


def search(low, high, step, start, target, measure, close, rising=False, limit=9):
    """The quality from `low` to `high` whose measure is closest to `target`.

    `measure(q)` must fall while q rises (or rise, with `rising`). The search stops when it is within `close` of the
    target, when no step is left between the two neighbours, or after `limit` measures.
    """
    count = round((high - low) / step)
    sign = 1 if rising else -1
    seen = {}

    def value(i):
        if i not in seen:
            seen[i] = measure(low + i * step)
        return seen[i]

    under, over = -1, count + 1                      # the neighbours whose measure is known to be too small or large
    at = min(count, max(0, round((start - low) / step)))
    while len(seen) < limit:
        miss = value(at) - target
        if abs(miss) <= close:
            break
        if miss * sign < 0:
            under = at
        else:
            over = at
        if over - under <= 1:
            break
        at = guess(seen, under, over, target, count)
    best = min(seen, key=lambda i: abs(seen[i] - target))
    return low + best * step


def guess(seen, under, over, target, count):
    """Where a line through the two known neighbours meets the target, but at least a step inside of them."""
    middle = (under + over) // 2
    if under >= 0 and over <= count:
        rise = seen[over] - seen[under]
        # near an edge the line can creep, so it has to leave a tenth of the way on both sides
        edge = max(1, (over - under) // 10)
        if rise:
            middle = round(under + (target - seen[under]) / rise * (over - under))
        return min(over - edge, max(under + edge, middle)) if over - under > 2 * edge else (under + over) // 2
    if len(seen) >= 2:                               # everything so far is on one side: go on with the slope
        a, b = sorted(seen)[:2] if under < 0 else sorted(seen)[-2:]
        slope = (seen[b] - seen[a]) / (b - a)
        if slope:
            known = over if under < 0 else under
            middle = round(known + 1.2 * (target - seen[known]) / slope)
    elif under < 0:
        middle = over - max(1, count // 6)
    else:
        middle = under + max(1, count // 6)
    return min(over - 1, max(under + 1, middle))


def size_measure(size):
    """File sizes compare as ratios."""
    return math.log(max(1, size))
