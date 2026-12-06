// Port of benchmarks/flux/handler_sieve.flx with Koka's effect handlers:
// each prime found installs a handler for prime, whose clause forwards a
// number no smaller prime divides to the handler outside it.
import std/os/env

effect prime
  fun prime(e : int) : bool

fun primes(i : int, n : int, acc : int) : <prime,div> int
  if i >= n then acc
  elif prime(i) then
    with handler
      fun prime(e) if e % i == 0 then False else prime(e)
    primes(i + 1, n, acc + i)
  else primes(i + 1, n, acc)

fun run(n : int) : div int
  with handler
    fun prime(e) True
  primes(2, n, 0)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(60000)))
