#!/usr/bin/env python3
# Port of benchmarks/flux/lambda.flx: an environment-and-closure interpreter
# multiplying Church numerals. Terms and values are tagged tuples; the
# environment is cons cells (head, tail) ending in None.

from __future__ import annotations

import sys


def nth(env, i: int):
    while env is not None:
        v, env = env
        if i == 0:
            return v
        i -= 1
    return ("num", 0)


def eval_(t, env):
    tag = t[0]
    if tag == "var":
        return nth(env, t[1])
    if tag == "lam":
        return ("clo", t[1], env)
    if tag == "app":
        return apply(eval_(t[1], env), eval_(t[2], env))
    if tag == "lit":
        return ("num", t[1])
    return plus(eval_(t[1], env), eval_(t[2], env))


def apply(f, v):
    if f[0] == "clo":
        return eval_(f[1], (v, f[2]))
    return ("num", -1)


def plus(a, b):
    if a[0] == "num" and b[0] == "num":
        return ("num", a[1] + b[1])
    return ("num", -1)


# f applied n times to x, with f = Var(1) and x = Var(0).
def church_body(n: int):
    if n == 0:
        return ("var", 0)
    return ("app", ("var", 1), church_body(n - 1))


def church(n: int):
    return ("lam", ("lam", church_body(n)))


def product(a: int, b: int):
    mul = ("lam", ("lam", ("lam", ("app", ("var", 2), ("app", ("var", 1), ("var", 0))))))
    succ = ("lam", ("add", ("var", 0), ("lit", 1)))
    return ("app", ("app", ("app", ("app", mul, church(a)), church(b)), succ), ("lit", 0))


def result(v) -> int:
    if v[0] == "num":
        return v[1]
    return -1


def run(i: int, acc: int) -> int:
    while i != 0:
        acc = (acc + result(eval_(product(100 + i % 7, 100), None))) % 1000000007
        i -= 1
    return acc


def main() -> int:
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 10
    sys.setrecursionlimit(100000)
    print(run(n, 0))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
