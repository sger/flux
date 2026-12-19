// Port of benchmarks/flux/boyer.flx, nofib's boyer: rewrite a theorem with a
// set of lemmas until it is a tautology of nested ifs. Terms keep their
// arguments in linked lists, and the lemmas are in a table indexed by symbol,
// as in the Flux program.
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

fn list<T>(xs: Vec<T>) -> List<T> {
    xs.into_iter().rev().fold(None, |acc, x| cons(x, acc))
}

#[derive(Clone)]
enum Term {
    Var(i64),
    Fun(i64, List<Term>),
}
use Term::{Fun, Var};

struct Lemma(Term, Term);

struct Bind(i64, Term);

type Table = Vec<List<Lemma>>;

// Variables: a b c d x y z u w are 0 to 8. Symbols start at 9, in nofib's
// order, as in the Flux program.
fn va() -> Term {
    Var(0)
}
fn vb() -> Term {
    Var(1)
}
fn vc() -> Term {
    Var(2)
}
fn vd() -> Term {
    Var(3)
}
fn vx() -> Term {
    Var(4)
}
fn vy() -> Term {
    Var(5)
}
fn vz() -> Term {
    Var(6)
}
fn vu() -> Term {
    Var(7)
}
fn vw() -> Term {
    Var(8)
}

fn k_false() -> Term {
    Fun(20, None)
}
fn k_four() -> Term {
    Fun(21, None)
}
fn k_nil() -> Term {
    Fun(33, None)
}
fn k_one() -> Term {
    Fun(38, None)
}
fn k_true() -> Term {
    Fun(46, None)
}
fn k_two() -> Term {
    Fun(47, None)
}
fn k_zero() -> Term {
    Fun(48, None)
}

fn f1(f: i64, a: Term) -> Term {
    Fun(f, list(vec![a]))
}
fn f2(f: i64, a: Term, b: Term) -> Term {
    Fun(f, list(vec![a, b]))
}

fn add1(a: Term) -> Term {
    f1(9, a)
}
fn and_(a: Term, b: Term) -> Term {
    f2(10, a, b)
}
fn append(a: Term, b: Term) -> Term {
    f2(11, a, b)
}
fn cons_(a: Term, b: Term) -> Term {
    f2(12, a, b)
}
fn consp(a: Term) -> Term {
    f1(13, a)
}
fn difference(a: Term, b: Term) -> Term {
    f2(14, a, b)
}
fn divides(a: Term, b: Term) -> Term {
    f2(15, a, b)
}
fn equal(a: Term, b: Term) -> Term {
    f2(16, a, b)
}
fn even_(a: Term) -> Term {
    f1(17, a)
}
fn exp_(a: Term, b: Term) -> Term {
    f2(18, a, b)
}
fn f(a: Term) -> Term {
    f1(19, a)
}
fn gcd_(a: Term, b: Term) -> Term {
    f2(22, a, b)
}
fn greatereqp(a: Term, b: Term) -> Term {
    f2(23, a, b)
}
fn greaterp(a: Term, b: Term) -> Term {
    f2(24, a, b)
}
fn if_(a: Term, b: Term, c: Term) -> Term {
    Fun(25, list(vec![a, b, c]))
}
fn iff(a: Term, b: Term) -> Term {
    f2(26, a, b)
}
fn implies(a: Term, b: Term) -> Term {
    f2(27, a, b)
}
fn length_(a: Term) -> Term {
    f1(28, a)
}
fn lesseqp(a: Term, b: Term) -> Term {
    f2(29, a, b)
}
fn lessp(a: Term, b: Term) -> Term {
    f2(30, a, b)
}
fn listp(a: Term) -> Term {
    f1(31, a)
}
fn member(a: Term, b: Term) -> Term {
    f2(32, a, b)
}
fn nilp(a: Term) -> Term {
    f1(34, a)
}
fn nlistp(a: Term) -> Term {
    f1(35, a)
}
fn not_(a: Term) -> Term {
    f1(36, a)
}
fn odd_(a: Term) -> Term {
    f1(37, a)
}
fn or_(a: Term, b: Term) -> Term {
    f2(39, a, b)
}
fn plus(a: Term, b: Term) -> Term {
    f2(40, a, b)
}
fn quotient(a: Term, b: Term) -> Term {
    f2(41, a, b)
}
fn remainder(a: Term, b: Term) -> Term {
    f2(42, a, b)
}
fn reverse_(a: Term) -> Term {
    f1(43, a)
}
fn sub1(a: Term) -> Term {
    f1(44, a)
}
fn times(a: Term, b: Term) -> Term {
    f2(45, a, b)
}
fn zerop(a: Term) -> Term {
    f1(49, a)
}

