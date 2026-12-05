// Port of benchmarks/flux/tree_explore.flx, after effect-handlers-bench's
// Koka program: every path down a tree whose subtrees are shared is
// explored by a choose resumed twice, with the state in a local variable
// outside the resumed continuation.
import std/os/env

type tree
  Leaf
  Node(l : tree, v : int, r : tree)

effect choose
  ctl choose() : bool

effect st
  fun get() : int
  fun set(x : int) : ()

fun make(n : int) : div tree
  if n == 0 then Leaf
  else
    val t = make(n - 1)
    Node(t, n, t)

fun operator(x : int, y : int) : int
  val d = x - 503 * y + 37
  val a = if d < 0 then 0 - d else d
  a % 1009

fun explore(t : tree) : <choose,st,div> int
  match t
    Leaf -> get()
    Node(l, v, r) ->
      val next = if choose() then l else r
      set(operator(get(), v))
      operator(v, explore(next))

fun paths(t : tree) : <st,div> list<int>
  with handler
    return(x) [x]
    ctl choose() resume(True) ++ resume(False)
  explore(t)

fun biggest(xs : list<int>, m : int) : int
  match xs
    Nil -> m
    Cons(h, t) -> biggest(t, if h > m then h else m)

fun turn(i : int, t : tree) : <st,div> int
  if i == 0 then get()
  else
    set(biggest(paths(t), 0))
    turn(i - 1, t)

fun run(n : int) : div int
  var s := 0
  with handler
    fun get() s
    fun set(x) s := x
  turn(10, make(n))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(16)))
