// Port of benchmarks/flux/boyer.flx: nofib's boyer, the Gabriel benchmark.
// The lemmas are in a vector built once and indexed by the symbol.
import std/os/env

type term
  Var(v : int)
  Fun(f : int, args : list<term>)

type lemma
  Lemma(lhs : term, rhs : term)

type bind
  Bind(v : int, t : term)

type unified
  Fail
  Matched(subst : list<bind>)

// Variables: a b c d x y z u w are 0 to 8. Symbols are numbered as in
// benchmarks/flux/boyer.flx.
val va = Var(0)
val vb = Var(1)
val vc = Var(2)
val vd = Var(3)
val vx = Var(4)
val vy = Var(5)
val vz = Var(6)
val vu = Var(7)
val vw = Var(8)

val k-false = Fun(20, [])
val k-four = Fun(21, [])
val k-nil = Fun(33, [])
val k-one = Fun(38, [])
val k-true = Fun(46, [])
val k-two = Fun(47, [])
val k-zero = Fun(48, [])

fun add1(a : term) : term { Fun(9, [a]) }
fun and'(a : term, b : term) : term { Fun(10, [a, b]) }
fun append'(a : term, b : term) : term { Fun(11, [a, b]) }
fun cons'(a : term, b : term) : term { Fun(12, [a, b]) }
fun consp(a : term) : term { Fun(13, [a]) }
fun difference(a : term, b : term) : term { Fun(14, [a, b]) }
fun divides(a : term, b : term) : term { Fun(15, [a, b]) }
fun equal(a : term, b : term) : term { Fun(16, [a, b]) }
fun even'(a : term) : term { Fun(17, [a]) }
fun exp'(a : term, b : term) : term { Fun(18, [a, b]) }
fun f(a : term) : term { Fun(19, [a]) }
fun gcd'(a : term, b : term) : term { Fun(22, [a, b]) }
fun greatereqp(a : term, b : term) : term { Fun(23, [a, b]) }
fun greaterp(a : term, b : term) : term { Fun(24, [a, b]) }
fun if'(a : term, b : term, c : term) : term { Fun(25, [a, b, c]) }
fun iff(a : term, b : term) : term { Fun(26, [a, b]) }
fun implies(a : term, b : term) : term { Fun(27, [a, b]) }
fun length'(a : term) : term { Fun(28, [a]) }
fun lesseqp(a : term, b : term) : term { Fun(29, [a, b]) }
fun lessp(a : term, b : term) : term { Fun(30, [a, b]) }
fun listp(a : term) : term { Fun(31, [a]) }
fun member'(a : term, b : term) : term { Fun(32, [a, b]) }
fun nilp(a : term) : term { Fun(34, [a]) }
fun nlistp(a : term) : term { Fun(35, [a]) }
fun not'(a : term) : term { Fun(36, [a]) }
fun odd'(a : term) : term { Fun(37, [a]) }
fun or'(a : term, b : term) : term { Fun(39, [a, b]) }
fun plus(a : term, b : term) : term { Fun(40, [a, b]) }
fun quotient(a : term, b : term) : term { Fun(41, [a, b]) }
fun remainder(a : term, b : term) : term { Fun(42, [a, b]) }
fun reverse'(a : term) : term { Fun(43, [a]) }
fun sub1(a : term) : term { Fun(44, [a]) }
fun times(a : term, b : term) : term { Fun(45, [a, b]) }
fun zerop(a : term) : term { Fun(49, [a]) }

