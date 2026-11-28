#!/usr/bin/env python3
"""Count edge crossings in a Graphviz-style SVG (works for dot and oxidot output).

    python3 scripts/crossings.py drawing.svg [more.svg ...]

Each `<g class="edge">` contributes its first path; Bezier curves are flattened
and every pair of edges is checked for segment intersections. Touching at shared
endpoints (edges meeting at a node) is not counted.

Prints two numbers: all intersections (a pair can cross several times, and
edges fanning into one node often touch repeatedly), and the number of edge
pairs that cross and share no node, which is the usual crossing count.
"""
import re
import sys

NUM = r"-?\d+(?:\.\d+)?(?:e-?\d+)?"


def edge_paths(svg):
    """Yields (tail, head, path data) per edge (first path of each edge group)."""
    for g in re.finditer(r'<g id="edge\d+" class="edge">(.*?)</g>', svg, re.S):
        t = re.search(r"<title>(.*?)</title>", g.group(1))
        m = re.search(r'<path[^>]* d="([^"]+)"', g.group(1))
        if m:
            ends = re.split(r"&#45;&gt;|&#45;&#45;", t.group(1) if t else "")
            ends = [e.split(":")[0] for e in ends] + ["", ""]
            yield ends[0], ends[1], m.group(1)


def flatten(d, steps=8):
    nums = [float(x) for x in re.findall(NUM, d)]
    pts = list(zip(nums[0::2], nums[1::2]))
    if len(pts) < 4:
        return pts
    out = [pts[0]]
    for i in range(0, len(pts) - 3, 3):
        p0, p1, p2, p3 = pts[i: i + 4]
        for k in range(1, steps + 1):
            t = k / steps
            mt = 1 - t
            out.append(tuple(
                mt ** 3 * p0[j] + 3 * mt * mt * t * p1[j] + 3 * mt * t * t * p2[j] + t ** 3 * p3[j]
                for j in range(2)
            ))
    return out


def cross(a, b, c, d):
    def orient(p, q, r):
        return (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    d1, d2 = orient(c, d, a), orient(c, d, b)
    d3, d4 = orient(a, b, c), orient(a, b, d)
    return d1 * d2 < 0 and d3 * d4 < 0


def near(p, q, eps=3.0):
    return abs(p[0] - q[0]) < eps and abs(p[1] - q[1]) < eps


def count(svg):
    """Returns (intersections, crossing pairs of edges that share no node)."""
    items = [(t, h, flatten(d)) for t, h, d in edge_paths(svg)]
    items = [it for it in items if it[2]]
    boxes = [(min(x for x, _ in p), min(y for _, y in p), max(x for x, _ in p), max(y for _, y in p)) for _, _, p in items]
    total = 0
    pairs = 0
    for i in range(len(items)):
        for j in range(i + 1, len(items)):
            a, b = boxes[i], boxes[j]
            if a[2] < b[0] or b[2] < a[0] or a[3] < b[1] or b[3] < a[1]:
                continue
            (ti, hi, p), (tj, hj, q) = items[i], items[j]
            ends = [p[0], p[-1], q[0], q[-1]]
            hit = 0
            for s in range(len(p) - 1):
                for t in range(len(q) - 1):
                    if cross(p[s], p[s + 1], q[t], q[t + 1]):
                        mid = ((p[s][0] + p[s + 1][0]) / 2, (p[s][1] + p[s + 1][1]) / 2)
                        if not any(near(mid, e, 6.0) for e in ends):
                            hit += 1
            total += hit
            if hit and not ({ti, hi} & {tj, hj}):
                pairs += 1
    return total, pairs


for path in sys.argv[1:]:
    total, pairs = count(open(path, encoding="utf-8").read())
    print(path, total, pairs)
