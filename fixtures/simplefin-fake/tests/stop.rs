//! The binary stops cleanly on both signals that ask it to.
#![cfg(unix)]
// The helper below sits outside clippy's "inside a test" allowance for `unwrap`.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// Starts the fake Bridge, sends it `signal`, and returns its exit code: `None` if the signal killed it.
fn exit_code_after(signal: &str) -> Option<i32> {
    let mut bridge = Command::new(env!("CARGO_BIN_EXE_simplefin-fake"))
        .args(["--listen", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Its first line comes out once it's running. The pipe stays open until it has stopped.
    let mut out = BufReader::new(bridge.stdout.take().unwrap());
    out.read_line(&mut String::new()).unwrap();
    let sent = Command::new("kill")
        .args([signal, &bridge.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
    bridge.wait().unwrap().code()
}

/// In a container it is process 1, which a SIGTERM it doesn't handle never reaches, so `docker stop` would wait 10 s.
#[test]
fn stops_on_sigterm_from_docker_stop() {
    assert_eq!(exit_code_after("-TERM"), Some(0));
}

#[test]
fn stops_on_ctrl_c() {
    assert_eq!(exit_code_after("-INT"), Some(0));
}
