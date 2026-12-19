// Port of benchmarks/flux/spectral_norm.flx: after the Benchmarks Game's
// spectral-norm, ten rounds of the power method on A^T A, printing
// round(norm * 1e9) as a whole number. The indices are converted to floats
// where Flux carries them as Floats beside the Ints; the values are the same.
// The vectors are built with vector-init-total where Flux pushes onto arrays.
import std/os/env
import std/num/float64

fun a(fi : float64, fj : float64) : float64
  1.0 / ((fi + fj) * (fi + fj + 1.0) / 2.0 + fi + 1.0)

fun get(u : vector<float64>, j : int) : float64
  u.at(j).default(0.0)

// sum over j of A(i, j) * u[j]
fun row(u : vector<float64>, fi : float64, j : int, n : int, sum : float64) : div float64
  if j == n then sum else row(u, fi, j + 1, n, sum + a(fi, j.float64) * get(u, j))

// sum over j of A(j, i) * u[j]
fun col(u : vector<float64>, fi : float64, j : int, n : int, sum : float64) : div float64
  if j == n then sum else col(u, fi, j + 1, n, sum + a(j.float64, fi) * get(u, j))

fun times(u : vector<float64>, n : int) : div vector<float64>
  vector-init(n, fn(i) row(u, i.float64, 0, n, 0.0))

fun times-t(u : vector<float64>, n : int) : div vector<float64>
  vector-init(n, fn(i) col(u, i.float64, 0, n, 0.0))

fun times-at-a(u : vector<float64>, n : int) : div vector<float64>
  times-t(times(u, n), n)

fun dot(u : vector<float64>, v : vector<float64>, i : int, n : int, sum : float64) : div float64
  if i == n then sum else dot(u, v, i + 1, n, sum + get(u, i) * get(v, i))

// Ten rounds of v = AtA u, u = AtA v; the norm is sqrt(u.v / v.v).
fun power(u : vector<float64>, round : int, n : int) : div float64
  val v = times-at-a(u, n)
  val u2 = times-at-a(v, n)
  if round == 1 then sqrt(dot(u2, v, 0, n, 0.0) / dot(v, v, 0, n, 0.0))
  else power(u2, round - 1, n)

// Rounds half away from zero, as Flux's round does.
fun round-away(x : float64) : int
  val t = x.truncate
  if abs(x - t) >= 0.5 then (if x < 0.0 then t - 1.0 else t + 1.0).int else t.int

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  val n = size(100)
  println(round-away(power(vector(n, 1.0), 10, n) * 1.0e9))
