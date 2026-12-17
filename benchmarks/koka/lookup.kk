// Port of benchmarks/flux/lookup.flx, from Koka's own test/bench
// lookup-borrow: the search borrows the list.
import std/os/env

fun lookup(^xs : list<a>, pred : a -> bool) : maybe<a>
  match xs
    Cons(x, xx) -> if pred(x) then Just(x) else lookup(xx, pred)
    Nil -> Nothing

fun run(i : int, xs : list<int>, found : int) : div int
  if i == 0 then found else
    match xs.lookup(fn(x) x + i == 0)
      Just -> run(i - 1, xs, found + 1)
      Nothing -> run(i - 1, xs, found)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(1000), list(1, 1000000), 0))
