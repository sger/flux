#!/usr/bin/env python3

# Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's
# rec_seq_evenodd. Python has no tail calls, so each walk of the mutual
# recursion is a loop over the same n steps, and the Bool is printed as
# Flux prints it, in lower case.

from __future__ import annotations

import sys


def walk(n: int, start: bool) -> bool:
    """Where the walk from n ends: even(n) starts on True, odd(n) on False."""
    at = start
    while n != 0:
        at = not at
        n -= 1
    return at


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 500000000
    print("true" if walk(n, True) and not walk(n, False) else "false")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
