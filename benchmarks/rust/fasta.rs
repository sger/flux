// Port of benchmarks/flux/fasta.flx: the ALU repeat for 2n characters, then
// 3n and 5n random characters by the IUB and Homo sapiens frequencies, 60 a
// line. The seed is an integer where the Flux program's is a Float; every
// value it takes is an exact integer, so r is the same. Each line is built
// byte by byte, where the Flux program joins one-character strings, and the
// lines go through a buffered writer.
#![allow(clippy::excessive_precision)]

use std::env;
use std::io::{self, BufWriter, Write};

const ALU: &[u8] = b"GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA";

const IUB: &[(u8, f64)] = &[
    (b'a', 0.27),
    (b'c', 0.12),
    (b'g', 0.12),
    (b't', 0.27),
    (b'B', 0.02),
    (b'D', 0.02),
    (b'H', 0.02),
    (b'K', 0.02),
    (b'M', 0.02),
    (b'N', 0.02),
    (b'R', 0.02),
    (b'S', 0.02),
    (b'V', 0.02),
    (b'W', 0.02),
    (b'Y', 0.02),
];

const HOMO_SAPIENS: &[(u8, f64)] = &[
    (b'a', 0.3029549426680),
    (b'c', 0.1979883004921),
    (b'g', 0.1975473066391),
    (b't', 0.3015094502008),
];

// Each probability replaced by the running sum, added in order.
fn cumulative(fs: &[(u8, f64)]) -> Vec<(u8, f64)> {
    let mut sum = 0.0;
    fs.iter()
        .map(|&(c, p)| {
            sum += p;
            (c, sum)
        })
        .collect()
}

// The first character whose running sum is above r; the last if none is.
fn pick(fs: &[(u8, f64)], r: f64) -> u8 {
    for &(c, p) in fs {
        if r < p {
            return c;
        }
    }
    fs[fs.len() - 1].0
}

fn next_seed(seed: i64) -> i64 {
    (seed * 3877 + 29573) % 139968
}

fn repeat(out: &mut impl Write, n: usize) -> io::Result<()> {
    let alu_twice = [ALU, ALU].concat();
    let mut pos = 0;
    let mut left = n;
    while left > 0 {
        let k = left.min(60);
        out.write_all(&alu_twice[pos..pos + k])?;
        out.write_all(b"\n")?;
        pos = (pos + k) % ALU.len();
        left -= k;
    }
    Ok(())
}

fn random(out: &mut impl Write, fs: &[(u8, f64)], mut seed: i64, n: usize) -> io::Result<i64> {
    let mut left = n;
    while left > 0 {
        let k = left.min(60);
        let mut line = Vec::with_capacity(k + 1);
        for _ in 0..k {
            seed = next_seed(seed);
            line.push(pick(fs, seed as f64 / 139968.0));
        }
        line.push(b'\n');
        out.write_all(&line)?;
        left -= k;
    }
    Ok(seed)
}

fn main() -> io::Result<()> {
    let n = env::args().nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(1000);
    let mut out = BufWriter::new(io::stdout().lock());
    writeln!(out, ">ONE Homo sapiens alu")?;
    repeat(&mut out, n * 2)?;
    writeln!(out, ">TWO IUB ambiguity codes")?;
    let seed = random(&mut out, &cumulative(IUB), 42, n * 3)?;
    writeln!(out, ">THREE Homo sapiens frequency")?;
    random(&mut out, &cumulative(HOMO_SAPIENS), seed, n * 5)?;
    out.flush()
}
