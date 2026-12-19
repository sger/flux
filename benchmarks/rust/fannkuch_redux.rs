// Port of benchmarks/flux/fannkuch_redux.flx: every permutation of 0..n-1,
// in the reference programs' order, with the prefix flips counted on a copy
// of each permutation. It prints the checksum and the most flips. The Flux
// program's tail-recursive functions are loops here, and its Step value is
// the loop's exit.
use std::env;

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<usize>().ok()).unwrap_or(7);
    let mut perm: Vec<usize> = (0..n).collect();
    let mut count = vec![0usize; n];
    let mut flip = vec![0usize; n];
    let mut r = n;
    let mut odd = false;
    let mut checksum: i64 = 0;
    let mut most: i64 = 0;
    loop {
        while r != 1 {
            count[r - 1] = r;
            r -= 1;
        }

        flip.copy_from_slice(&perm);
        let mut f: i64 = 0;
        loop {
            let k = flip[0];
            if k == 0 {
                break;
            }
            let (mut i, mut j) = (0, k);
            while i < j {
                flip.swap(i, j);
                i += 1;
                j -= 1;
            }
            f += 1;
        }
        checksum = if odd { checksum - f } else { checksum + f };
        if f > most {
            most = f;
        }

        r = 1;
        loop {
            if r == n {
                println!("{checksum}");
                println!("{most}");
                return;
            }
            let first = perm[0];
            for i in 0..r {
                perm[i] = perm[i + 1];
            }
            perm[r] = first;
            count[r] -= 1;
            if count[r] > 0 {
                break;
            }
            r += 1;
        }
        odd = !odd;
    }
}
