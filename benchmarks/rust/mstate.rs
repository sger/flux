// Port of benchmarks/flux/mstate_direct.flx: the state is the loop's
// counter, beside the step count.
use std::env;

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10100);
    let (mut i, mut c) = (n, 0i64);
    while i != 0 {
        i -= 1;
        c += 1;
    }
    println!("{c}");
}
