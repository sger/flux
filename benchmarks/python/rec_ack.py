#!/usr/bin/env python3

# Port of benchmarks/flux/rec_ack_direct.flx: sandmark's rec_seq_ack.

from __future__ import annotations

import sys


def ack(m: int, n: int) -> int:
    if m == 0:
        return n + 1
    if n == 0:
        return ack(m - 1, 1)
    return ack(m - 1, ack(m, n - 1))


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 11
    # ack(3, n) recurses about 2 ** (n + 3) deep.
    sys.setrecursionlimit(2 ** (n + 3) + 1000)
    print(ack(3, n))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
