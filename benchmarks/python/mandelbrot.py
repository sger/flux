#!/usr/bin/env python3
# Port of benchmarks/flux/mandelbrot.flx: the Benchmarks Game's mandelbrot on
# an n x n grid, 50 iterations a point, eight pixels to a byte, each row
# padded to a whole byte. Like the Flux program it prints a hash of the bytes
# instead of the PBM file. Coordinates are computed from the indices as
# Floats with the Flux program's operation order.

from __future__ import annotations

import sys

HASH_MOD = 1000000007


def rows(n: int) -> int:
    fn = float(n)
    h = 0
    for y in range(n):
        ci = 2.0 * float(y) / fn - 1.0
        byte = 0
        bits = 0
        for x in range(n):
            cr = 2.0 * float(x) / fn - 1.5
            zr = zi = tr = ti = 0.0
            # 1 if the point stays bounded for 50 iterations, else 0.
            inside = 1
            for _ in range(50):
                if tr + ti > 4.0:
                    inside = 0
                    break
                zi = 2.0 * zr * zi + ci
                zr = tr - ti + cr
                tr = zr * zr
                ti = zi * zi
            else:
                if tr + ti > 4.0:
                    inside = 0
            b = byte * 2 + inside
            if bits == 7:
                h = (h * 31 + b) % HASH_MOD
                byte = 0
                bits = 0
            else:
                byte = b
                bits += 1
        if bits != 0:
            h = (h * 31 + byte * 2 ** (8 - bits)) % HASH_MOD
    return h


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 200
    print(rows(n))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
