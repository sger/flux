// Port of benchmarks/flux/k_nucleotide.flx: n characters from fasta's Homo
// sapiens frequencies and generator, from seed 42, in upper case, then a
// HashMap of the counts of every substring of length k, built in full for
// k = 1, 2, 3, 4, 6, 12 and 18. It prints the 1- and 2-mers by count, highest
// first and then by name, and the counts of the five fragments. The sequence
// is built by pushing bytes, where the Flux program joins one-character
// strings by halves; the table's keys borrow slices of the sequence, where
// the Flux program's are new Strings; and the entries are sorted with
// sort_by, where the Flux program inserts them into a sorted list one by one.
#![allow(clippy::excessive_precision)]

use std::collections::HashMap;
use std::env;

const HOMO_SAPIENS: &[(u8, f64)] = &[
    (b'A', 0.3029549426680),
    (b'C', 0.1979883004921),
    (b'G', 0.1975473066391),
    (b'T', 0.3015094502008),
];

// Each probability replaced by the running sum, added in order, as fasta does.
fn cumulative(fs: &[(u8, f64)]) -> Vec<(u8, f64)> {
    let mut sum = 0.0;
    fs.iter()
        .map(|&(c, p)| {
            sum += p;
            (c, sum)
        })
        .collect()
}

fn pick(fs: &[(u8, f64)], r: f64) -> u8 {
    for &(c, p) in fs {
        if r < p {
            return c;
        }
    }
    fs[fs.len() - 1].0
}

fn sequence(fs: &[(u8, f64)], n: usize) -> Vec<u8> {
    let mut seed: i64 = 42;
    let mut seq = Vec::with_capacity(n);
    for _ in 0..n {
        seed = (seed * 3877 + 29573) % 139968;
        seq.push(pick(fs, seed as f64 / 139968.0));
    }
    seq
}

fn frequencies(seq: &[u8], k: usize) -> HashMap<&[u8], usize> {
    let mut table = HashMap::new();
    for key in seq.windows(k) {
        *table.entry(key).or_insert(0) += 1;
    }
    table
}

fn sorted_counts(seq: &[u8], k: usize) {
    let table = frequencies(seq, k);
    let mut entries: Vec<(&[u8], usize)> = table.into_iter().collect();
    // Higher count first; on a tie, the name first in byte order.
    entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    for (key, c) in entries {
        println!("{} {c}", String::from_utf8_lossy(key));
    }
}

fn count_of(seq: &[u8], fragment: &str) {
    let table = frequencies(seq, fragment.len());
    let c = table.get(fragment.as_bytes()).copied().unwrap_or(0);
    println!("{c} {fragment}");
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(10000);
    let seq = sequence(&cumulative(HOMO_SAPIENS), n);
    sorted_counts(&seq, 1);
    sorted_counts(&seq, 2);
    count_of(&seq, "GGT");
    count_of(&seq, "GGTA");
    count_of(&seq, "GGTATT");
    count_of(&seq, "GGTATTTTAATT");
    count_of(&seq, "GGTATTTTAATTTATAGT");
}
