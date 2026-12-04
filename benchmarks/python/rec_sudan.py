#!/usr/bin/env python3

# Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.

from __future__ import annotations

import sys


def sudan(n: int, x: int, y: int) -> int:
    if n == 0:
        return x + y
    if y == 0:
        return x
    inner = sudan(n, x, y - 1)
    return sudan(n - 1, inner, inner + y)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10000000
    last = 0
    for _ in range(n):
        last = sudan(2, 2, 2)
    print(last)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
