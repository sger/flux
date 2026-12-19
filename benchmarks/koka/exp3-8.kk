// Port of benchmarks/flux/exp3_8.flx: nofib's exp3_8, 3^8 in Peano naturals,
// with mul and pow looping on an accumulator.
import std/os/env

type nat
  Z
  S(pred : nat)

fun add(x : nat, y : nat) : nat
  match x
    Z -> y
    S(p) -> S(add(p, y))

// x * y + acc
fun mul(x : nat, y : nat, acc : nat) : nat
  match y
    Z -> acc
    S(p) -> mul(x, p, add(x, acc))

// x ^ y * acc
fun pow(x : nat, y : nat, acc : nat) : nat
  match y
    Z -> acc
    S(p) -> pow(x, p, mul(x, acc, Z))

fun from-int(n : int) : div nat
  if n < 1 then Z else S(from-int(n - 1))

fun to-int(x : nat, acc : int) : int
  match x
    Z -> acc
    S(p) -> to-int(p, acc + 1)

fun run(i : int, acc : int) : div int
  if i == 0 then acc
  else
    val n = pow(from-int(3), from-int(8), from-int(1 + i % 2))
    run(i - 1, (acc + to-int(n, 0)) % 1000000007)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(100), 0))
