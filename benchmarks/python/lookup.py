#!/usr/bin/env python3
# Port of benchmarks/flux/lookup.flx. The list is linked: None, or a pair of
# a number and the rest.

from __future__ import annotations

import sys


def lookup(xs, pred):
    while xs is not None:
        x, xs = xs
        if pred(x):
            return x
    return None


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 1000
    xs = None
    for x in range(1000000, 0, -1):
        xs = (x, xs)
    found = 0
    for i in range(n, 0, -1):
        if lookup(xs, lambda x: x + i == 0) is not None:
            found += 1
    print(found)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
