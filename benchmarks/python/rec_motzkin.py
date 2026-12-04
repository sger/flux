#!/usr/bin/env python3

# Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's
# rec_seq_motzkin.

from __future__ import annotations

import sys


def sum_to(f, i: int, stop: int, acc: int) -> int:
    while i <= stop:
        acc += f(i)
        i += 1
    return acc


def motz(n: int) -> int:
    if n <= 1:
        return 1
    limit = n - 2
    return motz(n - 1) + sum_to(lambda i: motz(i) * motz(limit - i), 0, limit, 0)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 21
    print(motz(n))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
