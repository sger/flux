// Port of benchmarks/flux/lambda.flx: after nofib's lambda, an interpreter
// for a small lambda calculus with environments and closures, multiplying
// Church numerals.
import std/os/env

type term
  Var(i : int)
  Lam(body : term)
  App(f : term, a : term)
  Lit(n : int)
  Add(a : term, b : term)

type value
  Num(n : int)
  Clo(body : term, env : list<value>)

fun nth(env : list<value>, i : int) : value
  match env
    Nil -> Num(0)
    Cons(v, rest) -> if i == 0 then v else nth(rest, i - 1)

fun eval(t : term, env : list<value>) : div value
  match t
    Var(i) -> nth(env, i)
    Lam(body) -> Clo(body, env)
    App(f, a) -> apply(eval(f, env), eval(a, env))
    Lit(n) -> Num(n)
    Add(a, b) -> plus(eval(a, env), eval(b, env))

fun apply(f : value, v : value) : div value
  match f
    Clo(body, env) -> eval(body, Cons(v, env))
    _ -> Num(-1)

fun plus(a : value, b : value) : value
  match a
    Num(x) -> match b
      Num(y) -> Num(x + y)
      _ -> Num(-1)
    _ -> Num(-1)

// f applied n times to x, with f = Var(1) and x = Var(0).
fun church-body(n : int) : div term
  if n == 0 then Var(0) else App(Var(1), church-body(n - 1))

fun church(n : int) : div term
  Lam(Lam(church-body(n)))

// (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0.
fun product(a : int, b : int) : div term
  val mul = Lam(Lam(Lam(App(Var(2), App(Var(1), Var(0))))))
  val succ = Lam(Add(Var(0), Lit(1)))
  App(App(App(App(mul, church(a)), church(b)), succ), Lit(0))

fun result(v : value) : int
  match v
    Num(n) -> n
    _ -> -1

fun run(i : int, acc : int) : div int
  if i == 0 then acc
  else run(i - 1, (acc + result(eval(product(100 + i % 7, 100), []))) % 1000000007)

fun size(fallback : int)
  match get-args()
    Cons(s, _) -> s.parse-int.default(fallback)
    Nil -> fallback

pub fun main()
  println(run(size(10), 0))
