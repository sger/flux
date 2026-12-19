#!/usr/bin/env python3
# Port of benchmarks/flux/fannkuch_redux.flx: the Benchmarks Game's
# fannkuch-redux, visiting the permutations in the same order and printing
# the checksum and the most flips. The lists are updated in place; the flips
# work on a copy of the permutation, as Flux's do. Each flip reverses the
# prefix with one slice assignment where Flux swaps element by element.

from __future__ import annotations

import sys


def flips(perm: list[int]) -> int:
    p = perm[:]
    n = 0
    k = p[0]
    while k != 0:
        p[: k + 1] = p[k::-1]
        n += 1
        k = p[0]
    return n


def run(n: int) -> tuple[int, int]:
    perm = list(range(n))
    count = list(range(n))
    r = n
    odd = False
    checksum = 0
    most = 0
    while True:
        # count[i] = i + 1 for 1 <= i < r: the counters below r start again.
        while r != 1:
            count[r - 1] = r
            r -= 1
        f = flips(perm)
        checksum = checksum - f if odd else checksum + f
        if f > most:
            most = f
        # The next permutation, and the r it leaves, or the end.
        r = 1
        while True:
            if r == n:
                return checksum, most
            first = perm[0]
            perm[0:r] = perm[1 : r + 1]
            perm[r] = first
            count[r] -= 1
            if count[r] > 0:
                break
            r += 1
        odd = not odd


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 7
    checksum, most = run(n)
    print(checksum)
    print(most)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
