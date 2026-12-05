// Port of benchmarks/flux/counter.flx, after Koka's own counter
// (test/bench/koka/counter.kk): the handler keeps the value in a local
// variable, and the loop counts its own steps beside it.
import std/os/env

effect state
  fun get() : int
  fun set(i : int) : ()

fun counter(c : int)
  val i = get()
  if i == 0 then c
  else
    set(i - 1)
    counter(c + 1)

fun run(n : int)
  var s := n
  with handler
    fun get() s
    fun set(i) s := i
  counter(0)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(100100100)))
