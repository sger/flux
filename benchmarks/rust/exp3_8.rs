// Port of benchmarks/flux/exp3_8.flx: 3^8 in Peano naturals. Each add copies
// the small operand onto the large one, which it shares as its tail.
use std::env;
use std::rc::Rc;

enum Nat {
    Z,
    S(Rc<Nat>),
}
use Nat::{S, Z};

fn add(x: &Nat, y: Nat) -> Nat {
    match x {
        Z => y,
        S(p) => S(Rc::new(add(p, y))),
    }
}

// x * y + acc
fn mul(x: &Nat, mut y: &Nat, mut acc: Nat) -> Nat {
    while let S(p) = y {
        acc = add(x, acc);
        y = p;
    }
    acc
}

// x ^ y * acc
fn pow(x: &Nat, mut y: &Nat, mut acc: Nat) -> Nat {
    while let S(p) = y {
        acc = mul(x, &acc, Z);
        y = p;
    }
    acc
}

fn from_int(n: i64) -> Nat {
    if n < 1 { Z } else { S(Rc::new(from_int(n - 1))) }
}

fn to_int(mut x: &Nat, mut acc: i64) -> i64 {
    while let S(p) = x {
        acc += 1;
        x = p;
    }
    acc
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(100);
    // Dropping a result frees a chain of 13,122 nodes, recursively.
    let handle = std::thread::Builder::new()
        .stack_size(1024 * 1024 * 1024)
        .spawn(move || {
            let total = (1..=n).rev().fold(0, |acc, i| {
                let r = pow(&from_int(3), &from_int(8), from_int(1 + i % 2));
                (acc + to_int(&r, 0)) % 1_000_000_007
            });
            println!("{total}");
        })
        .expect("spawn exp3_8 benchmark");
    handle.join().expect("run exp3_8 benchmark");
}
