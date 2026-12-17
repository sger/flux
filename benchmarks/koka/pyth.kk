// Port of benchmarks/flux/pyth.flx, from Koka's own test/bench pyth-int, by
// the names its folds have now.
import std/os/env

fun pyth(n : int) : int
  fold(1, n / 3, 0) fn(x, xcount)
    val xx = x * x
    fold(x.inc, n / 2, xcount) fn(y, ycount)
      val yy = y * y
      fold-while(y.inc, n / 2, ycount) fn(z, zcount)
        val zz = z * z
        if xx + yy == zz then Just(zcount + 1)
        elif (xx + yy >= zz) && (x + y + z <= n) then Just(zcount)
        else Nothing

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(pyth(size(4000)))
