// Port of benchmarks/flux/rbtree_poly.flx. `K: Ord` is resolved at compile
// time: rustc builds a copy of the tree's code for i64 keys.
use std::cmp::Ordering;
use std::env;

#[derive(Clone, Copy)]
enum Color {
    Red,
    Black,
}
use Color::{Black, Red};

enum Tree<K, V> {
    Leaf,
    Node(Color, Box<Tree<K, V>>, K, V, Box<Tree<K, V>>),
}
use Tree::{Leaf, Node};

fn node<K, V>(c: Color, l: Tree<K, V>, k: K, v: V, r: Tree<K, V>) -> Tree<K, V> {
    Node(c, Box::new(l), k, v, Box::new(r))
}

fn is_red<K, V>(t: &Tree<K, V>) -> bool {
    matches!(t, Node(Red, ..))
}

fn balance_left<K, V>(l: Tree<K, V>, k: K, v: V, r: Box<Tree<K, V>>) -> Tree<K, V> {
    match l {
        Leaf => Leaf,
        Node(_, ll, ky, vy, lr) => match (*ll, *lr) {
            (Node(Red, lx, kx, vx, rx), ry) => {
                node(Red, Node(Black, lx, kx, vx, rx), ky, vy, Node(Black, Box::new(ry), k, v, r))
            }
            (ly, Node(Red, lx, kx, vx, rx)) => {
                node(Red, Node(Black, Box::new(ly), ky, vy, lx), kx, vx, Node(Black, rx, k, v, r))
            }
            (lx, rx) => Node(Black, Box::new(node(Red, lx, ky, vy, rx)), k, v, r),
        },
    }
}

fn balance_right<K, V>(l: Box<Tree<K, V>>, k: K, v: V, r: Tree<K, V>) -> Tree<K, V> {
    match r {
        Leaf => Leaf,
        Node(_, rl, ky, vy, rr) => match (*rl, *rr) {
            (Node(Red, lx, kx, vx, rx), ry) => {
                node(Red, Node(Black, l, k, v, lx), kx, vx, Node(Black, rx, ky, vy, Box::new(ry)))
            }
            (lx, Node(Red, ly, kz, vz, rz)) => {
                node(Red, Node(Black, l, k, v, Box::new(lx)), ky, vy, Node(Black, ly, kz, vz, rz))
            }
            (lx, rx) => Node(Black, l, k, v, Box::new(node(Red, lx, ky, vy, rx))),
        },
    }
}

fn ins<K: Ord, V>(t: Tree<K, V>, key: K, value: V) -> Tree<K, V> {
    match t {
        Leaf => node(Red, Leaf, key, value, Leaf),
        Node(Red, l, kx, vx, r) => match key.cmp(&kx) {
            Ordering::Less => Node(Red, Box::new(ins(*l, key, value)), kx, vx, r),
            Ordering::Greater => Node(Red, l, kx, vx, Box::new(ins(*r, key, value))),
            Ordering::Equal => Node(Red, l, key, value, r),
        },
        Node(Black, l, kx, vx, r) => match key.cmp(&kx) {
            Ordering::Less if is_red(&l) => balance_left(ins(*l, key, value), kx, vx, r),
            Ordering::Less => Node(Black, Box::new(ins(*l, key, value)), kx, vx, r),
            Ordering::Greater if is_red(&r) => balance_right(l, kx, vx, ins(*r, key, value)),
            Ordering::Greater => Node(Black, l, kx, vx, Box::new(ins(*r, key, value))),
            Ordering::Equal => Node(Black, l, key, value, r),
        },
    }
}

fn set_black<K, V>(t: Tree<K, V>) -> Tree<K, V> {
    match t {
        Node(_, l, k, v, r) => Node(Black, l, k, v, r),
        Leaf => Leaf,
    }
}

fn insert<K: Ord, V>(t: Tree<K, V>, key: K, value: V) -> Tree<K, V> {
    if is_red(&t) { set_black(ins(t, key, value)) } else { ins(t, key, value) }
}

fn fold<K, V, A>(t: &Tree<K, V>, acc: A, f: &impl Fn(&K, &V, A) -> A) -> A {
    match t {
        Node(_, l, k, v, r) => fold(r, f(k, v, fold(l, acc, f)), f),
        Leaf => acc,
    }
}

fn make_tree(n: i64) -> Tree<i64, bool> {
    (0..n).fold(Leaf, |t, i| insert(t, i, i % 10 == 0))
}

fn count(t: &Tree<i64, bool>) -> i64 {
    fold(t, 0, &|_, v, r| if *v { r + 1 } else { r })
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(4_200_000);
    println!("{}", count(&make_tree(n)));
}
