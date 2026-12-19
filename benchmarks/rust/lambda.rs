// Port of benchmarks/flux/lambda.flx: an environment interpreter for a small
// lambda calculus, with de Bruijn indices into a linked environment.
use std::env;
use std::rc::Rc;

struct Node<T> {
    head: T,
    tail: List<T>,
}
type List<T> = Option<Rc<Node<T>>>;

fn cons<T>(head: T, tail: List<T>) -> List<T> {
    Some(Rc::new(Node { head, tail }))
}

enum Term {
    Var(i64),
    Lam(Rc<Term>),
    App(Rc<Term>, Rc<Term>),
    Lit(i64),
    Add(Rc<Term>, Rc<Term>),
}

#[derive(Clone)]
enum Value {
    Num(i64),
    Clo(Rc<Term>, List<Value>),
}
use Value::{Clo, Num};

fn nth(mut env: &List<Value>, mut i: i64) -> Value {
    while let Some(n) = env {
        if i == 0 {
            return n.head.clone();
        }
        env = &n.tail;
        i -= 1;
    }
    Num(0)
}

fn eval(t: &Term, env: &List<Value>) -> Value {
    match t {
        Term::Var(i) => nth(env, *i),
        Term::Lam(body) => Clo(body.clone(), env.clone()),
        Term::App(f, a) => apply(eval(f, env), eval(a, env)),
        Term::Lit(n) => Num(*n),
        Term::Add(a, b) => plus(eval(a, env), eval(b, env)),
    }
}

fn apply(f: Value, v: Value) -> Value {
    match f {
        Clo(body, env) => eval(&body, &cons(v, env)),
        _ => Num(-1),
    }
}

fn plus(a: Value, b: Value) -> Value {
    match (a, b) {
        (Num(x), Num(y)) => Num(x + y),
        _ => Num(-1),
    }
}

// f applied n times to x, with f = Var(1) and x = Var(0).
fn church_body(n: i64) -> Term {
    if n == 0 {
        Term::Var(0)
    } else {
        Term::App(Rc::new(Term::Var(1)), Rc::new(church_body(n - 1)))
    }
}

fn church(n: i64) -> Term {
    Term::Lam(Rc::new(Term::Lam(Rc::new(church_body(n)))))
}

fn app(f: Term, a: Term) -> Term {
    Term::App(Rc::new(f), Rc::new(a))
}

fn lam(body: Term) -> Term {
    Term::Lam(Rc::new(body))
}

// (\m n f. m (n f)) a b, applied to (\x. x + 1) and 0.
fn product(a: i64, b: i64) -> Term {
    let mul = lam(lam(lam(app(Term::Var(2), app(Term::Var(1), Term::Var(0))))));
    let succ = lam(Term::Add(Rc::new(Term::Var(0)), Rc::new(Term::Lit(1))));
    app(app(app(app(mul, church(a)), church(b)), succ), Term::Lit(0))
}

fn result(v: Value) -> i64 {
    match v {
        Num(n) => n,
        _ => -1,
    }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10);
    let total = (1..=n)
        .rev()
        .fold(0, |acc, i| (acc + result(eval(&product(100 + i % 7, 100), &None))) % 1_000_000_007);
    println!("{total}");
}
