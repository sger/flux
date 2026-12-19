#!/usr/bin/env python3
# Port of benchmarks/flux/constraints.flx: nofib's five n-queens solvers (bt,
# bm, bjbt, bjbt', fc) as strict searches. Lists are cons cells (head, tail)
# ending in None; an assignment is (var, value), a conflict is UNKNOWN or
# ("known", vars), and a backjumping result is (vars, count).

from __future__ import annotations

import sys

UNKNOWN = ("unknown",)


def abs_(x: int) -> int:
    return -x if x < 0 else x


# Whether two queens don't attack each other.
def rel(i: int, m: int, j: int, k: int) -> bool:
    return m != k and abs_(i - j) != abs_(m - k)


def max_level(s) -> int:
    if s is not None:
        return s[0][0]
    return 0


def reverse(xs, acc):
    while xs is not None:
        x, xs = xs
        acc = (x, acc)
    return acc


def elem(x: int, xs) -> bool:
    while xs is not None:
        y, xs = xs
        if x == y:
            return True
    return False


def append(xs, ys):
    if xs is None:
        return ys
    x, rest = xs
    return (x, append(rest, ys))


# ys without the elements of xs.
def without(ys, xs):
    if ys is None:
        return None
    y, rest = ys
    if elem(y, xs):
        return without(rest, xs)
    return (y, without(rest, xs))


def union(xs, ys):
    return append(xs, without(ys, xs))


def is_conflict(c) -> bool:
    return c[0] == "known" and c[1] is not None


def is_solution(c) -> bool:
    return c[0] == "known" and c[1] is None


def check_complete(s, n: int):
    if max_level(s) == n:
        return ("known", None)
    return UNKNOWN


# The first earlier assignment, oldest first, that (i, m) conflicts with.
def first_conflict(i: int, m: int, earlier):
    while earlier is not None:
        (j, k), earlier = earlier
        if not rel(i, m, j, k):
            return (i, (j, None))
    return None


def bt_label(s, n: int):
    if s is None:
        return UNKNOWN
    (i, m), rest = s
    c = first_conflict(i, m, reverse(rest, None))
    if c is None:
        return check_complete(s, n)
    return ("known", c)


def bt(s, n: int, lab) -> int:
    if max_level(s) == n:
        return 1 if is_solution(lab) else 0
    return bt_kids(s, n, 1, 0)


def bt_kids(s, n: int, j: int, acc: int) -> int:
    while j <= n:
        acc += bt_child(((max_level(s) + 1, j), s), n)
        j += 1
    return acc


def bt_child(c, n: int) -> int:
    lab = bt_label(c, n)
    if is_conflict(lab):
        return 0
    return bt(c, n, lab)


def unknowns(k: int):
    if k == 0:
        return None
    return (UNKNOWN, unknowns(k - 1))


def empty_rows(k: int, n: int):
    if k == 0:
        return None
    return (unknowns(n), empty_rows(k - 1, n))


def empty_table(n: int):
    return (None, empty_rows(n, n))


def mark(c, v: int, x: int, var: int, val: int):
    if c[0] == "unknown":
        if rel(v, x, var, val):
            return UNKNOWN
        return ("known", (v, (var, None)))
    return c


def fill_row(v: int, x: int, row, var: int, val: int):
    if row is None:
        return None
    c, rest = row
    return (mark(c, v, x, var, val), fill_row(v, x, rest, var, val + 1))


def fill_rows(v: int, x: int, rows, var: int):
    if rows is None:
        return None
    row, rest = rows
    return (fill_row(v, x, row, var, 1), fill_rows(v, x, rest, var + 1))


# The table for s's children: the rows after s's own, marked with what s's
# latest assignment rules out.
def fill(s, rows):
    if s is None:
        return rows
    v, x = s[0]
    return fill_rows(v, x, rows, v + 1)


def tail(rows):
    if rows is not None:
        return rows[1]
    return None


def nth(row, i: int):
    while row is not None:
        c, row = row
        if i == 0:
            return c
        i -= 1
    return UNKNOWN


def cached(s, tbl, n: int):
    if s is None:
        return UNKNOWN
    x = s[0][1]
    if tbl is not None:
        c = nth(tbl[0], x - 1)
        if c[0] == "unknown":
            return check_complete(s, n)
        return c
    return check_complete(s, n)


def all_conflicts(row) -> bool:
    while row is not None:
        c, row = row
        if not is_conflict(c):
            return False
    return True


def collect(row):
    if row is not None and row[0][0] == "known":
        c, rest = row
        return union(c[1], collect(rest))
    return None


def wiped(tbl, c):
    while tbl is not None:
        row, tbl = tbl
        if all_conflicts(row):
            return ("known", collect(row))
    return c


def tab_label(s, tbl, n: int, fc: bool):
    if fc:
        return wiped(tbl, cached(s, tbl, n))
    return cached(s, tbl, n)


def tab(s, tbl, n: int, fc: bool, lab) -> int:
    if max_level(s) == n:
        return 1 if is_solution(lab) else 0
    return tab_kids(s, fill(s, tail(tbl)), n, fc, 1, 0)


def tab_kids(s, ctbl, n: int, fc: bool, j: int, acc: int) -> int:
    while j <= n:
        acc += tab_child(((max_level(s) + 1, j), s), ctbl, n, fc)
        j += 1
    return acc


def tab_child(c, ctbl, n: int, fc: bool) -> int:
    lab = tab_label(c, ctbl, n, fc)
    if is_conflict(lab):
        return 0
    return tab(c, ctbl, n, fc, lab)


# Backjumping: s's label after bj, and if the label is no conflict, the
# solutions below s.
def bj(s, n: int):
    lab = bt_label(s, n)
    if lab[0] == "known":
        cs = lab[1]
        return (cs, 1 if max_level(s) == n and cs is None else 0)
    return combine(s, n, 1, None)


def combine(s, n: int, j: int, acc):
    while j <= n:
        cs, count = bj(((max_level(s) + 1, j), s), n)
        if elem(max_level(s) + 1, cs):
            acc = union(cs, acc)
            j += 1
        elif cs is None:
            return (None, count + bj_rest(s, n, j + 1, 0))
        else:
            return (cs, 0)
    return (acc, 0)


def bj_rest(s, n: int, j: int, acc: int) -> int:
    while j <= n:
        acc += kept(bj(((max_level(s) + 1, j), s), n))
        j += 1
    return acc


def kept(r) -> int:
    cs, count = r
    return count if cs is None else 0


def bj_root(n: int, j: int, prime: bool) -> int:
    while j <= n:
        cs, count = bj(((1, j), None), n)
        if elem(1, cs):
            j += 1
        elif cs is None:
            return count + bj_rest(None, n, j + 1, 0)
        elif prime:
            return 0
        else:
            return bj_rest(None, n, j + 1, 0)
    return 0


def solve_all(n: int) -> int:
    t = empty_table(n)
    return (
        bt(None, n, UNKNOWN)
        + tab(None, t, n, False, UNKNOWN)
        + bj_root(n, 1, False)
        + bj_root(n, 1, True)
        + tab(None, t, n, True, ("known", None))
    )


def run(i: int, acc: int) -> int:
    while i != 0:
        acc += solve_all(6 + i % 3)
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
    print(run(n, 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
