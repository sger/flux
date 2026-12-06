// Port of benchmarks/flux/resume_nontail.flx with Koka's effect handlers:
// the clause does work after its resume returns.
import std/os/env

effect op
  ctl operator(x : int) : ()

fun combine(x : int, y : int) : int
  abs(x - 503 * y + 37) % 1009

fun loop(i : int, s : int)
  if i == 0 then s
  else
    operator(i)
    loop(i - 1, s)

fun run(n : int, s : int)
  with handler
    ctl operator(x) combine(x, resume(()))
  loop(n, s)

fun repeat(n : int, l : int, s : int) : div int
  if l == 0 then s else repeat(n, l - 1, run(n, s))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(10000)
  println(repeat(n, 1000, 0))
