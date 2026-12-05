#!/usr/bin/env python3

# Port of benchmarks/flux/mstate_direct.flx: the state is the loop's counter,
# beside the step count.

from __future__ import annotations

import sys


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10100
    i, c = n, 0
    while i != 0:
        i -= 1
        c += 1
    print(c)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
