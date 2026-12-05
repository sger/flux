// Port of benchmarks/flux/rec_fib.flx, OCaml sandmark's rec_eff_fib:
// doubly recursive Fibonacci, with a handler installed around each
// recursive call, which nothing performs to.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : int

fun fib(n : int) : div int
  if n < 2 then n
  else
    val a = with handler { ctl never() 0 } in fib(n - 1)
    val b = with handler { ctl never() 0 } in fib(n - 2)
    a + b

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(fib(size(40)))
