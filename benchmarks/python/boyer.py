#!/usr/bin/env python3
# Port of benchmarks/flux/boyer.flx: nofib's boyer, rewriting a theorem with
# a table of lemmas until it is a tautology. Terms are ("var", i) or
# ("fun", f, args); lists are cons cells (head, tail) ending in None; a lemma
# is (lhs, rhs) and a binding (v, t). The lemma table is a Python list, as
# Flux's is an Array.

from __future__ import annotations

import sys

FAIL = ("fail",)


def lst(*xs):
    out = None
    for x in reversed(xs):
        out = (x, out)
    return out


def fun(f: int, *args):
    return ("fun", f, lst(*args))


# Variables: a b c d x y z u w are 0 to 8; symbols start at 9, as in the
# Flux program.
va = ("var", 0)
vb = ("var", 1)
vc = ("var", 2)
vd = ("var", 3)
vx = ("var", 4)
vy = ("var", 5)
vz = ("var", 6)
vu = ("var", 7)
vw = ("var", 8)

k_false = fun(20)
k_four = fun(21)
k_nil = fun(33)
k_one = fun(38)
k_true = fun(46)
k_two = fun(47)
k_zero = fun(48)


def add1(a): return fun(9, a)
def and_(a, b): return fun(10, a, b)
def append(a, b): return fun(11, a, b)
def cons(a, b): return fun(12, a, b)
def consp(a): return fun(13, a)
def difference(a, b): return fun(14, a, b)
def divides(a, b): return fun(15, a, b)
def equal(a, b): return fun(16, a, b)
def even_(a): return fun(17, a)
def exp_(a, b): return fun(18, a, b)
def f(a): return fun(19, a)
def gcd_(a, b): return fun(22, a, b)
def greatereqp(a, b): return fun(23, a, b)
def greaterp(a, b): return fun(24, a, b)
def if_(a, b, c): return fun(25, a, b, c)
def iff(a, b): return fun(26, a, b)
def implies(a, b): return fun(27, a, b)
def length_(a): return fun(28, a)
def lesseqp(a, b): return fun(29, a, b)
def lessp(a, b): return fun(30, a, b)
def listp(a): return fun(31, a)
def member(a, b): return fun(32, a, b)
def nilp(a): return fun(34, a)
def nlistp(a): return fun(35, a)
def not_(a): return fun(36, a)
def odd_(a): return fun(37, a)
def or_(a, b): return fun(39, a, b)
def plus(a, b): return fun(40, a, b)
def quotient(a, b): return fun(41, a, b)
def remainder(a, b): return fun(42, a, b)
def reverse_(a): return fun(43, a)
def sub1(a): return fun(44, a)
def times(a, b): return fun(45, a, b)
def zerop(a): return fun(49, a)


