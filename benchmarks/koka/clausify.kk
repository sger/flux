// Port of benchmarks/flux/clausify.flx: nofib's clausify, a formula to
// clausal form by rewriting it in passes.
import std/os/env

type formula
  Sym(s : int)
  Not(p : formula)
  Dis(p : formula, q : formula)
  Con(p : formula, q : formula)
  Imp(p : formula, q : formula)
  Eqv(p : formula, q : formula)

// The symbols on the left of <= and on its right, each sorted.
type clause
  Clause(pos : list<int>, neg : list<int>)

fun elim(f : formula) : div formula
  match f
    Sym(s) -> Sym(s)
    Not(p) -> Not(elim(p))
    Dis(p, q) -> Dis(elim(p), elim(q))
    Con(p, q) -> Con(elim(p), elim(q))
    Imp(p, q) -> Dis(Not(elim(p)), elim(q))
    Eqv(p, q) -> Con(elim(Imp(p, q)), elim(Imp(q, p)))

fun negin(f : formula) : div formula
  match f
    Not(Dis(p, q)) -> Con(negin(Not(p)), negin(Not(q)))
    Not(Con(p, q)) -> Dis(negin(Not(p)), negin(Not(q)))
    Not(Not(p)) -> negin(p)
    Dis(p, q) -> Dis(negin(p), negin(q))
    Con(p, q) -> Con(negin(p), negin(q))
    _ -> f

fun conjunct(f : formula) : bool
  match f
    Con(_, _) -> True
    _ -> False

fun disin(f : formula) : div formula
  match f
    Dis(p, Con(q, r)) -> Con(disin(Dis(p, q)), disin(Dis(p, r)))
    Dis(Con(p, q), r) -> Con(disin(Dis(p, r)), disin(Dis(q, r)))
    Dis(p, q) -> disin-parts(disin(p), disin(q))
    Con(p, q) -> Con(disin(p), disin(q))
    _ -> f

fun disin-parts(dp : formula, dq : formula) : div formula
  if conjunct(dp) || conjunct(dq) then disin(Dis(dp, dq)) else Dis(dp, dq)

fun split(f : formula, acc : list<formula>) : list<formula>
  match f
    Con(p, q) -> split(p, split(q, acc))
    _ -> Cons(f, acc)

fun insert(x : int, xs : list<int>) : list<int>
  match xs
    Nil -> [x]
    Cons(y, ys) -> if x < y then Cons(x, xs) elif x > y then Cons(y, insert(x, ys)) else xs

fun clause(f : formula, c : clause) : clause
  match f
    Dis(p, q) -> clause(p, clause(q, c))
    Sym(s) -> match c
      Clause(pos, neg) -> Clause(insert(s, pos), neg)
    Not(Sym(s)) -> match c
      Clause(pos, neg) -> Clause(pos, insert(s, neg))
    _ -> c

fun member(x : int, xs : list<int>) : bool
  match xs
    Nil -> False
    Cons(y, ys) -> x == y || member(x, ys)

fun taut(pos : list<int>, neg : list<int>) : bool
  match pos
    Nil -> False
    Cons(x, xs) -> member(x, neg) || taut(xs, neg)

fun compare-lists(xs : list<int>, ys : list<int>) : int
  match xs
    Nil -> match ys
      Nil -> 0
      _ -> -1
    Cons(x, xt) -> match ys
      Nil -> 1
      Cons(y, yt) -> if x < y then -1 elif x > y then 1 else compare-lists(xt, yt)

fun compare-clauses(a : clause, b : clause) : int
  match a
    Clause(ap, an) -> match b
      Clause(bp, bn) -> then-compare(compare-lists(ap, bp), an, bn)

fun then-compare(c : int, xs : list<int>, ys : list<int>) : int
  if c != 0 then c else compare-lists(xs, ys)

fun insert-clause(c : clause, cs : list<clause>) : div list<clause>
  match cs
    Nil -> [c]
    Cons(d, ds) -> insert-at(compare-clauses(c, d), c, d, ds, cs)

fun insert-at(o : int, c : clause, d : clause, ds : list<clause>, cs : list<clause>) : div list<clause>
  if o < 0 then Cons(c, cs) elif o > 0 then Cons(d, insert-clause(c, ds)) else cs

fun unicl(fs : list<formula>) : div list<clause>
  match fs
    Nil -> Nil
    Cons(f, rest) -> add-clause(clause(f, Clause([], [])), unicl(rest))

fun add-clause(c : clause, x : list<clause>) : div list<clause>
  match c
    Clause(pos, neg) -> if taut(pos, neg) then x else insert-clause(c, x)

fun hash-list(xs : list<int>, acc : int) : int
  match xs
    Nil -> acc
    Cons(x, xt) -> hash-list(xt, (acc * 31 + x + 1) % 1000000007)

fun hash-clauses(cs : list<clause>, acc : int) : int
  match cs
    Nil -> acc
    Cons(Clause(pos, neg), rest) -> hash-clauses(rest, hash-list(neg, hash-list(pos, acc) * 7 + 3))

fun formula(s : int) : formula
  val a = Sym(s)
  val three = Eqv(a, Eqv(a, a))
  Eqv(three, Eqv(three, three))

fun clausify(f : formula) : div list<clause>
  unicl(split(disin(negin(elim(f))), []))

fun run(i : int, acc : int) : div int
  if i == 0 then acc
  else run(i - 1, (acc + hash-clauses(clausify(formula(i % 26)), 0)) % 1000000007)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10), 0))