fn lemmas_of(id: i64) -> List<Lemma> {
    let (x, y, z, u, w) = (vx, vy, vz, vu, vw);
    let l = Lemma;
    list(match id {
        10 => vec![l(and_(x(), y()), if_(x(), if_(y(), k_true(), k_false()), k_false()))],
        11 => vec![l(append(append(x(), y()), z()), append(x(), append(y(), z())))],
        13 => vec![l(consp(cons_(x(), y())), k_true())],
        14 => vec![
            l(difference(x(), x()), k_zero()),
            l(difference(plus(x(), y()), x()), y()),
            l(difference(plus(y(), x()), x()), y()),
            l(difference(plus(x(), y()), plus(x(), z())), difference(y(), z())),
            l(difference(plus(y(), plus(x(), z())), x()), plus(y(), z())),
            l(difference(add1(plus(y(), z())), z()), add1(y())),
            l(difference(add1(add1(x())), k_two()), x()),
        ],
        15 => vec![l(divides(x(), y()), zerop(remainder(y(), x())))],
        16 => vec![
            l(equal(plus(x(), y()), k_zero()), and_(zerop(x()), zerop(y()))),
            l(equal(plus(x(), y()), plus(x(), z())), equal(y(), z())),
            l(equal(k_zero(), difference(x(), y())), not_(lessp(y(), x()))),
            l(equal(x(), difference(x(), y())), or_(equal(x(), k_zero()), zerop(y()))),
            l(equal(times(x(), y()), k_zero()), or_(zerop(x()), zerop(y()))),
            l(equal(append(x(), y()), append(x(), z())), equal(y(), z())),
            l(equal(y(), times(x(), y())), or_(equal(y(), k_zero()), equal(x(), k_one()))),
            l(equal(x(), times(x(), y())), or_(equal(x(), k_zero()), equal(y(), k_one()))),
            l(equal(times(x(), y()), k_one()), and_(equal(x(), k_one()), equal(y(), k_one()))),
            l(
                equal(difference(x(), y()), difference(z(), y())),
                if_(
                    lessp(x(), y()),
                    not_(lessp(y(), z())),
                    if_(lessp(z(), y()), not_(lessp(y(), x())), equal(x(), z())),
                ),
            ),
            l(
                equal(lessp(x(), y()), z()),
                if_(lessp(x(), y()), equal(k_true(), z()), equal(k_false(), z())),
            ),
        ],
        17 => vec![l(even_(x()), if_(zerop(x()), k_true(), odd_(sub1(x()))))],
        18 => vec![
            l(exp_(x(), plus(y(), z())), times(exp_(x(), y()), exp_(x(), z()))),
            l(exp_(x(), times(y(), z())), exp_(exp_(x(), y()), z())),
        ],
        21 => vec![l(k_four(), add1(add1(k_two())))],
        22 => vec![
            l(gcd_(x(), y()), gcd_(y(), x())),
            l(gcd_(times(x(), z()), times(y(), z())), times(z(), gcd_(x(), y()))),
        ],
        23 => vec![l(greatereqp(x(), y()), not_(lessp(x(), y())))],
        24 => vec![l(greaterp(x(), y()), lessp(y(), x()))],
        25 => vec![l(
            if_(if_(x(), y(), z()), u(), w()),
            if_(x(), if_(y(), u(), w()), if_(z(), u(), w())),
        )],
        26 => vec![l(iff(x(), y()), and_(implies(x(), y()), implies(y(), x())))],
        27 => vec![l(implies(x(), y()), if_(x(), if_(y(), k_true(), k_false()), k_true()))],
        28 => vec![
            l(length_(reverse_(x())), length_(x())),
            l(
                length_(cons_(x(), cons_(y(), cons_(z(), cons_(u(), w()))))),
                plus(k_four(), length_(w())),
            ),
        ],
        29 => vec![l(lesseqp(x(), y()), not_(lessp(y(), x())))],
        30 => vec![
            l(lessp(remainder(x(), y()), y()), not_(zerop(y()))),
            l(lessp(quotient(x(), y()), x()), and_(not_(zerop(x())), lessp(k_one(), y()))),
            l(lessp(plus(x(), y()), plus(x(), z())), lessp(y(), z())),
            l(lessp(times(x(), z()), times(y(), z())), and_(not_(zerop(z())), lessp(x(), y()))),
            l(lessp(y(), plus(x(), y())), not_(zerop(x()))),
        ],
        31 => vec![l(listp(x()), or_(nilp(x()), consp(x())))],
        32 => vec![
            l(member(x(), append(y(), z())), or_(member(x(), y()), member(x(), z()))),
            l(member(x(), reverse_(y())), member(x(), y())),
        ],
        34 => vec![l(nilp(x()), equal(x(), k_nil()))],
        35 => vec![l(nlistp(x()), not_(listp(x())))],
        36 => vec![l(not_(x()), if_(x(), k_false(), k_true()))],
        37 => vec![l(odd_(x()), even_(sub1(x())))],
        38 => vec![l(k_one(), add1(k_zero()))],
        39 => vec![l(or_(x(), y()), if_(x(), k_true(), if_(y(), k_true(), k_false())))],
        40 => vec![
            l(plus(plus(x(), y()), z()), plus(x(), plus(y(), z()))),
            l(plus(remainder(x(), y()), times(y(), quotient(x(), y()))), x()),
            l(plus(x(), add1(y())), add1(plus(x(), y()))),
        ],
        41 => vec![
            l(quotient(plus(x(), plus(x(), y())), k_two()), plus(x(), quotient(y(), k_two()))),
            l(quotient(times(y(), x()), y()), if_(zerop(y()), k_zero(), x())),
        ],
        42 => vec![
            l(remainder(x(), k_one()), k_zero()),
            l(remainder(x(), x()), k_zero()),
            l(remainder(times(x(), y()), x()), k_zero()),
            l(remainder(times(x(), y()), y()), k_zero()),
        ],
        43 => vec![l(reverse_(append(x(), y())), append(reverse_(y()), reverse_(x())))],
        44 => vec![l(sub1(add1(x())), x())],
        45 => vec![
            l(times(x(), plus(y(), z())), plus(times(x(), y()), times(x(), z()))),
            l(times(times(x(), y()), z()), times(x(), times(y(), z()))),
            l(times(x(), difference(y(), z())), difference(times(y(), x()), times(z(), x()))),
            l(times(x(), add1(y())), plus(x(), times(x(), y()))),
        ],
        47 => vec![l(k_two(), add1(k_one()))],
        49 => vec![l(zerop(x()), equal(x(), k_zero()))],
        _ => vec![],
    })
}

