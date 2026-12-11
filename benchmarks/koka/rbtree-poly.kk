// Port of benchmarks/flux/rbtree_poly.flx, from Koka's own test/bench
// rbtree-poly. Its keys are ints; here the comparison is an implicit
// parameter, Koka's counterpart of a class's dictionary.
import std/os/env

type color
  Red
  Black

type tree<k,v>
  Node(color : color, left : tree<k,v>, key : k, value : v, right : tree<k,v>)
  Leaf

fun tree/is-red(t : tree<k,v>) : bool
  match t
    Node(Red) -> True
    _         -> False

fun balance-left(l : tree<k,v>, k : k, v : v, r : tree<k,v>) : tree<k,v>
  match l
    Node(_, Node(Red, lx, kx, vx, rx), ky, vy, ry)
      -> Node(Red, Node(Black, lx, kx, vx, rx), ky, vy, Node(Black, ry, k, v, r))
    Node(_, ly, ky, vy, Node(Red, lx, kx, vx, rx))
      -> Node(Red, Node(Black, ly, ky, vy, lx), kx, vx, Node(Black, rx, k, v, r))
    Node(_, lx, kx, vx, rx)
      -> Node(Black, Node(Red, lx, kx, vx, rx), k, v, r)
    Leaf -> Leaf

fun balance-right(l : tree<k,v>, k : k, v : v, r : tree<k,v>) : tree<k,v>
  match r
    Node(_, Node(Red, lx, kx, vx, rx), ky, vy, ry)
      -> Node(Red, Node(Black, l, k, v, lx), kx, vx, Node(Black, rx, ky, vy, ry))
    Node(_, lx, kx, vx, Node(Red, ly, ky, vy, ry))
      -> Node(Red, Node(Black, l, k, v, lx), kx, vx, Node(Black, ly, ky, vy, ry))
    Node(_, lx, kx, vx, rx)
      -> Node(Black, l, k, v, Node(Red, lx, kx, vx, rx))
    Leaf -> Leaf

fun ins(t : tree<k,v>, key : k, value : v, ?(<) : (k,k) -> bool) : div tree<k,v>
  match t
    Node(Red, l, kx, vx, r)
      -> if key < kx then Node(Red, ins(l, key, value), kx, vx, r)
         elif kx < key then Node(Red, l, kx, vx, ins(r, key, value))
         else Node(Red, l, key, value, r)
    Node(Black, l, kx, vx, r)
      -> if key < kx then
           if l.is-red then balance-left(ins(l, key, value), kx, vx, r)
           else Node(Black, ins(l, key, value), kx, vx, r)
         elif kx < key then
           if r.is-red then balance-right(l, kx, vx, ins(r, key, value))
           else Node(Black, l, kx, vx, ins(r, key, value))
         else Node(Black, l, key, value, r)
    Leaf -> Node(Red, Leaf, key, value, Leaf)

fun set-black(t : tree<k,v>) : tree<k,v>
  match t
    Node(_, l, k, v, r) -> Node(Black, l, k, v, r)
    _ -> t

fun insert(t : tree<k,v>, key : k, value : v, ?(<) : (k,k) -> bool) : div tree<k,v>
  if t.is-red then ins(t, key, value).set-black else ins(t, key, value)

fun tree/fold(t : tree<k,v>, acc : a, f : (k, v, a) -> a) : a
  match t
    Node(_, l, k, v, r) -> fold(r, f(k, v, fold(l, acc, f)), f)
    Leaf                -> acc

fun make-tree(i : int, n : int, t : tree<int,bool>) : div tree<int,bool>
  if i == n then t else make-tree(i + 1, n, insert(t, i, i % 10 == 0))

fun tree/count(t : tree<int,bool>) : int
  t.fold(0) fn(_, v, r)
    if v then r + 1 else r

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(make-tree(0, size(4200000), Leaf).count)