def lemmas_of(id: int):
    if id == 10:
        return lst((and_(vx, vy), if_(vx, if_(vy, k_true, k_false), k_false)))
    if id == 11:
        return lst((append(append(vx, vy), vz), append(vx, append(vy, vz))))
    if id == 13:
        return lst((consp(cons(vx, vy)), k_true))
    if id == 14:
        return lst(
            (difference(vx, vx), k_zero),
            (difference(plus(vx, vy), vx), vy),
            (difference(plus(vy, vx), vx), vy),
            (difference(plus(vx, vy), plus(vx, vz)), difference(vy, vz)),
            (difference(plus(vy, plus(vx, vz)), vx), plus(vy, vz)),
            (difference(add1(plus(vy, vz)), vz), add1(vy)),
            (difference(add1(add1(vx)), k_two), vx),
        )
    if id == 15:
        return lst((divides(vx, vy), zerop(remainder(vy, vx))))
    if id == 16:
        return lst(
            (equal(plus(vx, vy), k_zero), and_(zerop(vx), zerop(vy))),
            (equal(plus(vx, vy), plus(vx, vz)), equal(vy, vz)),
            (equal(k_zero, difference(vx, vy)), not_(lessp(vy, vx))),
            (equal(vx, difference(vx, vy)), or_(equal(vx, k_zero), zerop(vy))),
            (equal(times(vx, vy), k_zero), or_(zerop(vx), zerop(vy))),
            (equal(append(vx, vy), append(vx, vz)), equal(vy, vz)),
            (equal(vy, times(vx, vy)), or_(equal(vy, k_zero), equal(vx, k_one))),
            (equal(vx, times(vx, vy)), or_(equal(vx, k_zero), equal(vy, k_one))),
            (equal(times(vx, vy), k_one), and_(equal(vx, k_one), equal(vy, k_one))),
            (
                equal(difference(vx, vy), difference(vz, vy)),
                if_(lessp(vx, vy), not_(lessp(vy, vz)), if_(lessp(vz, vy), not_(lessp(vy, vx)), equal(vx, vz))),
            ),
            (equal(lessp(vx, vy), vz), if_(lessp(vx, vy), equal(k_true, vz), equal(k_false, vz))),
        )
    if id == 17:
        return lst((even_(vx), if_(zerop(vx), k_true, odd_(sub1(vx)))))
    if id == 18:
        return lst(
            (exp_(vx, plus(vy, vz)), times(exp_(vx, vy), exp_(vx, vz))),
            (exp_(vx, times(vy, vz)), exp_(exp_(vx, vy), vz)),
        )
    if id == 21:
        return lst((k_four, add1(add1(k_two))))
    if id == 22:
        return lst(
            (gcd_(vx, vy), gcd_(vy, vx)),
            (gcd_(times(vx, vz), times(vy, vz)), times(vz, gcd_(vx, vy))),
        )
    if id == 23:
        return lst((greatereqp(vx, vy), not_(lessp(vx, vy))))
    if id == 24:
        return lst((greaterp(vx, vy), lessp(vy, vx)))
    if id == 25:
        return lst((if_(if_(vx, vy, vz), vu, vw), if_(vx, if_(vy, vu, vw), if_(vz, vu, vw))))
    if id == 26:
        return lst((iff(vx, vy), and_(implies(vx, vy), implies(vy, vx))))
    if id == 27:
        return lst((implies(vx, vy), if_(vx, if_(vy, k_true, k_false), k_true)))
    if id == 28:
        return lst(
            (length_(reverse_(vx)), length_(vx)),
            (length_(cons(vx, cons(vy, cons(vz, cons(vu, vw))))), plus(k_four, length_(vw))),
        )
    if id == 29:
        return lst((lesseqp(vx, vy), not_(lessp(vy, vx))))
    if id == 30:
        return lst(
            (lessp(remainder(vx, vy), vy), not_(zerop(vy))),
            (lessp(quotient(vx, vy), vx), and_(not_(zerop(vx)), lessp(k_one, vy))),
            (lessp(plus(vx, vy), plus(vx, vz)), lessp(vy, vz)),
            (lessp(times(vx, vz), times(vy, vz)), and_(not_(zerop(vz)), lessp(vx, vy))),
            (lessp(vy, plus(vx, vy)), not_(zerop(vx))),
        )
    if id == 31:
        return lst((listp(vx), or_(nilp(vx), consp(vx))))
    if id == 32:
        return lst(
            (member(vx, append(vy, vz)), or_(member(vx, vy), member(vx, vz))),
            (member(vx, reverse_(vy)), member(vx, vy)),
        )
    if id == 34:
        return lst((nilp(vx), equal(vx, k_nil)))
    if id == 35:
        return lst((nlistp(vx), not_(listp(vx))))
    if id == 36:
        return lst((not_(vx), if_(vx, k_false, k_true)))
    if id == 37:
        return lst((odd_(vx), even_(sub1(vx))))
    if id == 38:
        return lst((k_one, add1(k_zero)))
    if id == 39:
        return lst((or_(vx, vy), if_(vx, k_true, if_(vy, k_true, k_false))))
    if id == 40:
        return lst(
            (plus(plus(vx, vy), vz), plus(vx, plus(vy, vz))),
            (plus(remainder(vx, vy), times(vy, quotient(vx, vy))), vx),
            (plus(vx, add1(vy)), add1(plus(vx, vy))),
        )
    if id == 41:
        return lst(
            (quotient(plus(vx, plus(vx, vy)), k_two), plus(vx, quotient(vy, k_two))),
            (quotient(times(vy, vx), vy), if_(zerop(vy), k_zero, vx)),
        )
    if id == 42:
        return lst(
            (remainder(vx, k_one), k_zero),
            (remainder(vx, vx), k_zero),
            (remainder(times(vx, vy), vx), k_zero),
            (remainder(times(vx, vy), vy), k_zero),
        )
    if id == 43:
        return lst((reverse_(append(vx, vy)), append(reverse_(vy), reverse_(vx))))
    if id == 44:
        return lst((sub1(add1(vx)), vx))
    if id == 45:
        return lst(
            (times(vx, plus(vy, vz)), plus(times(vx, vy), times(vx, vz))),
            (times(times(vx, vy), vz), times(vx, times(vy, vz))),
            (times(vx, difference(vy, vz)), difference(times(vy, vx), times(vz, vx))),
            (times(vx, add1(vy)), plus(vx, times(vx, vy))),
        )
    if id == 47:
        return lst((k_two, add1(k_one)))
    if id == 49:
        return lst((zerop(vx), equal(vx, k_zero)))
    return None


