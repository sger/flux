// Port of benchmarks/flux/lookup.flx. The list is linked and the search
// borrows it, as Koka's lookup-borrow does.
use std::env;

enum List {
    Nil,
    Cons(i64, Box<List>),
}

fn range(lo: i64, hi: i64) -> List {
    (lo..=hi).rev().fold(List::Nil, |acc, x| List::Cons(x, Box::new(acc)))
}

fn lookup(mut xs: &List, pred: impl Fn(i64) -> bool) -> Option<i64> {
    while let List::Cons(x, rest) = xs {
        if pred(*x) {
            return Some(*x);
        }
        xs = rest;
    }
    None
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(1000);
    let xs = range(1, 1_000_000);
    let found = (1..=n).rev().filter(|i| lookup(&xs, |x| x + i == 0).is_some()).count();
    println!("{found}");
    // Dropping the list would recurse once per element.
    std::mem::forget(xs);
}
