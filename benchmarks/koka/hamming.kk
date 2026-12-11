// Port of benchmarks/flux/hamming.flx.
import std/os/env

fun merge(xs : list<int>, ys : list<int>) : div list<int>
  match xs
    Cons(x, xt) -> match ys
      Cons(y, yt) -> if x <= y then Cons(x, merge(xt, ys)) else Cons(y, merge(xs, yt))
      Nil -> xs
    Nil -> ys

// The elements of xs times p that stay within the limit.
fun scale(xs : list<int>, p : int, limit : int) : list<int>
  match xs
    Cons(x, xt) -> if x <= limit / p then Cons(x * p, scale(xt, p, limit)) else Nil
    Nil -> Nil

// xs, and every product of an element with a power of p.
fun close(xs : list<int>, p : int, limit : int) : div list<int>
  match xs
    Nil -> Nil
    _ -> merge(xs, close(scale(xs, p, limit), p, limit))

fun hamming(limit : int) : div list<int>
  [1].close(2, limit).close(3, limit).close(5, limit)

fun sum-mod(xs : list<int>, acc : int) : int
  match xs
    Cons(x, xt) -> sum-mod(xt, (acc * 31 + x) % 1000000007)
    Nil -> acc

fun run(i : int, acc : int) : div int
  if i == 0 then acc
  else run(i - 1, (acc + hamming(100000000000000000 - i).sum-mod(0)) % 1000000007)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(100), 0))