fun lemmas-of(id : int) : list<lemma>
  if id == 10 then
    [Lemma(and'(vx, vy), if'(vx, if'(vy, k-true, k-false), k-false))]
  elif id == 11 then
    [Lemma(append'(append'(vx, vy), vz), append'(vx, append'(vy, vz)))]
  elif id == 13 then
    [Lemma(consp(cons'(vx, vy)), k-true)]
  elif id == 14 then
    [
      Lemma(difference(vx, vx), k-zero),
      Lemma(difference(plus(vx, vy), vx), vy),
      Lemma(difference(plus(vy, vx), vx), vy),
      Lemma(difference(plus(vx, vy), plus(vx, vz)), difference(vy, vz)),
      Lemma(difference(plus(vy, plus(vx, vz)), vx), plus(vy, vz)),
      Lemma(difference(add1(plus(vy, vz)), vz), add1(vy)),
      Lemma(difference(add1(add1(vx)), k-two), vx),
    ]
  elif id == 15 then
    [Lemma(divides(vx, vy), zerop(remainder(vy, vx)))]
  elif id == 16 then
    [
      Lemma(equal(plus(vx, vy), k-zero), and'(zerop(vx), zerop(vy))),
      Lemma(equal(plus(vx, vy), plus(vx, vz)), equal(vy, vz)),
      Lemma(equal(k-zero, difference(vx, vy)), not'(lessp(vy, vx))),
      Lemma(equal(vx, difference(vx, vy)), or'(equal(vx, k-zero), zerop(vy))),
      Lemma(equal(times(vx, vy), k-zero), or'(zerop(vx), zerop(vy))),
      Lemma(equal(append'(vx, vy), append'(vx, vz)), equal(vy, vz)),
      Lemma(equal(vy, times(vx, vy)), or'(equal(vy, k-zero), equal(vx, k-one))),
      Lemma(equal(vx, times(vx, vy)), or'(equal(vx, k-zero), equal(vy, k-one))),
      Lemma(equal(times(vx, vy), k-one), and'(equal(vx, k-one), equal(vy, k-one))),
      Lemma(
        equal(difference(vx, vy), difference(vz, vy)),
        if'(lessp(vx, vy), not'(lessp(vy, vz)), if'(lessp(vz, vy), not'(lessp(vy, vx)), equal(vx, vz)))
      ),
      Lemma(equal(lessp(vx, vy), vz), if'(lessp(vx, vy), equal(k-true, vz), equal(k-false, vz))),
    ]
  elif id == 17 then
    [Lemma(even'(vx), if'(zerop(vx), k-true, odd'(sub1(vx))))]
  elif id == 18 then
    [
      Lemma(exp'(vx, plus(vy, vz)), times(exp'(vx, vy), exp'(vx, vz))),
      Lemma(exp'(vx, times(vy, vz)), exp'(exp'(vx, vy), vz)),
    ]
  elif id == 21 then
    [Lemma(k-four, add1(add1(k-two)))]
  elif id == 22 then
    [
      Lemma(gcd'(vx, vy), gcd'(vy, vx)),
      Lemma(gcd'(times(vx, vz), times(vy, vz)), times(vz, gcd'(vx, vy))),
    ]
  elif id == 23 then
    [Lemma(greatereqp(vx, vy), not'(lessp(vx, vy)))]
  elif id == 24 then
    [Lemma(greaterp(vx, vy), lessp(vy, vx))]
  elif id == 25 then
    [Lemma(if'(if'(vx, vy, vz), vu, vw), if'(vx, if'(vy, vu, vw), if'(vz, vu, vw)))]
  elif id == 26 then
    [Lemma(iff(vx, vy), and'(implies(vx, vy), implies(vy, vx)))]
  elif id == 27 then
    [Lemma(implies(vx, vy), if'(vx, if'(vy, k-true, k-false), k-true))]
  elif id == 28 then
    [
      Lemma(length'(reverse'(vx)), length'(vx)),
      Lemma(length'(cons'(vx, cons'(vy, cons'(vz, cons'(vu, vw))))), plus(k-four, length'(vw))),
    ]
  elif id == 29 then
    [Lemma(lesseqp(vx, vy), not'(lessp(vy, vx)))]
  elif id == 30 then
    [
      Lemma(lessp(remainder(vx, vy), vy), not'(zerop(vy))),
      Lemma(lessp(quotient(vx, vy), vx), and'(not'(zerop(vx)), lessp(k-one, vy))),
      Lemma(lessp(plus(vx, vy), plus(vx, vz)), lessp(vy, vz)),
      Lemma(lessp(times(vx, vz), times(vy, vz)), and'(not'(zerop(vz)), lessp(vx, vy))),
      Lemma(lessp(vy, plus(vx, vy)), not'(zerop(vx))),
    ]
  elif id == 31 then
    [Lemma(listp(vx), or'(nilp(vx), consp(vx)))]
  elif id == 32 then
    [
      Lemma(member'(vx, append'(vy, vz)), or'(member'(vx, vy), member'(vx, vz))),
      Lemma(member'(vx, reverse'(vy)), member'(vx, vy)),
    ]
  elif id == 34 then
    [Lemma(nilp(vx), equal(vx, k-nil))]
  elif id == 35 then
    [Lemma(nlistp(vx), not'(listp(vx)))]
  elif id == 36 then
    [Lemma(not'(vx), if'(vx, k-false, k-true))]
  elif id == 37 then
    [Lemma(odd'(vx), even'(sub1(vx)))]
  elif id == 38 then
    [Lemma(k-one, add1(k-zero))]
  elif id == 39 then
    [Lemma(or'(vx, vy), if'(vx, k-true, if'(vy, k-true, k-false)))]
  elif id == 40 then
    [
      Lemma(plus(plus(vx, vy), vz), plus(vx, plus(vy, vz))),
      Lemma(plus(remainder(vx, vy), times(vy, quotient(vx, vy))), vx),
      Lemma(plus(vx, add1(vy)), add1(plus(vx, vy))),
    ]
  elif id == 41 then
    [
      Lemma(quotient(plus(vx, plus(vx, vy)), k-two), plus(vx, quotient(vy, k-two))),
      Lemma(quotient(times(vy, vx), vy), if'(zerop(vy), k-zero, vx)),
    ]
  elif id == 42 then
    [
      Lemma(remainder(vx, k-one), k-zero),
      Lemma(remainder(vx, vx), k-zero),
      Lemma(remainder(times(vx, vy), vx), k-zero),
      Lemma(remainder(times(vx, vy), vy), k-zero),
    ]
  elif id == 43 then
    [Lemma(reverse'(append'(vx, vy)), append'(reverse'(vy), reverse'(vx)))]
  elif id == 44 then
    [Lemma(sub1(add1(vx)), vx)]
  elif id == 45 then
    [
      Lemma(times(vx, plus(vy, vz)), plus(times(vx, vy), times(vx, vz))),
      Lemma(times(times(vx, vy), vz), times(vx, times(vy, vz))),
      Lemma(times(vx, difference(vy, vz)), difference(times(vy, vx), times(vz, vx))),
      Lemma(times(vx, add1(vy)), plus(vx, times(vx, vy))),
    ]
  elif id == 47 then
    [Lemma(k-two, add1(k-one))]
  elif id == 49 then
    [Lemma(zerop(vx), equal(vx, k-zero))]
  else
    []

fun build-table() : vector<list<lemma>>
  vector-init(50, lemmas-of)

fun term-eq(a : term, b : term) : div bool
  match a
    Var(i) -> match b
      Var(j) -> i == j
      _ -> False
    Fun(f1, as1) -> match b
      Fun(f2, as2) -> f1 == f2 && terms-eq(as1, as2)
      _ -> False

fun terms-eq(xs : list<term>, ys : list<term>) : div bool
  match xs
    Nil -> match ys
      Nil -> True
      _ -> False
    Cons(x, xt) -> match ys
      Cons(y, yt) -> term-eq(x, y) && terms-eq(xt, yt)
      _ -> False

fun find(v : int, subst : list<bind>) : maybe<term>
  match subst
    Nil -> Nothing
    Cons(Bind(w, t), rest) -> if v == w then Just(t) else find(v, rest)

// Match term1 against the pattern term2, whose variables subst may bind.
fun unify1(term1 : term, term2 : term, subst : list<bind>) : div unified
  match term2
    Var(v) -> match find(v, subst)
      Just(t) -> if term-eq(term1, t) then Matched(subst) else Fail
      Nothing -> Matched(Cons(Bind(v, term1), subst))
    Fun(f2, as2) -> match term1
      Fun(f1, as1) -> if f1 == f2 then unify-list(as1, as2, subst) else Fail
      _ -> Fail

fun unify-list(ts1 : list<term>, ts2 : list<term>, subst : list<bind>) : div unified
  match ts1
    Nil -> match ts2
      Nil -> Matched(subst)
      _ -> Fail
    Cons(t1, rest1) -> match ts2
      Cons(t2, rest2) -> match unify1(t1, t2, subst)
        Matched(s) -> unify-list(rest1, rest2, s)
        Fail -> Fail
      _ -> Fail

fun apply-subst(subst : list<bind>, term : term) : div term
  match term
    Var(v) -> match find(v, subst)
      Just(t) -> t
      Nothing -> term
    Fun(f, args) -> Fun(f, apply-list(subst, args))

fun apply-list(subst : list<bind>, ts : list<term>) : div list<term>
  match ts
    Nil -> Nil
    Cons(t, rest) -> Cons(apply-subst(subst, t), apply-list(subst, rest))

fun rewrite(term : term, table : vector<list<lemma>>) : div term
  match term
    Var(_) -> term
    Fun(f, args) -> rewrite-with(Fun(f, rewrite-list(args, table)), table.at(f).default([]), table)

fun rewrite-list(ts : list<term>, table : vector<list<lemma>>) : div list<term>
  match ts
    Nil -> Nil
    Cons(t, rest) -> Cons(rewrite(t, table), rewrite-list(rest, table))

fun rewrite-with(term : term, ls : list<lemma>, table : vector<list<lemma>>) : div term
  match ls
    Nil -> term
    Cons(Lemma(lhs, rhs), rest) -> match unify1(term, lhs, [])
      Matched(s) -> rewrite(apply-subst(s, rhs), table)
      Fail -> rewrite-with(term, rest, table)

fun elem(x : term, xs : list<term>) : div bool
  match xs
    Nil -> False
    Cons(y, ys) -> term-eq(x, y) || elem(x, ys)

fun truep(x : term, l : list<term>) : div bool
  match x
    Fun(46, _) -> True
    _ -> elem(x, l)

fun falsep(x : term, l : list<term>) : div bool
  match x
    Fun(20, _) -> True
    _ -> elem(x, l)

fun tautologyp(x : term, true-lst : list<term>, false-lst : list<term>) : div bool
  if truep(x, true-lst) then True
  elif falsep(x, false-lst) then False
  else match x
    Fun(25, args) -> taut-if(args, true-lst, false-lst)
    _ -> False

// An if is a tautology when each branch is, under what its condition says.
fun taut-if(args : list<term>, true-lst : list<term>, false-lst : list<term>) : div bool
  match args
    Cons(cond, Cons(t, Cons(e, _))) ->
      if truep(cond, true-lst) then tautologyp(t, true-lst, false-lst)
      elif falsep(cond, false-lst) then tautologyp(e, true-lst, false-lst)
      else tautologyp(t, Cons(cond, true-lst), false-lst) && tautologyp(e, true-lst, Cons(cond, false-lst))
    _ -> False

fun subst0() : list<bind>
  [
    Bind(4, f(plus(plus(va, vb), plus(vc, k-zero)))),
    Bind(5, f(times(times(va, vb), plus(vc, vd)))),
    Bind(6, f(reverse'(append'(append'(va, vb), k-nil)))),
    Bind(7, equal(plus(va, vb), difference(vx, vy))),
    Bind(8, lessp(remainder(va, vb), member'(va, length'(vb)))),
  ]

fun theorem(xxxx : term) : term
  implies(and'(implies(xxxx, vy), and'(implies(vy, vz), and'(implies(vz, vu), implies(vu, vw)))), implies(vx, vw))

fun test0(xxxx : term, table : vector<list<lemma>>) : div bool
  tautologyp(rewrite(apply-subst(subst0(), theorem(xxxx)), table), [], [])

fun run(i : int, table : vector<list<lemma>>, acc : int) : div int
  if i == 0 then acc else run(i - 1, table, if test0(vx, table) then acc + 1 else acc)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10), build-table(), 0))
