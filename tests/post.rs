// SPDX-License-Identifier: GPL-3.0-or-later
//! The process which sends notifications, as the built program starts it (see src/post.rs).
//! Nothing here reaches a network: the only request is one it must not take.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

#[test]
fn the_program_starts_a_locked_sender() {
    let mut sender = Command::new(env!("CARGO_BIN_EXE_amsel"))
        .arg("post")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut orders = sender.stdin.take().unwrap();
    let mut answers = BufReader::new(sender.stdout.take().unwrap()).lines();
    assert_eq!(answers.next().unwrap().unwrap(), "ready");
    let status = std::fs::read_to_string(format!("/proc/{}/status", sender.id())).unwrap();
    assert!(status.lines().any(|line| line == "Seccomp:\t2"), "{status}");
    writeln!(orders, r#"{{"host":"example.org","path":"/","headers":[],"body":[]}}"#).unwrap();
    assert_eq!(answers.next().unwrap().unwrap(), "refused");
    drop(orders);
    assert!(sender.wait().unwrap().success());
}
