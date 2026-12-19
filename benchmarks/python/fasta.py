#!/usr/bin/env python3
# Port of benchmarks/flux/fasta.flx: the Benchmarks Game's fasta, three DNA
# sequences 60 characters a line: the ALU repeat for 2n characters, then 3n
# and 5n characters picked by the IUB and Homo sapiens frequencies from the
# reference generator. The seed is an int where Flux's is a Float holding the
# same integer values; each random line is joined from one-character strings.

from __future__ import annotations

import sys

ALU = "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"

# ALU twice, so a line that wraps past its end is one slice.
ALU_TWICE = ALU + ALU

IUB = [("a", 0.27), ("c", 0.12), ("g", 0.12), ("t", 0.27), ("B", 0.02), ("D", 0.02), ("H", 0.02), ("K", 0.02), ("M", 0.02), ("N", 0.02), ("R", 0.02), ("S", 0.02), ("V", 0.02), ("W", 0.02), ("Y", 0.02)]

HOMO_SAPIENS = [("a", 0.3029549426680), ("c", 0.1979883004921), ("g", 0.1975473066391), ("t", 0.3015094502008)]


def cumulative(fs: list[tuple[str, float]]) -> list[tuple[str, float]]:
    out = []
    s = 0.0
    for c, p in fs:
        s = s + p
        out.append((c, s))
    return out


def repeat(left: int) -> None:
    pos = 0
    while left > 0:
        k = left if left < 60 else 60
        print(ALU_TWICE[pos : pos + k])
        pos = (pos + k) % 287
        left -= k


def random(fs: list[tuple[str, float]], seed: int, left: int) -> int:
    while left > 0:
        k = left if left < 60 else 60
        acc = []
        for _ in range(k):
            seed = (seed * 3877 + 29573) % 139968
            r = seed / 139968.0
            # The first character whose running sum is above r; the last if
            # none is.
            for c, p in fs:
                if r < p:
                    break
            acc.append(c)
        print("".join(acc))
        left -= k
    return seed


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 1000
    print(">ONE Homo sapiens alu")
    repeat(n * 2)
    print(">TWO IUB ambiguity codes")
    seed = random(cumulative(IUB), 42, n * 3)
    print(">THREE Homo sapiens frequency")
    random(cumulative(HOMO_SAPIENS), seed, n * 5)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
