#!/usr/bin/env python3
# Port of benchmarks/flux/spectral_norm.flx: the Benchmarks Game's
# spectral-norm, ten rounds of the power method on A^T A. A(i, j) is computed
# from the indices as Floats with the Flux program's operation order, and
# every sum runs in index order. It prints round(norm * 1e9), rounding half
# away from zero as Flux's round does.

from __future__ import annotations

import math
import sys


def times(u: list[float], fs: list[float]) -> list[float]:
    # (A u)[i] = sum over j of A(i, j) * u[j]
    out = []
    for fi in fs:
        s = 0.0
        for fj, uj in zip(fs, u):
            s += 1.0 / ((fi + fj) * (fi + fj + 1.0) / 2.0 + fi + 1.0) * uj
        out.append(s)
    return out


def times_t(u: list[float], fs: list[float]) -> list[float]:
    # (A^T u)[i] = sum over j of A(j, i) * u[j]
    out = []
    for fi in fs:
        s = 0.0
        for fj, uj in zip(fs, u):
            s += 1.0 / ((fj + fi) * (fj + fi + 1.0) / 2.0 + fj + 1.0) * uj
        out.append(s)
    return out


def times_at_a(u: list[float], fs: list[float]) -> list[float]:
    return times_t(times(u, fs), fs)


def dot(u: list[float], v: list[float]) -> float:
    s = 0.0
    for a, b in zip(u, v):
        s += a * b
    return s


def power(n: int) -> float:
    fs = [float(i) for i in range(n)]
    u = [1.0] * n
    for _ in range(9):
        v = times_at_a(u, fs)
        u = times_at_a(v, fs)
    v = times_at_a(u, fs)
    u = times_at_a(v, fs)
    return math.sqrt(dot(u, v) / dot(v, v))


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    print(math.floor(power(n) * 1.0e9 + 0.5))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