def build_table():
    acc = []
    for id in range(50):
        acc.append(lemmas_of(id))
    return acc


def term_eq(a, b) -> bool:
    if a[0] == "var":
        return b[0] == "var" and a[1] == b[1]
    return b[0] == "fun" and a[1] == b[1] and terms_eq(a[2], b[2])


def terms_eq(xs, ys) -> bool:
    while xs is not None:
        if ys is None:
            return False
        x, xs = xs
        y, ys = ys
        if not term_eq(x, y):
            return False
    return ys is None


def find(v: int, subst):
    while subst is not None:
        (w, t), subst = subst
        if v == w:
            return t
    return None


# Match term1 against the pattern term2, whose variables subst may bind.
def unify1(term1, term2, subst):
    if term2[0] == "var":
        v = term2[1]
        t = find(v, subst)
        if t is not None:
            return ("matched", subst) if term_eq(term1, t) else FAIL
        return ("matched", ((v, term1), subst))
    if term1[0] == "fun" and term1[1] == term2[1]:
        return unify_list(term1[2], term2[2], subst)
    return FAIL


def unify_list(ts1, ts2, subst):
    while ts1 is not None:
        if ts2 is None:
            return FAIL
        t1, ts1 = ts1
        t2, ts2 = ts2
        u = unify1(t1, t2, subst)
        if u is FAIL:
            return FAIL
        subst = u[1]
    if ts2 is None:
        return ("matched", subst)
    return FAIL


def apply_subst(subst, term):
    if term[0] == "var":
        t = find(term[1], subst)
        return term if t is None else t
    return ("fun", term[1], apply_list(subst, term[2]))


def apply_list(subst, ts):
    if ts is None:
        return None
    t, rest = ts
    return (apply_subst(subst, t), apply_list(subst, rest))


def rewrite(term, table):
    if term[0] == "var":
        return term
    fid = term[1]
    lemmas = table[fid] if 0 <= fid < len(table) else None
    return rewrite_with(("fun", fid, rewrite_list(term[2], table)), lemmas, table)


def rewrite_list(ts, table):
    if ts is None:
        return None
    t, rest = ts
    return (rewrite(t, table), rewrite_list(rest, table))


def rewrite_with(term, ls, table):
    while ls is not None:
        (lhs, rhs), ls = ls
        u = unify1(term, lhs, None)
        if u is not FAIL:
            return rewrite(apply_subst(u[1], rhs), table)
    return term


def elem(x, xs) -> bool:
    while xs is not None:
        y, xs = xs
        if term_eq(x, y):
            return True
    return False


def truep(x, l) -> bool:
    if x[0] == "fun" and x[1] == 46:
        return True
    return elem(x, l)


def falsep(x, l) -> bool:
    if x[0] == "fun" and x[1] == 20:
        return True
    return elem(x, l)


def tautologyp(x, true_lst, false_lst) -> bool:
    if truep(x, true_lst):
        return True
    if falsep(x, false_lst):
        return False
    if x[0] == "fun" and x[1] == 25:
        return taut_if(x[2], true_lst, false_lst)
    return False


# An if is a tautology when each branch is, under what its condition says.
def taut_if(args, true_lst, false_lst) -> bool:
    if args is None or args[1] is None or args[1][1] is None:
        return False
    cond, (t, (e, _)) = args
    if truep(cond, true_lst):
        return tautologyp(t, true_lst, false_lst)
    if falsep(cond, false_lst):
        return tautologyp(e, true_lst, false_lst)
    return tautologyp(t, (cond, true_lst), false_lst) and tautologyp(e, true_lst, (cond, false_lst))


def subst0():
    return lst(
        (4, f(plus(plus(va, vb), plus(vc, k_zero)))),
        (5, f(times(times(va, vb), plus(vc, vd)))),
        (6, f(reverse_(append(append(va, vb), k_nil)))),
        (7, equal(plus(va, vb), difference(vx, vy))),
        (8, lessp(remainder(va, vb), member(va, length_(vb)))),
    )


def theorem(xxxx):
    return implies(
        and_(implies(xxxx, vy), and_(implies(vy, vz), and_(implies(vz, vu), implies(vu, vw)))),
        implies(vx, vw),
    )


def test0(xxxx, table) -> bool:
    return tautologyp(rewrite(apply_subst(subst0(), theorem(xxxx)), table), None, None)


def run(i: int, table, acc: int) -> int:
    while i != 0:
        if test0(vx, table):
            acc += 1
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
    sys.setrecursionlimit(100000)
    print(run(n, build_table(), 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
