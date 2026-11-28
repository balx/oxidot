#!/usr/bin/env python3
"""Deterministic random DAG-ish digraphs for benchmarks.

    python3 scripts/gen_graph.py NODES EDGES [SEED] > graph.gv

Nodes sit on levels 30 wide and edges go 1-3 levels down (1% to any later
level), like dependency graphs; a few small clusters are added.
"""
import random
import sys

n = int(sys.argv[1])
m = int(sys.argv[2])
rng = random.Random(int(sys.argv[3]) if len(sys.argv) > 3 else 1)
print("digraph G {")
print("  node [shape=box];")
for c in range(min(3, n // 50)):
    first = rng.randrange(n - 5)
    members = " ".join(f"n{first + k}" for k in range(5))
    print(f"  subgraph cluster_{c} {{ label=\"cluster {c}\"; {members} }}")
width = 30
for _ in range(m):
    a = rng.randrange(n)
    span = rng.choice([1, 1, 1, 2, 2, 3])
    level = a // width + span
    if rng.random() < 0.99:
        b = min(n - 1, level * width + rng.randrange(width))
    else:
        b = rng.randrange(min(n - 1, (a // width + 1) * width), n)
    if a == b:
        continue
    print(f"  n{a} -> n{b};")
print("}")
