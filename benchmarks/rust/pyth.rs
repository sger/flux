// Port of benchmarks/flux/pyth.flx.
use std::env;

fn fold_int(lo: i64, hi: i64, mut acc: i64, f: impl Fn(i64, i64) -> i64) -> i64 {
    for i in lo..=hi {
        acc = f(i, acc);
    }
    acc
}

fn fold_while(lo: i64, hi: i64, mut acc: i64, f: impl Fn(i64, i64) -> Option<i64>) -> i64 {
    for i in lo..=hi {
        match f(i, acc) {
            Some(next) => acc = next,
            None => return acc,
        }
    }
    acc
}

fn pyth(n: i64) -> i64 {
    fold_int(1, n / 3, 0, |x, xcount| {
        let xx = x * x;
        fold_int(x + 1, n / 2, xcount, |y, ycount| {
            let yy = y * y;
            fold_while(y + 1, n / 2, ycount, |z, zcount| {
                let zz = z * z;
                if xx + yy == zz {
                    Some(zcount + 1)
                } else if xx + yy >= zz && x + y + z <= n {
                    Some(zcount)
                } else {
                    None
                }
            })
        })
    })
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(4000);
    println!("{}", pyth(n));
}
