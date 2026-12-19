// Port of benchmarks/flux/spectral_norm.flx: ten rounds of the power method
// on A^T A for the n x n cut of A(i, j) = 1 / ((i + j)(i + j + 1) / 2 + i + 1).
// The indices are converted to f64 where the Flux program carries them as
// Floats; the values are the same. Each product builds a new vector, as the
// Flux program's do, and every sum runs in index order.
use std::env;

fn a(fi: f64, fj: f64) -> f64 {
    1.0 / ((fi + fj) * (fi + fj + 1.0) / 2.0 + fi + 1.0)
}

fn times(u: &[f64]) -> Vec<f64> {
    let n = u.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let fi = i as f64;
        let mut sum = 0.0;
        for (j, &uj) in u.iter().enumerate() {
            sum += a(fi, j as f64) * uj;
        }
        out.push(sum);
    }
    out
}

fn times_t(u: &[f64]) -> Vec<f64> {
    let n = u.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let fi = i as f64;
        let mut sum = 0.0;
        for (j, &uj) in u.iter().enumerate() {
            sum += a(j as f64, fi) * uj;
        }
        out.push(sum);
    }
    out
}

fn times_at_a(u: &[f64]) -> Vec<f64> {
    times_t(&times(u))
}

fn dot(u: &[f64], v: &[f64]) -> f64 {
    let mut sum = 0.0;
    for (x, y) in u.iter().zip(v) {
        sum += x * y;
    }
    sum
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(100);
    let mut u = vec![1.0; n];
    let mut round = 10;
    let norm = loop {
        let v = times_at_a(&u);
        let u2 = times_at_a(&v);
        if round == 1 {
            break (dot(&u2, &v) / dot(&v, &v)).sqrt();
        }
        u = u2;
        round -= 1;
    };
    println!("{}", (norm * 1.0e9).round());
}
