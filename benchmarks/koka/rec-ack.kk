// Port of benchmarks/flux/rec_ack.flx, OCaml sandmark's rec_eff_ack:
// Ackermann's function, with a handler installed around its inner
// recursive call, which nothing performs to.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : int

fun ack(m : int, n : int) : div int
  if m == 0 then n + 1
  elif n == 0 then ack(m - 1, 1)
  else
    val inner = with handler { ctl never() 0 } in ack(m, n - 1)
    ack(m - 1, inner)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(ack(3, size(11)))
