// Port of benchmarks/flux/generator.flx with Koka's effect handlers: a
// tree whose subtrees are shared is walked in order, and each value is
// yielded. The clause keeps resume in a thunk, so the walk becomes a
// stream of continuations that sum pulls to the end.
import std/os/env

type tree
  Leaf
  Node(l : tree, v : int, r : tree)

type gen
  Empty
  Thunk(v : int, next : () -> div gen)

effect yield
  ctl yield(v : int) : ()

fun make(n : int) : div tree
  if n == 0 then Leaf
  else
    val t = make(n - 1)
    Node(t, n, t)

fun iterate(t : tree) : yield ()
  match t
    Leaf -> ()
    Node(l, v, r) ->
      iterate(l)
      yield(v)
      iterate(r)

fun generate(t : tree) : div gen
  with handler
    return(_) Empty
    ctl yield(v) Thunk(v, fn() resume(()))
  iterate(t)

fun sum(a : int, g : gen) : div int
  match g
    Empty -> a
    Thunk(v, f) -> sum(v + a, f())

fun run(n : int) : div int
  sum(0, generate(make(n)))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(25)))
