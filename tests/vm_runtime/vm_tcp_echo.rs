//! VM TCP echo integration test (proposal 0174 Phase 1b-vi-e).
//!
//! Runs a complete loopback echo: listener fiber accepts one connection,
//! echoes the payload back; client fiber connects, writes, reads reply.
//! Both run concurrently via `Async.both` on the fiber scheduler.

use crate::support::flux_runner;
use flux_runner::scratch::free_port;
use std::time::Duration;

fn run_source(source: &str, tag: &str) -> (String, String, bool, Duration) {
    let ran = flux_runner::flux_source(source, tag).timeout(Duration::from_secs(60)).run();
    assert!(!ran.timed_out, "{}", flux_runner::timed_out_message(&ran.stdout, &ran.stderr));
    (ran.stdout, ran.stderr, ran.success, ran.elapsed)
}

/// Outgoing connections take their local port from the OS's ephemeral range,
/// so a port picked there can be gone by the time the program binds it
/// (KI-141).
#[test]
fn free_port_is_outside_the_ephemeral_range() {
    let first = free_port();
    let second = free_port();
    for port in [first, second] {
        assert!((20000..30000).contains(&port), "port {port} is not in 20000..30000");
    }
    assert_ne!(first, second, "two calls in one process gave the same port");
}

/// Under `cargo test` a binary's tests share one process, so two of them
/// must never draw the same port.
#[test]
fn free_port_gives_each_call_in_a_process_its_own_port_ki300() {
    let ports: Vec<u16> = (0..1000).map(|_| free_port()).collect();
    let distinct: std::collections::HashSet<u16> = ports.iter().copied().collect();
    assert_eq!(distinct.len(), ports.len(), "1000 calls gave only {} ports", distinct.len());
}

#[test]
fn tcp_loopback_echo_round_trips() {
    let port = free_port();
    let source = format!(
        r#"
import Flow.Async exposing (..)
import Flow.Tcp exposing (..)

fn server() -> Unit with Async {{
    let l = listen("127.0.0.1", {port})
    let conn = accept(l)
    let msg = read(conn, 1024)
    let _w = write_all(conn, msg)
    close(conn)
}}

fn client() -> String with Async {{
    let conn = connect("127.0.0.1", {port})
    let _w = write_all(conn, "hello")
    let reply = read(conn, 1024)
    close(conn)
    reply
}}

fn body() -> String with Async {{
    let pair = both(server, client)
    pair.1
}}

fn main() with IO {{
    let reply = run_async(body)
    print(reply)
}}
"#
    );
    let (stdout, stderr, success, _elapsed) = run_source(&source, "echo");
    assert!(success, "tcp echo must succeed:\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.trim() == "\"hello\"", "expected '\"hello\"', got:\n{stdout}");
}

#[test]
fn tcp_listen_accept_close() {
    let port = free_port();
    let source = format!(
        r#"
import Flow.Async exposing (..)
import Flow.Tcp exposing (..)

fn server() -> Unit with Async {{
    let l = listen("127.0.0.1", {port})
    let conn = accept(l)
    close(conn)
}}

fn client() -> Unit with Async {{
    let conn = connect("127.0.0.1", {port})
    close(conn)
}}

fn body() -> Unit with Async {{
    let _ = both(server, client)
}}

fn main() with IO {{
    let _ = run_async(body)
    print("ok")
}}
"#
    );
    let (stdout, stderr, success, _elapsed) = run_source(&source, "accept_close");
    assert!(success, "tcp listen/accept/close must succeed:\nstdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.trim() == "\"ok\"", "expected '\"ok\"', got:\n{stdout}");
}
