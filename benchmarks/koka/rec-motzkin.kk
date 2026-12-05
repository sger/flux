// Port of benchmarks/flux/rec_motzkin.flx, OCaml sandmark's
// rec_eff_motzkin: the nth Motzkin number by its recurrence, with a
// handler installed around each call to motz and around the sum, which
// nothing performs to.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : int

fun sum(f : int -> div int, i : int, stop : int, acc : int) : div int
  if i > stop then acc else sum(f, i + 1, stop, acc + f(i))

fun motz(n : int) : div int
  if n <= 1 then 1
  else
    val limit = n - 2
    val product = fn(i : int)
      val a = with handler { ctl never() 0 } in motz(i)
      val b = with handler { ctl never() 0 } in motz(limit - i)
      a * b
    val first = with handler { ctl never() 0 } in motz(n - 1)
    val rest = with handler { ctl never() 0 } in sum(product, 0, limit, 0)
    first + rest

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(motz(size(21)))
