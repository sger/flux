// Port of benchmarks/flux/mstate.flx, after Koka's own mstate
// (test/bench/koka/mstate.kk): the handler's clauses give back functions
// of the state, and each resumes inside the function it returns.
import std/os/env

effect st
  ctl get() : int
  ctl set(i : int) : ()

fun counter(c : int) : <st,div> int
  val i = get()
  if i == 0 then c
  else
    set(i - 1)
    counter(c + 1)

// The handler's result is a function of the state.
fun state(action : () -> <st,div> int) : div (int -> div int)
  with handler
    return(x) fn(s : int) x
    ctl get() fn(s : int) resume(s)(s)
    ctl set(i) fn(s : int) resume(())(i)
  action()

fun run(n : int) : div int
  val f = state(fn() counter(0))
  f(n)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10100)))
