#!/usr/bin/env python3
# Port of benchmarks/flux/hamming.flx. The ordered lists are Python lists,
# merged by a loop: linked ones would recurse once per element.

from __future__ import annotations

import sys


def merge(xs, ys):
    out = []
    i = j = 0
    while i < len(xs) and j < len(ys):
        if xs[i] <= ys[j]:
            out.append(xs[i])
            i += 1
        else:
            out.append(ys[j])
            j += 1
    out.extend(xs[i:])
    out.extend(ys[j:])
    return out


# The elements of xs times p that stay within the limit.
def scale(xs, p, limit):
    out = []
    for x in xs:
        if x > limit // p:
            break
        out.append(x * p)
    return out


# xs, and every product of an element with a power of p.
def close(xs, p, limit):
    if not xs:
        return []
    return merge(xs, close(scale(xs, p, limit), p, limit))


def hamming(limit):
    return close(close(close([1], 2, limit), 3, limit), 5, limit)


def sum_mod(xs):
    acc = 0
    for x in xs:
        acc = (acc * 31 + x) % 1000000007
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    total = 0
    for i in range(n, 0, -1):
        total = (total + sum_mod(hamming(100000000000000000 - i))) % 1000000007
    print(total)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
