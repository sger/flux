#!/usr/bin/env python3
# Port of benchmarks/flux/k_nucleotide.flx: the Benchmarks Game's k-nucleotide
# on a sequence it builds itself, n characters from fasta's Homo sapiens
# frequencies and generator from seed 42, in upper case. It counts every
# substring of length k in a dict keyed by str, a full table for each of
# k = 1, 2, 3, 4, 6, 12 and 18, and prints counts where the reference
# programs print percentages, as the Flux program does. The 1- and 2-mers are
# ordered with sorted() where Flux uses an insertion sort; the order is the
# same.

from __future__ import annotations

import sys

HOMO_SAPIENS = [("A", 0.3029549426680), ("C", 0.1979883004921), ("G", 0.1975473066391), ("T", 0.3015094502008)]


def cumulative(fs: list[tuple[str, float]]) -> list[tuple[str, float]]:
    out = []
    s = 0.0
    for c, p in fs:
        s = s + p
        out.append((c, s))
    return out


def sequence(fs: list[tuple[str, float]], seed: int, n: int) -> str:
    acc = []
    for _ in range(n):
        seed = (seed * 3877 + 29573) % 139968
        r = seed / 139968.0
        for c, p in fs:
            if r < p:
                break
        acc.append(c)
    return "".join(acc)


def frequencies(seq: str, k: int) -> dict[str, int]:
    table: dict[str, int] = {}
    for i in range(len(seq) - k + 1):
        key = seq[i : i + k]
        table[key] = table.get(key, 0) + 1
    return table


def sorted_counts(seq: str, k: int) -> None:
    table = frequencies(seq, k)
    # Higher count first; on a tie, the name first in byte order.
    for key, c in sorted(table.items(), key=lambda e: (-e[1], e[0])):
        print(key + " " + str(c))


def count_of(seq: str, fragment: str) -> None:
    table = frequencies(seq, len(fragment))
    print(str(table.get(fragment, 0)) + " " + fragment)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10000
    seq = sequence(cumulative(HOMO_SAPIENS), 42, n)
    sorted_counts(seq, 1)
    sorted_counts(seq, 2)
    count_of(seq, "GGT")
    count_of(seq, "GGTA")
    count_of(seq, "GGTATT")
    count_of(seq, "GGTATTTTAATT")
    count_of(seq, "GGTATTTTAATTTATAGT")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