fn build_table() -> Table {
    (0..50).map(lemmas_of).collect()
}

fn term_eq(a: &Term, b: &Term) -> bool {
    match (a, b) {
        (Var(i), Var(j)) => i == j,
        (Fun(f1, as1), Fun(f2, as2)) => f1 == f2 && terms_eq(as1, as2),
        _ => false,
    }
}

fn terms_eq(xs: &List<Term>, ys: &List<Term>) -> bool {
    match (xs, ys) {
        (None, None) => true,
        (Some(x), Some(y)) => term_eq(&x.head, &y.head) && terms_eq(&x.tail, &y.tail),
        _ => false,
    }
}

fn find(v: i64, mut subst: &List<Bind>) -> Option<&Term> {
    while let Some(node) = subst {
        if node.head.0 == v {
            return Some(&node.head.1);
        }
        subst = &node.tail;
    }
    None
}

// Match term1 against the pattern term2, whose variables subst may bind.
fn unify1(term1: &Term, term2: &Term, subst: List<Bind>) -> Option<List<Bind>> {
    match term2 {
        Var(v) => match find(*v, &subst) {
            Some(t) => {
                if term_eq(term1, t) {
                    Some(subst)
                } else {
                    None
                }
            }
            None => Some(cons(Bind(*v, term1.clone()), subst)),
        },
        Fun(f2, as2) => match term1 {
            Fun(f1, as1) if f1 == f2 => unify_list(as1, as2, subst),
            _ => None,
        },
    }
}

fn unify_list(ts1: &List<Term>, ts2: &List<Term>, subst: List<Bind>) -> Option<List<Bind>> {
    match (ts1, ts2) {
        (None, None) => Some(subst),
        (Some(t1), Some(t2)) => match unify1(&t1.head, &t2.head, subst) {
            Some(s) => unify_list(&t1.tail, &t2.tail, s),
            None => None,
        },
        _ => None,
    }
}

