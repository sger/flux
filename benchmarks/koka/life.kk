// Port of benchmarks/flux/life.flx: after nofib's life, Conway's Game of
// Life on a 48 x 48 board kept as a list of rows of 0s and 1s.
import std/os/env

fun zeros(n : int) : div list<int>
  if n == 0 then Nil else Cons(0, zeros(n - 1))

// Each cell plus its left and right neighbours.
fun row-sums(row : list<int>, left : int) : list<int>
  match row
    Nil -> Nil
    Cons(c, rest) -> match rest
      Nil -> [left + c]
      Cons(r, _) -> Cons(left + c + r, row-sums(rest, c))

fun add3(a : list<int>, b : list<int>, c : list<int>) : list<int>
  match a
    Cons(x, xs) -> match b
      Cons(y, ys) -> match c
        Cons(z, zs) -> Cons(x + y + z, add3(xs, ys, zs))
        _ -> Nil
      _ -> Nil
    _ -> Nil

// The next row from the 3 x 3 sums, which include the cell itself.
fun rule(sums : list<int>, row : list<int>) : list<int>
  match sums
    Cons(s, ss) -> match row
      Cons(c, cs) -> Cons(if s == 3 || (c == 1 && s == 4) then 1 else 0, rule(ss, cs))
      _ -> Nil
    _ -> Nil

fun step-rows(above : list<int>, rows : list<list<int>>, blank : list<int>) : list<list<int>>
  match rows
    Nil -> Nil
    Cons(row, rest) -> Cons(step-row(above, row, first-or(rest, blank)), step-rows(row, rest, blank))

fun first-or(rows : list<list<int>>, blank : list<int>) : list<int>
  match rows
    Cons(next, _) -> next
    _ -> blank

fun step-row(above : list<int>, row : list<int>, below : list<int>) : list<int>
  rule(add3(row-sums(above, 0), row-sums(row, 0), row-sums(below, 0)), row)

fun generations(board : list<list<int>>, n : int, blank : list<int>) : div list<list<int>>
  if n == 0 then board else generations(step-rows(blank, board, blank), n - 1, blank)

fun count-row(row : list<int>, acc : int) : int
  match row
    Nil -> acc
    Cons(c, cs) -> count-row(cs, acc + c)

fun population(board : list<list<int>>, acc : int) : int
  match board
    Nil -> acc
    Cons(row, rest) -> population(rest, count-row(row, acc))

// A row of width cells with the given columns alive; cols is sorted.
fun make-row(col : int, width : int, cols : list<int>) : div list<int>
  if col == width then Nil
  else match cols
    Cons(c, cs) -> if c == col then Cons(1, make-row(col + 1, width, cs)) else Cons(0, make-row(col + 1, width, cols))
    _ -> Cons(0, make-row(col + 1, width, cols))

// The R-pentomino: .XX / XX. / .X. with its top left at (22, 22).
fun start-row(r : int, width : int) : div list<int>
  if r == 22 then make-row(0, width, [23, 24])
  elif r == 23 then make-row(0, width, [22, 23])
  elif r == 24 then make-row(0, width, [23])
  else zeros(width)

fun start(r : int, size : int) : div list<list<int>>
  if r == size then Nil else Cons(start-row(r, size), start(r + 1, size))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val width = 48
  println(population(generations(start(0, width), size(100), zeros(width)), 0))
