// Port of benchmarks/flux/rec_ack_direct.flx: sandmark's rec_seq_ack.
use std::env;

fn ack(m: i64, n: i64) -> i64 {
    if m == 0 {
        n + 1
    } else if n == 0 {
        ack(m - 1, 1)
    } else {
        ack(m - 1, ack(m, n - 1))
    }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(11);
    println!("{}", ack(3, n));
}
