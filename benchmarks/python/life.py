#!/usr/bin/env python3
# Port of benchmarks/flux/life.flx: Conway's Game of Life on a 48 x 48 board
# kept as a list of rows. Lists are cons cells (head, tail) ending in None.

from __future__ import annotations

import sys


def zeros(n: int):
    if n == 0:
        return None
    return (0, zeros(n - 1))


# Each cell plus its left and right neighbours.
def row_sums(row, left: int):
    if row is None:
        return None
    c, rest = row
    if rest is None:
        return (left + c, None)
    return (left + c + rest[0], row_sums(rest, c))


def add3(a, b, c):
    if a is None or b is None or c is None:
        return None
    return (a[0] + b[0] + c[0], add3(a[1], b[1], c[1]))


# The next row from the 3 x 3 sums, which include the cell itself.
def rule(sums, row):
    if sums is None or row is None:
        return None
    s, ss = sums
    c, cs = row
    return (1 if s == 3 or (c == 1 and s == 4) else 0, rule(ss, cs))


def step_rows(above, rows, blank):
    if rows is None:
        return None
    row, rest = rows
    return (step_row(above, row, first_or(rest, blank)), step_rows(row, rest, blank))


def first_or(rows, blank):
    if rows is not None:
        return rows[0]
    return blank


def step_row(above, row, below):
    return rule(add3(row_sums(above, 0), row_sums(row, 0), row_sums(below, 0)), row)


def generations(board, n: int, blank):
    while n != 0:
        board = step_rows(blank, board, blank)
        n -= 1
    return board


def count_row(row, acc: int) -> int:
    while row is not None:
        c, row = row
        acc += c
    return acc


def population(board, acc: int) -> int:
    while board is not None:
        row, board = board
        acc = count_row(row, acc)
    return acc


# A row of width cells with the given columns alive; cols is sorted.
def make_row(col: int, width: int, cols):
    if col == width:
        return None
    if cols is not None:
        c, cs = cols
        if c == col:
            return (1, make_row(col + 1, width, cs))
    return (0, make_row(col + 1, width, cols))


# The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
def start_row(r: int, width: int):
    if r == 22:
        return make_row(0, width, (23, (24, None)))
    if r == 23:
        return make_row(0, width, (22, (23, None)))
    if r == 24:
        return make_row(0, width, (23, None))
    return zeros(width)


def start(r: int, size: int):
    if r == size:
        return None
    return (start_row(r, size), start(r + 1, size))


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 100
    width = 48
    print(population(generations(start(0, width), n, zeros(width)), 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
