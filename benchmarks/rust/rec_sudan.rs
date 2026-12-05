// Port of benchmarks/flux/rec_sudan_direct.flx: sandmark's rec_seq_sudan.
use std::env;
use std::hint::black_box;

fn sudan(n: i64, x: i64, y: i64) -> i64 {
    if n == 0 {
        x + y
    } else if y == 0 {
        x
    } else {
        let inner = sudan(n, x, y - 1);
        sudan(n - 1, inner, inner + y)
    }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(10000000);
    let mut last = 0;
    // black_box keeps the compiler from computing S(2, 2, 2) once.
    for _ in 0..n {
        last = sudan(black_box(2), 2, 2);
    }
    println!("{last}");
}
