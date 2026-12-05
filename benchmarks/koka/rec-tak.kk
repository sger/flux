// Port of benchmarks/flux/rec_tak.flx, OCaml sandmark's rec_eff_tak:
// Takeuchi's function on (x, 20, 11), with a handler installed around each
// of its three inner calls, which nothing performs to.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : int

fun tak(x : int, y : int, z : int) : div int
  if y < x then
    val a = with handler { ctl never() 0 } in tak(x - 1, y, z)
    val b = with handler { ctl never() 0 } in tak(y - 1, z, x)
    val c = with handler { ctl never() 0 } in tak(z - 1, x, y)
    tak(a, b, c)
  else z

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(tak(size(40), 20, 11))
