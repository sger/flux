#!/usr/bin/env python3
# Port of benchmarks/flux/knights.flx: knight's tours by Warnsdorff's rule.
# The visited squares are cons cells (head, tail) ending in None.

from __future__ import annotations

import sys


def moves():
    return ((1, 2), ((2, 1), ((2, -1), ((1, -2), ((-1, -2), ((-2, -1), ((-2, 1), ((-1, 2), None))))))))


def member(x: int, xs) -> bool:
    while xs is not None:
        y, xs = xs
        if x == y:
            return True
    return False


# Whether the knight can land on (r, c): on the board and not yet visited.
def free(r: int, c: int, n: int, path) -> bool:
    return r >= 0 and r < n and c >= 0 and c < n and not member(r * n + c, path)


def degree(r: int, c: int, n: int, path, ms, acc: int) -> int:
    while ms is not None:
        (dr, dc), ms = ms
        if free(r + dr, c + dc, n, path):
            acc += 1
    return acc


# The free square with the fewest onward moves, or -1 if there is none.
def best(r: int, c: int, n: int, path, ms, sq: int, deg: int) -> int:
    while ms is not None:
        (dr, dc), ms = ms
        if free(r + dr, c + dc, n, path):
            cand = (r + dr) * n + c + dc
            d = degree(r + dr, c + dc, n, path, moves(), 0)
            if d < deg:
                sq = cand
                deg = d
    return sq


def tour(sq: int, n: int, path):
    while True:
        nxt = best(sq // n, sq % n, n, path, moves(), -1, 9)
        if nxt < 0:
            return path
        sq = nxt
        path = (nxt, path)


def hash_path(path, acc: int) -> int:
    while path is not None:
        sq, path = path
        acc = (acc * 67 + sq + 1) % 1000000007
    return acc


def run(i: int, acc: int) -> int:
    while i != 0:
        start = i % 64
        acc = (acc + hash_path(tour(start, 8, (start, None)), 0)) % 1000000007
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
    print(run(n, 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
