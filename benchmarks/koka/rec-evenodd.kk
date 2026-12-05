// Port of benchmarks/flux/rec_evenodd.flx, OCaml sandmark's
// rec_eff_evenodd: whether n is even and not odd, by mutual recursion,
// with a handler installed around even's call to odd, which nothing
// performs to. Koka shows a bool as True, so it prints it as Flux does.
import std/os/env

// Never performed: what is measured is installing a handler at each call.
effect never
  ctl never() : bool

fun even(n : int) : div bool
  if n == 0 then True
  else with handler { ctl never() False } in odd(n - 1)

fun odd(n : int) : div bool
  if n == 0 then False else even(n - 1)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(500000000)
  println(if even(n) && !odd(n) then "true" else "false")
