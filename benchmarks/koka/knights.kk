// Port of benchmarks/flux/knights.flx: after nofib's knights, a knight's
// tour of an 8 x 8 board by Warnsdorff's rule, with the visited squares in a
// list.
import std/os/env

type move
  Move(dr : int, dc : int)

val moves = [Move(1, 2), Move(2, 1), Move(2, -1), Move(1, -2), Move(-1, -2), Move(-2, -1), Move(-2, 1), Move(-1, 2)]

fun member(x : int, xs : list<int>) : bool
  match xs
    Nil -> False
    Cons(y, ys) -> x == y || member(x, ys)

// Whether the knight can land on (r, c): on the board and not yet visited.
fun free(r : int, c : int, n : int, path : list<int>) : bool
  r >= 0 && r < n && c >= 0 && c < n && !member(r * n + c, path)

fun degree(r : int, c : int, n : int, path : list<int>, ms : list<move>, acc : int) : int
  match ms
    Nil -> acc
    Cons(Move(dr, dc), rest) -> degree(r, c, n, path, rest, if free(r + dr, c + dc, n, path) then acc + 1 else acc)

// The free square with the fewest onward moves, or -1 if there is none.
fun best(r : int, c : int, n : int, path : list<int>, ms : list<move>, sq : int, deg : int) : div int
  match ms
    Nil -> sq
    Cons(Move(dr, dc), rest) ->
      if free(r + dr, c + dc, n, path) then
        pick(r, c, n, path, rest, sq, deg, (r + dr) * n + c + dc, degree(r + dr, c + dc, n, path, moves, 0))
      else best(r, c, n, path, rest, sq, deg)

fun pick(r : int, c : int, n : int, path : list<int>, ms : list<move>, sq : int, deg : int, cand : int, d : int) : div int
  if d < deg then best(r, c, n, path, ms, cand, d) else best(r, c, n, path, ms, sq, deg)

fun tour(sq : int, n : int, path : list<int>) : div list<int>
  val next = best(sq / n, sq % n, n, path, moves, -1, 9)
  if next < 0 then path else tour(next, n, Cons(next, path))

fun hash(path : list<int>, acc : int) : int
  match path
    Nil -> acc
    Cons(sq, rest) -> hash(rest, (acc * 67 + sq + 1) % 1000000007)

fun run(i : int, acc : int) : div int
  if i == 0 then acc
  else
    val start = i % 64
    run(i - 1, (acc + hash(tour(start, 8, [start]), 0)) % 1000000007)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10), 0))
