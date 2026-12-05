// Port of benchmarks/flux/fibonacci_recursive.flx: doubly recursive
// Fibonacci with no effects.
import std/os/env

fun fibonacci(n : int) : div int
  if n == 0 then 0
  elif n == 1 then 1
  else fibonacci(n - 1) + fibonacci(n - 2)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(fibonacci(size(42)))
