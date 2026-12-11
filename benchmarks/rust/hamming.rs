// Port of benchmarks/flux/hamming.flx. The lists share their tails, as the
// Flux program's do.
use std::env;
use std::rc::Rc;

enum List {
    Nil,
    Cons(i64, Rc<List>),
}
use List::{Cons, Nil};

fn merge(xs: &Rc<List>, ys: &Rc<List>) -> Rc<List> {
    match (&**xs, &**ys) {
        (Cons(x, xt), Cons(y, yt)) => {
            if x <= y {
                Rc::new(Cons(*x, merge(xt, ys)))
            } else {
                Rc::new(Cons(*y, merge(xs, yt)))
            }
        }
        (_, Nil) => Rc::clone(xs),
        (Nil, _) => Rc::clone(ys),
    }
}

// The elements of xs times p that stay within the limit.
fn scale(xs: &List, p: i64, limit: i64) -> Rc<List> {
    match xs {
        Cons(x, xt) if *x <= limit / p => Rc::new(Cons(x * p, scale(xt, p, limit))),
        _ => Rc::new(Nil),
    }
}

// xs, and every product of an element with a power of p.
fn close(xs: &Rc<List>, p: i64, limit: i64) -> Rc<List> {
    match &**xs {
        Nil => Rc::clone(xs),
        Cons(..) => merge(xs, &close(&scale(xs, p, limit), p, limit)),
    }
}

fn hamming(limit: i64) -> Rc<List> {
    let one = Rc::new(Cons(1, Rc::new(Nil)));
    close(&close(&close(&one, 2, limit), 3, limit), 5, limit)
}

fn sum_mod(mut xs: &List) -> i64 {
    let mut acc = 0;
    while let Cons(x, xt) = xs {
        acc = (acc * 31 + x) % 1_000_000_007;
        xs = xt;
    }
    acc
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(100);
    let total = (1..=n)
        .rev()
        .fold(0, |acc, i| (acc + sum_mod(&hamming(100_000_000_000_000_000 - i))) % 1_000_000_007);
    println!("{total}");
}
