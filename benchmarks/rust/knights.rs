// Port of benchmarks/flux/knights.flx: knight's tours by Warnsdorff's rule,
// with the visited squares in a linked list searched at every test.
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

struct Move(i64, i64);

// A constant, as the Flux program's top-level list is.
const MOVES: &[Move] = &[
    Move(1, 2),
    Move(2, 1),
    Move(2, -1),
    Move(1, -2),
    Move(-1, -2),
    Move(-2, -1),
    Move(-2, 1),
    Move(-1, 2),
];

fn member(x: i64, mut xs: &List<i64>) -> bool {
    while let Some(n) = xs {
        if x == n.head {
            return true;
        }
        xs = &n.tail;
    }
    false
}

// Whether the knight can land on (r, c): on the board and not yet visited.
fn free(r: i64, c: i64, n: i64, path: &List<i64>) -> bool {
    r >= 0 && r < n && c >= 0 && c < n && !member(r * n + c, path)
}

fn degree(r: i64, c: i64, n: i64, path: &List<i64>, ms: &[Move], acc: i64) -> i64 {
    match ms {
        [] => acc,
        [Move(dr, dc), rest @ ..] => {
            let acc = if free(r + dr, c + dc, n, path) { acc + 1 } else { acc };
            degree(r, c, n, path, rest, acc)
        }
    }
}

// The free square with the fewest onward moves, or -1 if there is none.
#[allow(clippy::too_many_arguments)]
fn best(r: i64, c: i64, n: i64, path: &List<i64>, ms: &[Move], sq: i64, deg: i64) -> i64 {
    match ms {
        [] => sq,
        [Move(dr, dc), rest @ ..] => {
            if free(r + dr, c + dc, n, path) {
                let d = degree(r + dr, c + dc, n, path, MOVES, 0);
                pick(r, c, n, path, rest, sq, deg, (r + dr) * n + c + dc, d)
            } else {
                best(r, c, n, path, rest, sq, deg)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pick(
    r: i64,
    c: i64,
    n: i64,
    path: &List<i64>,
    ms: &[Move],
    sq: i64,
    deg: i64,
    cand: i64,
    d: i64,
) -> i64 {
    if d < deg { best(r, c, n, path, ms, cand, d) } else { best(r, c, n, path, ms, sq, deg) }
}

fn tour(mut sq: i64, n: i64, mut path: List<i64>) -> List<i64> {
    loop {
        let next = best(sq / n, sq % n, n, &path, MOVES, -1, 9);
        if next < 0 {
            return path;
        }
        path = cons(next, path);
        sq = next;
    }
}

fn hash(mut path: &List<i64>, mut acc: i64) -> i64 {
    while let Some(n) = path {
        acc = (acc * 67 + n.head + 1) % 1_000_000_007;
        path = &n.tail;
    }
    acc
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10);
    let total = (1..=n).rev().fold(0, |acc, i| {
        let start = i % 64;
        (acc + hash(&tour(start, 8, cons(start, None)), 0)) % 1_000_000_007
    });
    println!("{total}");
}
