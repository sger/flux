#!/usr/bin/env python3

# Port of benchmarks/flux/rec_tak_direct.flx: sandmark's rec_seq_tak.

from __future__ import annotations

import sys


def tak(x: int, y: int, z: int) -> int:
    if y < x:
        return tak(tak(x - 1, y, z), tak(y - 1, z, x), tak(z - 1, x, y))
    return z


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 40
    print(tak(n, 20, 11))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
