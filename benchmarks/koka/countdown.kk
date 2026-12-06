// Port of benchmarks/flux/countdown.flx with Koka's effect handlers: the
// handler keeps the counter in a local variable, and both operations are
// tail-resumptive.
import std/os/env

effect state
  fun get() : int
  fun set(i : int) : ()

fun countdown()
  val i = get()
  if i == 0 then i
  else
    set(i - 1)
    countdown()

fun run(n : int)
  var s := n
  with handler
    fun get() s
    fun set(i) s := i
  countdown()

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(200000000)))
