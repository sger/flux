// Port of benchmarks/flux/rec_sudan.flx, OCaml sandmark's rec_eff_sudan:
// Sudan's function S(2, 2, 2), computed n times, with a handler installed
// around its inner recursive call, which nothing performs to.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : int

fun sudan(n : int, x : int, y : int) : div int
  if n == 0 then x + y
  elif y == 0 then x
  else
    val inner = with handler { ctl never() 0 } in sudan(n, x, y - 1)
    sudan(n - 1, inner, inner + y)

fun repeat(k : int, last : int) : div int
  if k == 0 then last else repeat(k - 1, sudan(2, 2, 2))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(repeat(size(10000000), 0))
