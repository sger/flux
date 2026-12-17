#!/usr/bin/env python3
# Port of benchmarks/flux/pyth.flx.

from __future__ import annotations

import sys


def fold_int(lo, hi, acc, f):
    for i in range(lo, hi + 1):
        acc = f(i, acc)
    return acc


# A step that returns None stops the fold.
def fold_while(lo, hi, acc, f):
    for i in range(lo, hi + 1):
        step = f(i, acc)
        if step is None:
            return acc
        acc = step
    return acc


def pyth(n: int) -> int:
    def for_x(x, xcount):
        xx = x * x

        def for_y(y, ycount):
            yy = y * y

            def for_z(z, zcount):
                zz = z * z
                if xx + yy == zz:
                    return zcount + 1
                if xx + yy >= zz and x + y + z <= n:
                    return zcount
                return None

            return fold_while(y + 1, n // 2, ycount, for_z)

        return fold_int(x + 1, n // 2, xcount, for_y)

    return fold_int(1, n // 3, 0, for_x)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 4000
    print(pyth(n))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
