#!/usr/bin/env python3
"""Count edges that pass through nodes (other nodes, or their own nodes away
from the endpoints), in a
Graphviz-style SVG (dot or oxidot output).

    python3 scripts/overlaps.py drawing.svg [more.svg ...]

Nodes are their outline shapes (polygons, ellipses; paths as boxes), shrunk by 2pt
so that edges grazing a border do not count. Each edge path is flattened and
checked against every node; for its own end nodes, only points more than
4pt from the path ends count. Prints the number of
(edge, node) pairs that intersect, and lists them with -v.
"""
import html
import re
import sys

NUM = r"-?\d+(?:\.\d+)?(?:e-?\d+)?"
SHRINK = 2.0


def name_of(title):
    # Edge titles look like "tail->head" (ports as "tail:port").
    return html.unescape(title)


def strip_port(n):
    return n.split(":")[0] if ":" in n and not n.startswith('"') else n


def groups(svg, kind):
    """Yields the text of each top-level node/edge group (up to the next group)."""
    starts = [m for m in re.finditer(r'<g id="(node|edge|clust)\d+" class="(\w+)">', svg)]
    for i, m in enumerate(starts):
        if m.group(2) == kind:
            end = starts[i + 1].start() if i + 1 < len(starts) else len(svg)
            yield svg[m.end():end]


def shrink_poly(pts):
    cx = sum(x for x, _ in pts) / len(pts)
    cy = sum(y for _, y in pts) / len(pts)
    r = max(max(abs(x - cx), abs(y - cy)) for x, y in pts) or 1.0
    k = max(0.0, 1 - SHRINK / r)
    return [(cx + (x - cx) * k, cy + (y - cy) * k) for x, y in pts]


def nodes(svg):
    """Node outlines as lists of ("poly", points) / ("ellipse", cx, cy, rx, ry) / ("box", ...)."""
    out = {}
    for body in groups(svg, "node"):
        t = re.search(r"<title>(.*?)</title>", body)
        if not t:
            continue
        prims = []
        for m in re.finditer(r'<polygon[^>]*points="([^"]+)"', body):
            nums = [float(v) for v in re.findall(NUM, m.group(1))]
            pts = list(zip(nums[0::2], nums[1::2]))
            if len(pts) >= 3:
                prims.append(("poly", shrink_poly(pts)))
        for m in re.finditer(r'<ellipse[^>]*cx="([^"]+)" cy="([^"]+)" rx="([^"]+)" ry="([^"]+)"', body):
            cx, cy, rx, ry = map(float, m.groups())
            if rx > SHRINK and ry > SHRINK:
                prims.append(("ellipse", cx, cy, rx - SHRINK, ry - SHRINK))
        for m in re.finditer(r'<path[^>]* d="([^"]+)"', body):
            nums = [float(v) for v in re.findall(NUM, m.group(1))]
            xs, ys = nums[0::2], nums[1::2]
            prims.append(("box", min(xs) + SHRINK, min(ys) + SHRINK, max(xs) - SHRINK, max(ys) - SHRINK))
        if prims:
            out[name_of(t.group(1))] = prims
    return out


def in_poly(pts, p):
    inside = False
    j = len(pts) - 1
    for i in range(len(pts)):
        (xi, yi), (xj, yj) = pts[i], pts[j]
        if (yi > p[1]) != (yj > p[1]) and p[0] < (xj - xi) * (p[1] - yi) / (yj - yi) + xi:
            inside = not inside
        j = i
    return inside


def inside(p, prims):
    for pr in prims:
        if pr[0] == "poly" and in_poly(pr[1], p):
            return True
        if pr[0] == "ellipse" and ((p[0] - pr[1]) / pr[3]) ** 2 + ((p[1] - pr[2]) / pr[4]) ** 2 < 1:
            return True
        if pr[0] == "box" and pr[1] < p[0] < pr[3] and pr[2] < p[1] < pr[4]:
            return True
    return False


def flatten(d, steps=16):
    nums = [float(x) for x in re.findall(NUM, d)]
    pts = list(zip(nums[0::2], nums[1::2]))
    out = pts[:1]
    for i in range(0, len(pts) - 3, 3):
        p0, p1, p2, p3 = pts[i: i + 4]
        for k in range(1, steps + 1):
            t = k / steps
            mt = 1 - t
            out.append(tuple(mt ** 3 * p0[j] + 3 * mt * mt * t * p1[j] + 3 * mt * t * t * p2[j] + t ** 3 * p3[j] for j in range(2)))
    return out


def edges(svg):
    for body in groups(svg, "edge"):
        t = re.search(r"<title>(.*?)</title>", body)
        m = re.search(r'<path[^>]* d="([^"]+)"', body)
        if not t or not m:
            continue
        title = name_of(t.group(1))
        parts = re.split(r"->|--", title)
        if len(parts) != 2:
            continue
        yield strip_port(parts[0]), strip_port(parts[1]), flatten(m.group(1))


def count(svg, verbose=False):
    ns = nodes(svg)
    hits = []
    for t, h, pts in edges(svg):
        ends = (pts[0], pts[-1])
        for name, b in ns.items():
            # Endpoints count too: an edge may touch its own node only at its ends.
            own = name in (t, h)
            # Sample segments too, so a path crossing a node between samples counts.
            dense = []
            for a, c in zip(pts, pts[1:]):
                for k in range(4):
                    s = k / 4
                    dense.append((a[0] + (c[0] - a[0]) * s, a[1] + (c[1] - a[1]) * s))
            if own:
                dense = [p for p in dense if min(abs(p[0] - e[0]) + abs(p[1] - e[1]) for e in ends) > 4.0]
            if any(inside(p, b) for p in dense):
                hits.append((t, h, name))
    if verbose:
        for t, h, n in hits:
            print(f"  {t} -> {h} crosses {n}")
    return len(hits)


verbose = "-v" in sys.argv
for path in [a for a in sys.argv[1:] if a != "-v"]:
    print(path, count(open(path, encoding="utf-8").read(), verbose))
