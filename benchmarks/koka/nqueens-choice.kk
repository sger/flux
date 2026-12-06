// Port of benchmarks/flux/nqueens_choice.flx with Koka's effect handlers:
// queens are placed a column at a time, each row picked by a clause that
// resumes once for every row, and a clash fails without resuming.
import std/os/env

effect search
  ctl pick(size : int) : int
  ctl fail() : list<int>

fun safe(queen : int, diag : int, xs : list<int>) : bool
  match xs
    Nil -> True
    Cons(q, qs) ->
      if queen != q && queen != q + diag && queen != q - diag then safe(queen, diag + 1, qs)
      else False

fun place(size : int, column : int) : <search,div> list<int>
  if column == 0 then Nil
  else
    val rest = place(size, column - 1)
    val next = pick(size)
    if safe(next, 1, rest) then Cons(next, rest) else fail()

fun run(n : int) : div int
  with handler
    return(_) 1
    ctl pick(size)
      fun each(i : int, a : int)
        if i == size then a + resume(i) else each(i + 1, a + resume(i))
      each(1, 0)
    ctl fail() 0
  place(n, n)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(12)))
