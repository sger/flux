// Port of benchmarks/flux/rec_evenodd_direct.flx: sandmark's
// rec_seq_evenodd. Rust doesn't guarantee tail calls, so each walk of the
// mutual recursion is a loop over the same n steps.
use std::env;

// Where the walk from n ends: even(n) starts on true, odd(n) on false.
fn walk(mut n: i64, start: bool) -> bool {
    let mut at = start;
    while n != 0 {
        at = !at;
        n -= 1;
    }
    at
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(500000000);
    println!("{}", walk(n, true) && !walk(n, false));
}
