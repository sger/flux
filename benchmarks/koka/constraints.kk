// Port of benchmarks/flux/constraints.flx: nofib's constraints, five n-queens
// solvers (bt, bm, bjbt, bjbt', fc) made strict, each the search its lazy
// passes force.
import std/os/env

// Variable := value. A state lists the assignments, the latest first.
type asg
  Asg(v : int, x : int)

type conflict
  Unknown
  Known(cs : list<int>)

type res
  Res(cs : list<int>, count : int)

fun abs'(x : int) : int
  if x < 0 then 0 - x else x

// Whether two queens don't attack each other.
fun rel(i : int, m : int, j : int, k : int) : bool
  m != k && abs'(i - j) != abs'(m - k)

fun max-level(s : list<asg>) : int
  match s
    Cons(Asg(v, _), _) -> v
    _ -> 0

fun reverse'(xs : list<asg>, acc : list<asg>) : list<asg>
  match xs
    Nil -> acc
    Cons(x, rest) -> reverse'(rest, Cons(x, acc))

fun elem(x : int, xs : list<int>) : bool
  match xs
    Nil -> False
    Cons(y, ys) -> x == y || elem(x, ys)

fun append'(xs : list<int>, ys : list<int>) : list<int>
  match xs
    Nil -> ys
    Cons(x, rest) -> Cons(x, append'(rest, ys))

// ys without the elements of xs.
fun without(ys : list<int>, xs : list<int>) : list<int>
  match ys
    Nil -> Nil
    Cons(y, rest) -> if elem(y, xs) then without(rest, xs) else Cons(y, without(rest, xs))

// Haskell's union, for lists without repeats.
fun union(xs : list<int>, ys : list<int>) : list<int>
  append'(xs, without(ys, xs))

fun is-conflict(c : conflict) : bool
  match c
    Known(Cons(_, _)) -> True
    _ -> False

fun is-solution(c : conflict) : bool
  match c
    Known(Nil) -> True
    _ -> False

fun check-complete(s : list<asg>, n : int) : conflict
  if max-level(s) == n then Known([]) else Unknown

// The first earlier assignment, oldest first, that a conflicts with.
fun first-conflict(i : int, m : int, earlier : list<asg>) : list<int>
  match earlier
    Nil -> Nil
    Cons(Asg(j, k), rest) -> if rel(i, m, j, k) then first-conflict(i, m, rest) else [i, j]

fun bt-label(s : list<asg>, n : int) : conflict
  match s
    Nil -> Unknown
    Cons(Asg(i, m), rest) -> match first-conflict(i, m, reverse'(rest, []))
      Nil -> check-complete(s, n)
      c -> Known(c)

// Backtracking: the solutions below s, whose label is lab.
fun bt(s : list<asg>, n : int, lab : conflict) : div int
  if max-level(s) == n then (if is-solution(lab) then 1 else 0) else bt-kids(s, n, 1, 0)

fun bt-kids(s : list<asg>, n : int, j : int, acc : int) : div int
  if j > n then acc else bt-kids(s, n, j + 1, acc + bt-child(Cons(Asg(max-level(s) + 1, j), s), n))

fun bt-child(c : list<asg>, n : int) : div int
  val lab = bt-label(c, n)
  if is-conflict(lab) then 0 else bt(c, n, lab)

// The table of conflicts: a row per variable, from a node's own, and in a
// row an entry per value.
fun unknowns(k : int) : div list<conflict>
  if k == 0 then Nil else Cons(Unknown, unknowns(k - 1))

fun empty-rows(k : int, n : int) : div list<list<conflict>>
  if k == 0 then Nil else Cons(unknowns(n), empty-rows(k - 1, n))

fun empty-table(n : int) : div list<list<conflict>>
  Cons(Nil, empty-rows(n, n))

fun mark(c : conflict, v : int, x : int, vr : int, value : int) : conflict
  match c
    Unknown -> if rel(v, x, vr, value) then Unknown else Known([v, vr])
    _ -> c

fun fill-row(v : int, x : int, row : list<conflict>, vr : int, value : int) : list<conflict>
  match row
    Nil -> Nil
    Cons(c, rest) -> Cons(mark(c, v, x, vr, value), fill-row(v, x, rest, vr, value + 1))

fun fill-rows(v : int, x : int, rows : list<list<conflict>>, vr : int) : list<list<conflict>>
  match rows
    Nil -> Nil
    Cons(row, rest) -> Cons(fill-row(v, x, row, vr, 1), fill-rows(v, x, rest, vr + 1))

// The table for s's children: the rows after s's own, marked with what s's
// latest assignment rules out.
fun fill(s : list<asg>, rows : list<list<conflict>>) : list<list<conflict>>
  match s
    Nil -> rows
    Cons(Asg(v, x), _) -> fill-rows(v, x, rows, v + 1)

fun tail'(rows : list<list<conflict>>) : list<list<conflict>>
  match rows
    Cons(_, rest) -> rest
    _ -> Nil

fun nth(row : list<conflict>, i : int) : conflict
  match row
    Nil -> Unknown
    Cons(c, rest) -> if i == 0 then c else nth(rest, i - 1)

// bm's label: the table's entry for s's latest assignment, or whether s is
// complete.
fun cached(s : list<asg>, tbl : list<list<conflict>>, n : int) : conflict
  match s
    Nil -> Unknown
    Cons(Asg(_, x), _) -> match tbl
      Cons(row, _) -> match nth(row, x - 1)
        Unknown -> check-complete(s, n)
        c -> c
      _ -> check-complete(s, n)

fun all-conflicts(row : list<conflict>) : bool
  match row
    Nil -> True
    Cons(c, rest) -> is-conflict(c) && all-conflicts(rest)

fun collect(row : list<conflict>) : list<int>
  match row
    Cons(Known(cs), rest) -> union(cs, collect(rest))
    _ -> Nil

// fc's label: a conflict made of the first row of the table whose every
// value is ruled out, or else bm's.
fun wiped(tbl : list<list<conflict>>, c : conflict) : conflict
  match tbl
    Nil -> c
    Cons(row, rest) -> if all-conflicts(row) then Known(collect(row)) else wiped(rest, c)

fun tab-label(s : list<asg>, tbl : list<list<conflict>>, n : int, fc : bool) : conflict
  if fc then wiped(tbl, cached(s, tbl, n)) else cached(s, tbl, n)

// Backmarking, or with fc forward checking: the solutions below s.
fun tab(s : list<asg>, tbl : list<list<conflict>>, n : int, fc : bool, lab : conflict) : div int
  if max-level(s) == n then (if is-solution(lab) then 1 else 0)
  else tab-kids(s, fill(s, tail'(tbl)), n, fc, 1, 0)

fun tab-kids(s : list<asg>, ctbl : list<list<conflict>>, n : int, fc : bool, j : int, acc : int) : div int
  if j > n then acc
  else tab-kids(s, ctbl, n, fc, j + 1, acc + tab-child(Cons(Asg(max-level(s) + 1, j), s), ctbl, n, fc))

fun tab-child(c : list<asg>, ctbl : list<list<conflict>>, n : int, fc : bool) : div int
  val lab = tab-label(c, ctbl, n, fc)
  if is-conflict(lab) then 0 else tab(c, ctbl, n, fc, lab)

// Backjumping: s's label after bj, and if the label is no conflict, the
// solutions below s.
fun bj(s : list<asg>, n : int) : div res
  match bt-label(s, n)
    Known(cs) -> Res(cs, if max-level(s) == n && cs.is-nil then 1 else 0)
    Unknown -> combine(s, n, 1, [])

// nofib's combine over s's children: the first child whose conflict set
// leaves its own variable out gives s its label; else the union of them all.
fun combine(s : list<asg>, n : int, j : int, acc : list<int>) : div res
  if j > n then Res(acc, 0)
  else combine-with(s, n, j, acc, bj(Cons(Asg(max-level(s) + 1, j), s), n))

fun combine-with(s : list<asg>, n : int, j : int, acc : list<int>, r : res) : div res
  match r
    Res(cs, count) ->
      if elem(max-level(s) + 1, cs) then combine(s, n, j + 1, union(cs, acc))
      elif cs.is-nil then Res([], count + bj-rest(s, n, j + 1, 0))
      else Res(cs, 0)

// The solutions below s's children from the j-th on, which the search
// reaches once s is kept.
fun bj-rest(s : list<asg>, n : int, j : int, acc : int) : div int
  if j > n then acc else bj-rest(s, n, j + 1, acc + kept(bj(Cons(Asg(max-level(s) + 1, j), s), n)))

fun kept(r : res) : int
  match r
    Res(cs, count) -> if cs.is-nil then count else 0

// The root is never pruned, so the search reaches all its children whatever
// its label. bj' keeps no children under a conflict, the root's included.
fun bj-root(n : int, j : int, prime : bool) : div int
  if j > n then 0 else bj-root-with(n, j, prime, bj([Asg(1, j)], n))

fun bj-root-with(n : int, j : int, prime : bool, r : res) : div int
  match r
    Res(cs, count) ->
      if elem(1, cs) then bj-root(n, j + 1, prime)
      elif cs.is-nil then count + bj-rest([], n, j + 1, 0)
      elif prime then 0
      else bj-rest([], n, j + 1, 0)

fun solve-all(n : int) : div int
  val t = empty-table(n)
  bt([], n, Unknown) + tab([], t, n, False, Unknown) + bj-root(n, 1, False) + bj-root(n, 1, True)
    + tab([], t, n, True, Known([]))

fun run(i : int, acc : int) : div int
  if i == 0 then acc else run(i - 1, acc + solve-all(6 + i % 3))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10), 0))
