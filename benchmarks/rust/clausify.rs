// Port of benchmarks/flux/clausify.flx. Formulas and lists are shared
// through Rc where the Flux program shares them.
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

enum Formula {
    Sym(i64),
    Not(F),
    Dis(F, F),
    Con(F, F),
    Imp(F, F),
    Eqv(F, F),
}
use Formula::{Con, Dis, Eqv, Imp, Not, Sym};
type F = Rc<Formula>;

// The symbols on the left of <= and on its right, each sorted.
struct Clause {
    pos: List<i64>,
    neg: List<i64>,
}
type C = Rc<Clause>;

fn elim(f: &F) -> F {
    Rc::new(match &**f {
        Sym(s) => Sym(*s),
        Not(p) => Not(elim(p)),
        Dis(p, q) => Dis(elim(p), elim(q)),
        Con(p, q) => Con(elim(p), elim(q)),
        Imp(p, q) => Dis(Rc::new(Not(elim(p))), elim(q)),
        Eqv(p, q) => Con(
            elim(&Rc::new(Imp(p.clone(), q.clone()))),
            elim(&Rc::new(Imp(q.clone(), p.clone()))),
        ),
    })
}

fn negin(f: &F) -> F {
    match &**f {
        Not(inner) => match &**inner {
            Dis(p, q) => {
                Rc::new(Con(negin(&Rc::new(Not(p.clone()))), negin(&Rc::new(Not(q.clone())))))
            }
            Con(p, q) => {
                Rc::new(Dis(negin(&Rc::new(Not(p.clone()))), negin(&Rc::new(Not(q.clone())))))
            }
            Not(p) => negin(p),
            _ => f.clone(),
        },
        Dis(p, q) => Rc::new(Dis(negin(p), negin(q))),
        Con(p, q) => Rc::new(Con(negin(p), negin(q))),
        _ => f.clone(),
    }
}

fn conjunct(f: &F) -> bool {
    matches!(&**f, Con(_, _))
}

fn disin(f: &F) -> F {
    match &**f {
        Dis(p, q) => {
            if let Con(q1, r) = &**q {
                Rc::new(Con(
                    disin(&Rc::new(Dis(p.clone(), q1.clone()))),
                    disin(&Rc::new(Dis(p.clone(), r.clone()))),
                ))
            } else if let Con(p1, q1) = &**p {
                Rc::new(Con(
                    disin(&Rc::new(Dis(p1.clone(), q.clone()))),
                    disin(&Rc::new(Dis(q1.clone(), q.clone()))),
                ))
            } else {
                disin_parts(disin(p), disin(q))
            }
        }
        Con(p, q) => Rc::new(Con(disin(p), disin(q))),
        _ => f.clone(),
    }
}

fn disin_parts(dp: F, dq: F) -> F {
    if conjunct(&dp) || conjunct(&dq) { disin(&Rc::new(Dis(dp, dq))) } else { Rc::new(Dis(dp, dq)) }
}

fn split(f: &F, acc: List<F>) -> List<F> {
    match &**f {
        Con(p, q) => split(p, split(q, acc)),
        _ => cons(f.clone(), acc),
    }
}

fn insert(x: i64, xs: &List<i64>) -> List<i64> {
    match xs {
        None => cons(x, None),
        Some(n) => {
            if x < n.head {
                cons(x, xs.clone())
            } else if x > n.head {
                cons(n.head, insert(x, &n.tail))
            } else {
                xs.clone()
            }
        }
    }
}

fn clause(f: &F, c: C) -> C {
    match &**f {
        Dis(p, q) => clause(p, clause(q, c)),
        Sym(s) => Rc::new(Clause { pos: insert(*s, &c.pos), neg: c.neg.clone() }),
        Not(inner) => match &**inner {
            Sym(s) => Rc::new(Clause { pos: c.pos.clone(), neg: insert(*s, &c.neg) }),
            _ => c,
        },
        _ => c,
    }
}

fn member(x: i64, mut xs: &List<i64>) -> bool {
    while let Some(n) = xs {
        if x == n.head {
            return true;
        }
        xs = &n.tail;
    }
    false
}

fn taut(mut pos: &List<i64>, neg: &List<i64>) -> bool {
    while let Some(n) = pos {
        if member(n.head, neg) {
            return true;
        }
        pos = &n.tail;
    }
    false
}

fn compare_lists(xs: &List<i64>, ys: &List<i64>) -> i64 {
    match (xs, ys) {
        (None, None) => 0,
        (None, _) => -1,
        (Some(_), None) => 1,
        (Some(x), Some(y)) => {
            if x.head < y.head {
                -1
            } else if x.head > y.head {
                1
            } else {
                compare_lists(&x.tail, &y.tail)
            }
        }
    }
}

fn compare_clauses(a: &C, b: &C) -> i64 {
    then_compare(compare_lists(&a.pos, &b.pos), &a.neg, &b.neg)
}

fn then_compare(c: i64, xs: &List<i64>, ys: &List<i64>) -> i64 {
    if c != 0 { c } else { compare_lists(xs, ys) }
}

fn insert_clause(c: C, cs: &List<C>) -> List<C> {
    match cs {
        None => cons(c, None),
        Some(n) => insert_at(compare_clauses(&c, &n.head), c, &n.head, &n.tail, cs),
    }
}

fn insert_at(o: i64, c: C, d: &C, ds: &List<C>, cs: &List<C>) -> List<C> {
    if o < 0 {
        cons(c, cs.clone())
    } else if o > 0 {
        cons(d.clone(), insert_clause(c, ds))
    } else {
        cs.clone()
    }
}

// Clauses from the last conjunct to the first, as nofib's foldr does it.
fn unicl(fs: &List<F>) -> List<C> {
    match fs {
        None => None,
        Some(n) => {
            add_clause(clause(&n.head, Rc::new(Clause { pos: None, neg: None })), unicl(&n.tail))
        }
    }
}

fn add_clause(c: C, x: List<C>) -> List<C> {
    if taut(&c.pos, &c.neg) { x } else { insert_clause(c, &x) }
}

fn hash_list(mut xs: &List<i64>, mut acc: i64) -> i64 {
    while let Some(n) = xs {
        acc = (acc * 31 + n.head + 1) % 1_000_000_007;
        xs = &n.tail;
    }
    acc
}

fn hash_clauses(mut cs: &List<C>, mut acc: i64) -> i64 {
    while let Some(n) = cs {
        acc = hash_list(&n.head.neg, hash_list(&n.head.pos, acc) * 7 + 3);
        cs = &n.tail;
    }
    acc
}

fn formula(s: i64) -> F {
    let a = Rc::new(Sym(s));
    let three = Rc::new(Eqv(a.clone(), Rc::new(Eqv(a.clone(), a))));
    Rc::new(Eqv(three.clone(), Rc::new(Eqv(three.clone(), three))))
}

fn clausify(f: &F) -> List<C> {
    unicl(&split(&disin(&negin(&elim(f))), None))
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10);
    let total = (1..=n)
        .rev()
        .fold(0, |acc, i| (acc + hash_clauses(&clausify(&formula(i % 26)), 0)) % 1_000_000_007);
    println!("{total}");
}
