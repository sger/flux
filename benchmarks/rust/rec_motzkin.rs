// Port of benchmarks/flux/rec_motzkin_direct.flx: sandmark's
// rec_seq_motzkin.
use std::env;

fn sum(f: &dyn Fn(i64) -> i64, i: i64, stop: i64, acc: i64) -> i64 {
    if i > stop { acc } else { sum(f, i + 1, stop, acc + f(i)) }
}

fn motz(n: i64) -> i64 {
    if n <= 1 {
        1
    } else {
        let limit = n - 2;
        let product = |i: i64| motz(i) * motz(limit - i);
        motz(n - 1) + sum(&product, 0, limit, 0)
    }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(21);
    println!("{}", motz(n));
}
