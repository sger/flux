// Port of benchmarks/flux/constraints.flx, nofib's constraints: five solvers
// (bt, bm, bjbt, bjbt', fc) count the n-queens solutions, each as the search
// its lazy passes force. States, conflict sets and the table of conflicts are
// linked lists that share their tails, as the Flux program's are.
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

// Variable := value. A state lists the assignments, the latest first.
#[derive(Clone, Copy)]
struct Asg(i64, i64);

#[derive(Clone)]
enum Conflict {
    Unknown,
    Known(List<i64>),
}
use Conflict::{Known, Unknown};

struct Res(List<i64>, i64);

type State = List<Asg>;
type Table = List<List<Conflict>>;

fn abs(x: i64) -> i64 {
    if x < 0 { -x } else { x }
}

// Whether two queens don't attack each other.
fn rel(i: i64, m: i64, j: i64, k: i64) -> bool {
    m != k && abs(i - j) != abs(m - k)
}

fn max_level(s: &State) -> i64 {
    match s {
        Some(node) => node.head.0,
        None => 0,
    }
}

fn reverse(mut xs: &State, mut acc: State) -> State {
    while let Some(node) = xs {
        acc = cons(node.head, acc);
        xs = &node.tail;
    }
    acc
}

fn elem(x: i64, mut xs: &List<i64>) -> bool {
    while let Some(node) = xs {
        if x == node.head {
            return true;
        }
        xs = &node.tail;
    }
    false
}

fn append(xs: &List<i64>, ys: List<i64>) -> List<i64> {
    match xs {
        None => ys,
        Some(node) => cons(node.head, append(&node.tail, ys)),
    }
}

// ys without the elements of xs.
fn without(ys: &List<i64>, xs: &List<i64>) -> List<i64> {
    match ys {
        None => None,
        Some(node) => {
            if elem(node.head, xs) {
                without(&node.tail, xs)
            } else {
                cons(node.head, without(&node.tail, xs))
            }
        }
    }
}

// Haskell's union, for lists without repeats.
fn union(xs: &List<i64>, ys: &List<i64>) -> List<i64> {
    append(xs, without(ys, xs))
}

fn is_conflict(c: &Conflict) -> bool {
    matches!(c, Known(Some(_)))
}

fn is_solution(c: &Conflict) -> bool {
    matches!(c, Known(None))
}

fn check_complete(s: &State, n: i64) -> Conflict {
    if max_level(s) == n { Known(None) } else { Unknown }
}

// The first earlier assignment, oldest first, that a conflicts with.
fn first_conflict(i: i64, m: i64, mut earlier: &State) -> List<i64> {
    while let Some(node) = earlier {
        let Asg(j, k) = node.head;
        if !rel(i, m, j, k) {
            return cons(i, cons(j, None));
        }
        earlier = &node.tail;
    }
    None
}

fn bt_label(s: &State, n: i64) -> Conflict {
    match s {
        None => Unknown,
        Some(node) => {
            let Asg(i, m) = node.head;
            match first_conflict(i, m, &reverse(&node.tail, None)) {
                None => check_complete(s, n),
                c => Known(c),
            }
        }
    }
}

// Backtracking: the solutions below s, whose label is lab.
fn bt(s: &State, n: i64, lab: &Conflict) -> i64 {
    if max_level(s) == n { if is_solution(lab) { 1 } else { 0 } } else { bt_kids(s, n, 1, 0) }
}

fn bt_kids(s: &State, n: i64, mut j: i64, mut acc: i64) -> i64 {
    while j <= n {
        acc += bt_child(&cons(Asg(max_level(s) + 1, j), s.clone()), n);
        j += 1;
    }
    acc
}

fn bt_child(c: &State, n: i64) -> i64 {
    let lab = bt_label(c, n);
    if is_conflict(&lab) { 0 } else { bt(c, n, &lab) }
}

// The table of conflicts: a row per variable, from a node's own, and in a
// row an entry per value, Known([earlier, var]) once an earlier assignment
// rules the value out.
fn unknowns(k: i64) -> List<Conflict> {
    if k == 0 { None } else { cons(Unknown, unknowns(k - 1)) }
}

fn empty_rows(k: i64, n: i64) -> Table {
    if k == 0 { None } else { cons(unknowns(n), empty_rows(k - 1, n)) }
}

fn empty_table(n: i64) -> Table {
    cons(None, empty_rows(n, n))
}

fn mark(c: &Conflict, v: i64, x: i64, var: i64, val: i64) -> Conflict {
    match c {
        Unknown => {
            if rel(v, x, var, val) {
                Unknown
            } else {
                Known(cons(v, cons(var, None)))
            }
        }
        _ => c.clone(),
    }
}

fn fill_row(v: i64, x: i64, row: &List<Conflict>, var: i64, val: i64) -> List<Conflict> {
    match row {
        None => None,
        Some(node) => {
            cons(mark(&node.head, v, x, var, val), fill_row(v, x, &node.tail, var, val + 1))
        }
    }
}

fn fill_rows(v: i64, x: i64, rows: &Table, var: i64) -> Table {
    match rows {
        None => None,
        Some(node) => {
            cons(fill_row(v, x, &node.head, var, 1), fill_rows(v, x, &node.tail, var + 1))
        }
    }
}

