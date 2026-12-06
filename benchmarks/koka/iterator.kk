// Port of benchmarks/flux/iterator.flx with Koka's effect handlers: each
// value of the range is emitted, and the handler adds it into a local
// variable, read back after the range.
import std/os/env

effect emit
  fun emit(e : int) : ()

fun range(l : int, u : int)
  if l > u then ()
  else
    emit(l)
    range(l + 1, u)

fun run(n : int)
  var s := 0
  with handler
    fun emit(e) s := s + e
  range(0, n)
  s

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(40000000)))
