#!/usr/bin/env python3
# Port of benchmarks/flux/rbtree_poly.flx. Any comparable key works, as `<`
# is looked up at run time.

from __future__ import annotations

import sys

RED = "red"
BLACK = "black"

# None is Leaf; Node(c, l, k, v, r) is the tuple (c, l, k, v, r).


def is_red(t) -> bool:
    return t is not None and t[0] == RED


def balance_left(left, k, v, r):
    if left is None:
        return None
    _, ll, ky, vy, lr = left
    if is_red(ll):
        _, lx, kx, vx, rx = ll
        return (RED, (BLACK, lx, kx, vx, rx), ky, vy, (BLACK, lr, k, v, r))
    if is_red(lr):
        _, lx, kx, vx, rx = lr
        return (RED, (BLACK, ll, ky, vy, lx), kx, vx, (BLACK, rx, k, v, r))
    return (BLACK, (RED, ll, ky, vy, lr), k, v, r)


def balance_right(left, k, v, r):
    if r is None:
        return None
    _, rl, ky, vy, rr = r
    if is_red(rl):
        _, lx, kx, vx, rx = rl
        return (RED, (BLACK, left, k, v, lx), kx, vx, (BLACK, rx, ky, vy, rr))
    if is_red(rr):
        _, lz, kz, vz, rz = rr
        return (RED, (BLACK, left, k, v, rl), ky, vy, (BLACK, lz, kz, vz, rz))
    return (BLACK, left, k, v, (RED, rl, ky, vy, rr))


def ins(t, key, value):
    if t is None:
        return (RED, None, key, value, None)
    color, left, kx, vx, r = t
    if key < kx:
        if color == BLACK and is_red(left):
            return balance_left(ins(left, key, value), kx, vx, r)
        return (color, ins(left, key, value), kx, vx, r)
    if kx < key:
        if color == BLACK and is_red(r):
            return balance_right(left, kx, vx, ins(r, key, value))
        return (color, left, kx, vx, ins(r, key, value))
    return (color, left, key, value, r)


def insert(t, key, value):
    if is_red(t):
        return (BLACK, *ins(t, key, value)[1:])
    return ins(t, key, value)


def fold(t, acc, f):
    if t is None:
        return acc
    _, left, k, v, r = t
    return fold(r, f(k, v, fold(left, acc, f)), f)


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 4200000
    t = None
    for i in range(n):
        t = insert(t, i, i % 10 == 0)
    print(fold(t, 0, lambda _, v, r: r + 1 if v else r))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