fn apply_subst(subst: &List<Bind>, term: &Term) -> Term {
    match term {
        Var(v) => match find(*v, subst) {
            Some(t) => t.clone(),
            None => term.clone(),
        },
        Fun(f, args) => Fun(*f, apply_list(subst, args)),
    }
}

fn apply_list(subst: &List<Bind>, ts: &List<Term>) -> List<Term> {
    match ts {
        None => None,
        Some(node) => cons(apply_subst(subst, &node.head), apply_list(subst, &node.tail)),
    }
}

fn rewrite(term: &Term, table: &Table) -> Term {
    match term {
        Var(_) => term.clone(),
        Fun(f, args) => {
            let lemmas = table.get(*f as usize).unwrap_or(&None);
            rewrite_with(Fun(*f, rewrite_list(args, table)), lemmas, table)
        }
    }
}

fn rewrite_list(ts: &List<Term>, table: &Table) -> List<Term> {
    match ts {
        None => None,
        Some(node) => cons(rewrite(&node.head, table), rewrite_list(&node.tail, table)),
    }
}

fn rewrite_with(term: Term, mut ls: &List<Lemma>, table: &Table) -> Term {
    while let Some(node) = ls {
        let Lemma(lhs, rhs) = &node.head;
        if let Some(s) = unify1(&term, lhs, None) {
            return rewrite(&apply_subst(&s, rhs), table);
        }
        ls = &node.tail;
    }
    term
}

fn elem(x: &Term, mut xs: &List<Term>) -> bool {
    while let Some(node) = xs {
        if term_eq(x, &node.head) {
            return true;
        }
        xs = &node.tail;
    }
    false
}

fn truep(x: &Term, l: &List<Term>) -> bool {
    match x {
        Fun(46, _) => true,
        _ => elem(x, l),
    }
}

fn falsep(x: &Term, l: &List<Term>) -> bool {
    match x {
        Fun(20, _) => true,
        _ => elem(x, l),
    }
}

fn tautologyp(x: &Term, true_lst: &List<Term>, false_lst: &List<Term>) -> bool {
    if truep(x, true_lst) {
        true
    } else if falsep(x, false_lst) {
        false
    } else {
        match x {
            Fun(25, args) => taut_if(args, true_lst, false_lst),
            _ => false,
        }
    }
}

// An if is a tautology when each branch is, under what its condition says.
fn taut_if(args: &List<Term>, true_lst: &List<Term>, false_lst: &List<Term>) -> bool {
    let Some(a) = args else { return false };
    let Some(b) = &a.tail else { return false };
    let Some(c) = &b.tail else { return false };
    let (cond, t, e) = (&a.head, &b.head, &c.head);
    if truep(cond, true_lst) {
        tautologyp(t, true_lst, false_lst)
    } else if falsep(cond, false_lst) {
        tautologyp(e, true_lst, false_lst)
    } else {
        tautologyp(t, &cons(cond.clone(), true_lst.clone()), false_lst)
            && tautologyp(e, true_lst, &cons(cond.clone(), false_lst.clone()))
    }
}

fn subst0() -> List<Bind> {
    let (a, b, c, d) = (va, vb, vc, vd);
    list(vec![
        Bind(4, f(plus(plus(a(), b()), plus(c(), k_zero())))),
        Bind(5, f(times(times(a(), b()), plus(c(), d())))),
        Bind(6, f(reverse_(append(append(a(), b()), k_nil())))),
        Bind(7, equal(plus(a(), b()), difference(vx(), vy()))),
        Bind(8, lessp(remainder(a(), b()), member(a(), length_(b())))),
    ])
}

fn theorem(xxxx: Term) -> Term {
    implies(
        and_(
            implies(xxxx, vy()),
            and_(implies(vy(), vz()), and_(implies(vz(), vu()), implies(vu(), vw()))),
        ),
        implies(vx(), vw()),
    )
}

fn test0(xxxx: Term, table: &Table) -> bool {
    tautologyp(&rewrite(&apply_subst(&subst0(), &theorem(xxxx)), table), &None, &None)
}

fn run(mut i: i64, table: &Table, mut acc: i64) -> i64 {
    while i != 0 {
        if test0(vx(), table) {
            acc += 1;
        }
        i -= 1;
    }
    acc
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10);
    println!("{}", run(n, &build_table(), 0));
}
