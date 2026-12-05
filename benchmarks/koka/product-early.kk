// Port of benchmarks/flux/product_early.flx with Koka's effect handlers:
// the product of [1000, 999, ..., 0] leaves early through `done` at the
// first zero, whose clause never resumes.
import std/os/env

effect abort
  ctl done(r : int) : int

fun product(xs : list<int>)
  match xs
    Nil -> 0
    Cons(y, ys) -> if y == 0 then done(0) else y * product(ys)

fun enumerate(i : int) : div list<int>
  if i < 0 then Nil else Cons(i, enumerate(i - 1))

fun run-product(xs : list<int>)
  with handler
    ctl done(r) r
  product(xs)

fun run(xs : list<int>, i : int, a : int) : div int
  if i == 0 then a else run(xs, i - 1, a + run-product(xs))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(100000)
  println(run(enumerate(1000), n, 0))
