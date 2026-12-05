// Port of benchmarks/flux/triples.flx with Koka's effect handlers: the
// strictly decreasing triples i > j > k that sum to n, found by a flip
// resumed twice and a fail that gives 0, summing their hashes.
import std/os/env

effect flip
  ctl flip() : bool

effect fail
  ctl fail() : int

fun choice(n : int) : <flip,fail,div> int
  if n < 1 then fail()
  elif flip() then n
  else choice(n - 1)

fun hashed(n : int, s : int) : <flip,fail,div> int
  val i = choice(n)
  val j = choice(i - 1)
  val k = choice(j - 1)
  if i + j + k == s then (53 * i + 2809 * j + 148877 * k) % 1000000007
  else fail()

fun run(n : int) : div int
  with handler
    ctl flip() (resume(True) + resume(False)) % 1000000007
  with handler
    ctl fail() 0
  hashed(n, n)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10)))
