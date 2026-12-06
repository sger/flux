#!/usr/bin/env python3

# Port of benchmarks/flux/handler_sieve_direct.flx: each number is tested
# against the primes found so far, newest first, as the handlers test it.

from __future__ import annotations

import sys


def no_divisor(e: int, found: list[int]) -> bool:
    for p in reversed(found):
        if e % p == 0:
            return False
    return True


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 60000
    found: list[int] = []
    acc = 0
    for i in range(2, n):
        if no_divisor(i, found):
            found.append(i)
            acc += i
    print(acc)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