// The table for s's children: the rows after s's own, marked with what s's
// latest assignment rules out.
fn fill(s: &State, rows: Table) -> Table {
    match s {
        None => rows,
        Some(node) => {
            let Asg(v, x) = node.head;
            fill_rows(v, x, &rows, v + 1)
        }
    }
}

fn tail(rows: &Table) -> Table {
    match rows {
        Some(node) => node.tail.clone(),
        None => None,
    }
}

fn nth(mut row: &List<Conflict>, mut i: i64) -> Conflict {
    while let Some(node) = row {
        if i == 0 {
            return node.head.clone();
        }
        row = &node.tail;
        i -= 1;
    }
    Unknown
}

// bm's label: the table's entry for s's latest assignment, or whether s is
// complete.
fn cached(s: &State, tbl: &Table, n: i64) -> Conflict {
    match s {
        None => Unknown,
        Some(node) => match tbl {
            Some(row) => match nth(&row.head, node.head.1 - 1) {
                Unknown => check_complete(s, n),
                c => c,
            },
            None => check_complete(s, n),
        },
    }
}

fn all_conflicts(mut row: &List<Conflict>) -> bool {
    while let Some(node) = row {
        if !is_conflict(&node.head) {
            return false;
        }
        row = &node.tail;
    }
    true
}

fn collect(row: &List<Conflict>) -> List<i64> {
    match row {
        Some(node) => match &node.head {
            Known(cs) => union(cs, &collect(&node.tail)),
            Unknown => None,
        },
        None => None,
    }
}

// fc's label: a conflict made of the first row of the table whose every
// value is ruled out, or else bm's.
fn wiped(mut tbl: &Table, c: Conflict) -> Conflict {
    while let Some(node) = tbl {
        if all_conflicts(&node.head) {
            return Known(collect(&node.head));
        }
        tbl = &node.tail;
    }
    c
}

fn tab_label(s: &State, tbl: &Table, n: i64, fc: bool) -> Conflict {
    if fc { wiped(tbl, cached(s, tbl, n)) } else { cached(s, tbl, n) }
}

// Backmarking, or with fc forward checking: the solutions below s.
fn tab(s: &State, tbl: &Table, n: i64, fc: bool, lab: &Conflict) -> i64 {
    if max_level(s) == n {
        if is_solution(lab) { 1 } else { 0 }
    } else {
        tab_kids(s, &fill(s, tail(tbl)), n, fc, 1, 0)
    }
}

fn tab_kids(s: &State, ctbl: &Table, n: i64, fc: bool, mut j: i64, mut acc: i64) -> i64 {
    while j <= n {
        acc += tab_child(&cons(Asg(max_level(s) + 1, j), s.clone()), ctbl, n, fc);
        j += 1;
    }
    acc
}

fn tab_child(c: &State, ctbl: &Table, n: i64, fc: bool) -> i64 {
    let lab = tab_label(c, ctbl, n, fc);
    if is_conflict(&lab) { 0 } else { tab(c, ctbl, n, fc, &lab) }
}

// Backjumping: s's label after bj, and if the label is no conflict, the
// solutions below s.
fn bj(s: &State, n: i64) -> Res {
    match bt_label(s, n) {
        Known(cs) => {
            let count = if max_level(s) == n && cs.is_none() { 1 } else { 0 };
            Res(cs, count)
        }
        Unknown => combine(s, n, 1, None),
    }
}

// nofib's combine over s's children: the first child whose conflict set
// leaves its own variable out gives s its label; else the union of them all.
fn combine(s: &State, n: i64, mut j: i64, mut acc: List<i64>) -> Res {
    loop {
        if j > n {
            return Res(acc, 0);
        }
        let Res(cs, count) = bj(&cons(Asg(max_level(s) + 1, j), s.clone()), n);
        if elem(max_level(s) + 1, &cs) {
            acc = union(&cs, &acc);
            j += 1;
        } else if cs.is_none() {
            return Res(None, count + bj_rest(s, n, j + 1, 0));
        } else {
            return Res(cs, 0);
        }
    }
}

// The solutions below s's children from the j-th on, which the search
// reaches once s is kept.
fn bj_rest(s: &State, n: i64, mut j: i64, mut acc: i64) -> i64 {
    while j <= n {
        acc += kept(bj(&cons(Asg(max_level(s) + 1, j), s.clone()), n));
        j += 1;
    }
    acc
}

fn kept(r: Res) -> i64 {
    if r.0.is_none() { r.1 } else { 0 }
}

// The root is never pruned, so the search reaches all its children whatever
// its label. bj' keeps no children under a conflict, the root's included.
fn bj_root(n: i64, mut j: i64, prime: bool) -> i64 {
    loop {
        if j > n {
            return 0;
        }
        let Res(cs, count) = bj(&cons(Asg(1, j), None), n);
        if elem(1, &cs) {
            j += 1;
        } else if cs.is_none() {
            return count + bj_rest(&None, n, j + 1, 0);
        } else if prime {
            return 0;
        } else {
            return bj_rest(&None, n, j + 1, 0);
        }
    }
}

fn solve_all(n: i64) -> i64 {
    let t = empty_table(n);
    bt(&None, n, &Unknown)
        + tab(&None, &t, n, false, &Unknown)
        + bj_root(n, 1, false)
        + bj_root(n, 1, true)
        + tab(&None, &t, n, true, &Known(None))
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10);
    let total = (1..=n).rev().fold(0, |acc, i| acc + solve_all(6 + i % 3));
    println!("{total}");
}
