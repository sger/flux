// Port of benchmarks/flux/chameneos.flx: creatures ask a mall for meetings,
// the mall pairs two requests and both creatures take the complement of their
// colours; after n meetings the mall turns every request away and each
// creature reports how many meetings it had. Prints the complement table, then
// the total meetings of a game of 3 creatures and of a game of 10. The Flux
// program runs the mall and the creatures as fibers on one worker; this port
// runs each as an OS thread, with `std::sync::mpsc` channels of the same
// capacities (requests 0, each reply 1, done one per creature), so the order
// of meetings is up to the OS scheduler. The totals don't depend on it.

use std::env;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

fn complement(a: i64, b: i64) -> i64 {
    if a == b { a } else { 3 - a - b }
}

fn name(c: i64) -> &'static str {
    match c {
        0 => "blue",
        1 => "red",
        _ => "yellow",
    }
}

// A request is id * 4 + colour, and an answer the new colour, or -1 once the
// n meetings are over.
fn mall(req: &Receiver<i64>, replies: &[SyncSender<i64>], n: i64) {
    let creatures = replies.len();
    let mut left = n;
    let mut stopped = 0;
    let mut waiting: Option<i64> = None;
    while stopped < creatures {
        let Ok(r) = req.recv() else { return };
        if left == 0 {
            replies[(r / 4) as usize].send(-1).expect("creature hung up");
            stopped += 1;
        } else if let Some(w) = waiting.take() {
            let c = complement(w % 4, r % 4);
            replies[(w / 4) as usize].send(c).expect("creature hung up");
            replies[(r / 4) as usize].send(c).expect("creature hung up");
            left -= 1;
        } else {
            waiting = Some(r);
        }
    }
}

fn creature(
    id: i64,
    colour: i64,
    req: &SyncSender<i64>,
    reply: &Receiver<i64>,
    done: &SyncSender<i64>,
) {
    let mut colour = colour;
    let mut met = 0;
    loop {
        req.send(id * 4 + colour).expect("mall hung up");
        match reply.recv() {
            Ok(c) if c < 0 => break,
            Ok(c) => {
                colour = c;
                met += 1;
            }
            Err(_) => return,
        }
    }
    done.send(met).expect("main hung up");
}

fn game(n: i64, colours: &[i64]) -> i64 {
    let (req_tx, req_rx) = sync_channel::<i64>(0);
    let (done_tx, done_rx) = sync_channel::<i64>(colours.len());
    let mut replies = Vec::with_capacity(colours.len());
    let mut threads = Vec::with_capacity(colours.len() + 1);
    for (id, &colour) in colours.iter().enumerate() {
        let (reply_tx, reply_rx) = sync_channel::<i64>(1);
        replies.push(reply_tx);
        let req = req_tx.clone();
        let done = done_tx.clone();
        threads.push(thread::spawn(move || creature(id as i64, colour, &req, &reply_rx, &done)));
    }
    threads.push(thread::spawn(move || mall(&req_rx, &replies, n)));
    let total = (0..colours.len()).map(|_| done_rx.recv().expect("creature hung up")).sum();
    for t in threads {
        t.join().expect("thread panicked");
    }
    total
}

fn main() {
    let n = env::args().nth(1).and_then(|value| value.parse::<i64>().ok()).unwrap_or(600);
    for a in 0..3 {
        for b in 0..3 {
            println!("{} + {} -> {}", name(a), name(b), name(complement(a, b)));
        }
    }
    println!("{}", game(n, &[0, 1, 2]));
    println!("{}", game(n, &[0, 1, 2, 1, 2, 0, 1, 2, 1, 0]));
}
