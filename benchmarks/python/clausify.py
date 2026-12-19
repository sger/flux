#!/usr/bin/env python3
# Port of benchmarks/flux/clausify.flx: a formula to clausal form, by
# rewriting it in passes. Formulas are tagged tuples, lists are cons cells
# (head, tail) ending in None, and a clause is the pair (pos, neg).

from __future__ import annotations

import sys


def elim(f):
    tag = f[0]
    if tag == "sym":
        return ("sym", f[1])
    if tag == "not":
        return ("not", elim(f[1]))
    if tag == "dis":
        return ("dis", elim(f[1]), elim(f[2]))
    if tag == "con":
        return ("con", elim(f[1]), elim(f[2]))
    if tag == "imp":
        return ("dis", ("not", elim(f[1])), elim(f[2]))
    p, q = f[1], f[2]
    return ("con", elim(("imp", p, q)), elim(("imp", q, p)))


def negin(f):
    tag = f[0]
    if tag == "not":
        p = f[1]
        ptag = p[0]
        if ptag == "dis":
            return ("con", negin(("not", p[1])), negin(("not", p[2])))
        if ptag == "con":
            return ("dis", negin(("not", p[1])), negin(("not", p[2])))
        if ptag == "not":
            return negin(p[1])
        return f
    if tag == "dis":
        return ("dis", negin(f[1]), negin(f[2]))
    if tag == "con":
        return ("con", negin(f[1]), negin(f[2]))
    return f


def conjunct(f) -> bool:
    return f[0] == "con"


def disin(f):
    tag = f[0]
    if tag == "dis":
        p, q = f[1], f[2]
        if q[0] == "con":
            return ("con", disin(("dis", p, q[1])), disin(("dis", p, q[2])))
        if p[0] == "con":
            return ("con", disin(("dis", p[1], q)), disin(("dis", p[2], q)))
        return disin_parts(disin(p), disin(q))
    if tag == "con":
        return ("con", disin(f[1]), disin(f[2]))
    return f


def disin_parts(dp, dq):
    if conjunct(dp) or conjunct(dq):
        return disin(("dis", dp, dq))
    return ("dis", dp, dq)


def split(f, acc):
    if f[0] == "con":
        return split(f[1], split(f[2], acc))
    return (f, acc)


def insert(x: int, xs):
    if xs is None:
        return (x, None)
    y, ys = xs
    if x < y:
        return (x, xs)
    if x > y:
        return (y, insert(x, ys))
    return xs


def clause(f, c):
    tag = f[0]
    if tag == "dis":
        return clause(f[1], clause(f[2], c))
    if tag == "sym":
        return (insert(f[1], c[0]), c[1])
    if tag == "not" and f[1][0] == "sym":
        return (c[0], insert(f[1][1], c[1]))
    return c


def member(x: int, xs) -> bool:
    while xs is not None:
        y, xs = xs
        if x == y:
            return True
    return False


def taut(pos, neg) -> bool:
    while pos is not None:
        x, pos = pos
        if member(x, neg):
            return True
    return False


def compare_lists(xs, ys) -> int:
    while True:
        if xs is None:
            return 0 if ys is None else -1
        if ys is None:
            return 1
        x, xs = xs
        y, ys = ys
        if x < y:
            return -1
        if x > y:
            return 1


def compare_clauses(a, b) -> int:
    return then_compare(compare_lists(a[0], b[0]), a[1], b[1])


def then_compare(c: int, xs, ys) -> int:
    if c != 0:
        return c
    return compare_lists(xs, ys)


def insert_clause(c, cs):
    if cs is None:
        return (c, None)
    d, ds = cs
    return insert_at(compare_clauses(c, d), c, d, ds, cs)


def insert_at(o: int, c, d, ds, cs):
    if o < 0:
        return (c, cs)
    if o > 0:
        return (d, insert_clause(c, ds))
    return cs


def unicl(fs):
    if fs is None:
        return None
    f, rest = fs
    return add_clause(clause(f, (None, None)), unicl(rest))


def add_clause(c, x):
    if taut(c[0], c[1]):
        return x
    return insert_clause(c, x)


def hash_list(xs, acc: int) -> int:
    while xs is not None:
        x, xs = xs
        acc = (acc * 31 + x + 1) % 1000000007
    return acc


def hash_clauses(cs, acc: int) -> int:
    while cs is not None:
        (pos, neg), cs = cs
        acc = hash_list(neg, hash_list(pos, acc) * 7 + 3)
    return acc


def formula(s: int):
    a = ("sym", s)
    three = ("eqv", a, ("eqv", a, a))
    return ("eqv", three, ("eqv", three, three))


def clausify(f):
    return unicl(split(disin(negin(elim(f))), None))


def run(i: int, acc: int) -> int:
    while i != 0:
        acc = (acc + hash_clauses(clausify(formula(i % 26)), 0)) % 1000000007
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
    sys.setrecursionlimit(100000)
    print(run(n, 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
