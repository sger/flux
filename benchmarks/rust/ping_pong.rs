// Port of benchmarks/flux/ping_pong.flx: a pinger and a ponger pass a number
// back and forth over two rendezvous channels, n round trips. The pinger sends
// 1..n and sums the answers; the ponger answers each v with v + 1 and counts
// them. The Flux program runs two fibers on one worker; this port runs two OS
// threads (the main thread is the pinger) with `std::sync::mpsc` channels of
// capacity 0, so each handoff is a thread switch the OS schedules. Dropping
// the ping sender stands for closing the channel.

use std::env;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

fn pinger(ping: SyncSender<i64>, pong: &Receiver<i64>, n: i64) -> i64 {
    let mut sum = 0;
    for i in 1..=n {
        ping.send(i).expect("ponger hung up");
        match pong.recv() {
            Ok(v) => sum += v,
            Err(_) => return sum,
        }
    }
    sum
}

fn ponger(ping: &Receiver<i64>, pong: &SyncSender<i64>) -> i64 {
    let mut count = 0;
    while let Ok(v) = ping.recv() {
        pong.send(v + 1).expect("pinger hung up");
        count += 1;
    }
    count
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(1000);
    let (ping_tx, ping_rx) = sync_channel::<i64>(0);
    let (pong_tx, pong_rx) = sync_channel::<i64>(0);
    let other = thread::spawn(move || ponger(&ping_rx, &pong_tx));
    let sum = pinger(ping_tx, &pong_rx, n);
    let count = other.join().expect("ponger panicked");
    println!("{count}");
    println!("{sum}");
}
