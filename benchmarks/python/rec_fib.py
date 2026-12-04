#!/usr/bin/env python3

# Port of benchmarks/flux/rec_fib_direct.flx: sandmark's rec_seq_fib.

from __future__ import annotations

import sys


def fib(n: int) -> int:
    return n if n < 2 else fib(n - 1) + fib(n - 2)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 40
    print(fib(n))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
