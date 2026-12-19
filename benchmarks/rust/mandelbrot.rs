// Port of benchmarks/flux/mandelbrot.flx: the Mandelbrot set on an n x n
// grid, 50 iterations a point, packed eight pixels to a byte with each row
// padded, and a hash of the bytes printed. The coordinates are converted to
// f64 where the Flux program carries them as Floats; the values are the same,
// and every expression keeps the Flux program's order.
use std::env;

const HASH_MOD: i64 = 1_000_000_007;

// 1 if the point stays bounded for 50 iterations, else 0.
fn point(cr: f64, ci: f64) -> i64 {
    let (mut zr, mut zi, mut tr, mut ti) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut k = 50;
    loop {
        if tr + ti > 4.0 {
            return 0;
        }
        if k == 0 {
            return 1;
        }
        zi = 2.0 * zr * zi + ci;
        zr = tr - ti + cr;
        tr = zr * zr;
        ti = zi * zi;
        k -= 1;
    }
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(200);
    let fn_ = n as f64;
    let mut h: i64 = 0;
    for y in 0..n {
        let ci = 2.0 * (y as f64) / fn_ - 1.0;
        let mut byte: i64 = 0;
        let mut bits = 0;
        for x in 0..n {
            let cr = 2.0 * (x as f64) / fn_ - 1.5;
            let b = byte * 2 + point(cr, ci);
            if bits == 7 {
                h = (h * 31 + b) % HASH_MOD;
                byte = 0;
                bits = 0;
            } else {
                byte = b;
                bits += 1;
            }
        }
        if bits != 0 {
            h = (h * 31 + byte * (1 << (8 - bits))) % HASH_MOD;
        }
    }
    println!("{h}");
}
