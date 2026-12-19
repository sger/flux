#!/usr/bin/env python3
# Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals, n times. Z is
# None and S(p) is the 1-tuple (p,).

from __future__ import annotations

import sys


def add(x, y):
    if x is None:
        return y
    return (add(x[0], y),)


# x * y + acc
def mul(x, y, acc):
    while y is not None:
        acc = add(x, acc)
        y = y[0]
    return acc


# x ^ y * acc
def pow_(x, y, acc):
    while y is not None:
        acc = mul(x, acc, None)
        y = y[0]
    return acc


def from_int(n: int):
    if n < 1:
        return None
    return (from_int(n - 1),)


def to_int(x, acc: int) -> int:
    while x is not None:
        acc += 1
        x = x[0]
    return acc


def run(i: int, acc: int) -> int:
    while i != 0:
        n = pow_(from_int(3), from_int(8), from_int(1 + i % 2))
        acc = (acc + to_int(n, 0)) % 1000000007
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    print(run(n, 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
