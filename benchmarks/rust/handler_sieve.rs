// Port of benchmarks/flux/handler_sieve_direct.flx: Rust has no effect
// handlers, so each number is tested against the primes found so far,
// newest first, as the handlers test it.
use std::env;

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(60000);
    let mut found: Vec<i64> = Vec::new();
    let mut acc = 0;
    for i in 2..n {
        if found.iter().rev().all(|p| i % p != 0) {
            found.push(i);
            acc += i;
        }
    }
    println!("{acc}");
}
