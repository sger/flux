// Port of benchmarks/flux/mandelbrot.flx: after the Benchmarks Game's
// mandelbrot, the set on an n x n grid, 50 iterations a point, packed eight
// pixels to a byte, printing a hash of the bytes. The coordinates are
// converted to floats where Flux carries them as Floats beside the Ints; the
// values are the same.
import std/os/env
import std/num/float64

// 1 if the point stays bounded for 50 iterations, else 0.
fun point(cr : float64, ci : float64, zr : float64, zi : float64, tr : float64, ti : float64, k : int) : div int
  if tr + ti > 4.0 then 0
  elif k == 0 then 1
  else
    val zi2 = 2.0 * zr * zi + ci
    val zr2 = tr - ti + cr
    point(cr, ci, zr2, zi2, zr2 * zr2, zi2 * zi2, k - 1)

val hash-mod = 1000000007

fun pow2(k : int) : div int
  if k == 0 then 1 else 2 * pow2(k - 1)

// Walks a row, shifting each pixel into `byte`; every eighth pixel, and the
// last of the row, adds the byte to the hash.
fun row(x : int, fn' : float64, n : int, ci : float64, byte : int, bits : int, h : int) : div int
  if x == n then
    if bits == 0 then h else (h * 31 + byte * pow2(8 - bits)) % hash-mod
  else
    val cr = 2.0 * x.float64 / fn' - 1.5
    val b = byte * 2 + point(cr, ci, 0.0, 0.0, 0.0, 0.0, 50)
    if bits == 7 then row(x + 1, fn', n, ci, 0, 0, (h * 31 + b) % hash-mod)
    else row(x + 1, fn', n, ci, b, bits + 1, h)

fun rows(y : int, fn' : float64, n : int, h : int) : div int
  if y == n then h
  else
    val ci = 2.0 * y.float64 / fn' - 1.0
    rows(y + 1, fn', n, row(0, fn', n, ci, 0, 0, h))

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(200)
  println(rows(0, n.float64, n, 0))
