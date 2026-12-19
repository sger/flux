// Port of benchmarks/flux/fannkuch_redux.flx: after the Benchmarks Game's
// fannkuch-redux, the checksum and the most flips over every permutation of
// 0..n-1. The Flux program's recursive helpers are loops here over local
// vector variables, which Koka updates in place while they are unique; the
// flips start from a copy of the permutation, as Flux's do.
import std/os/env

fun get(xs : vector<int>, i : int) : int
  xs.at(i).default(0)

// Flips the prefix whose length is the first element, until that is 0.
fun flips(perm : vector<int>) : <div,exn> int
  var p := perm
  var n := 0
  var k := get(p, 0)
  var i := 0
  var j := 0
  while { k != 0 }
    i := 0
    j := k
    while { i < j }
      val a = get(p, i)
      val b = get(p, j)
      p[i] := b
      p[j] := a
      i := i + 1
      j := j - 1
    n := n + 1
    k := get(p, 0)
  n

fun fannkuch(n : int) : <div,exn> (int, int)
  var perm := vector-init-total(n, fn(i) i)
  var count := vector-init-total(n, fn(i) i)
  var r := n
  var odd := False
  var checksum := 0
  var most := 0
  var going := True
  var found := False
  var i := 0
  while { going }
    // count[i] = i + 1 for i < r - 1: the counters below r start again.
    while { r != 1 }
      count[r - 1] := r
      r := r - 1
    val f = flips(perm)
    checksum := (if odd then checksum - f else checksum + f)
    if f > most then most := f
    // The next permutation, and the r it leaves.
    r := 1
    found := False
    while { going && !found }
      if r == n then going := False
      else
        // Moves perm[0] to position r, shifting perm[1..r] down by one.
        val first = get(perm, 0)
        i := 0
        while { i < r }
          perm[i] := get(perm, i + 1)
          i := i + 1
        perm[r] := first
        val left = get(count, r) - 1
        count[r] := left
        if left > 0 then found := True else r := r + 1
    odd := !odd
  (checksum, most)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val (sum, best) = fannkuch(size(7))
  println(sum)
  println(best)
