// SPDX-License-Identifier: GPL-3.0-or-later
//! Speaks to the relays of the meeting place (`amsel_core::meet`) for a call. The program forbids
//! itself TCP, so a process of its own does it, as for notifications (post.rs): started before that
//! and locked down to HTTPS. It only learns the name under which the guest is awaited; what a guest
//! leaves there is sealed, and only the program can open it.
//!
//! Over the pipes goes the name in one line, and back a line for everything a guest has left.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Command, ExitCode, Stdio};

use amsel_core::meet::{self, Group, Line, Order};
use amsel_core::net::mailbox;
use anyhow::{Context, Result};

use crate::sandbox;

/// The first argument with which the program starts this process of itself.
pub const COMMAND: &str = "meet";

/// The name of the meeting place: 16 bytes in hexadecimal.
const NAME: usize = 32;

/// Only before `sandbox::calls`, which forbids to start anything. Nothing is asked before the call
/// gives an order.
pub fn start() -> Result<Line> {
    // The very same program, even if an update has replaced its file since.
    let mut command = Command::new("/proc/self/exe");
    command.arg(COMMAND).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut process = command.spawn()?;
    let mut orders = process.stdin.take().context("pipe")?;
    let answers = BufReader::new(process.stdout.take().context("pipe")?);
    let (post, heard) = mailbox()?;
    std::thread::spawn(move || {
        for line in answers.lines().map_while(Result::ok) {
            if meet::read(&line).is_some_and(|said| !post.send(said)) {
                break;
            }
        }
        let _ = process.wait();
    });
    // The process ends when nobody can ask it any more. A program for the desktop makes the link and
    // is never the guest.
    let order = move |order| {
        if let Order::Listen(topic) = order {
            let _ = writeln!(orders, "{topic}").and_then(|()| orders.flush());
        }
    };
    Ok(Line::new(Box::new(order), heard))
}

/// The process itself.
pub fn run() -> ExitCode {
    // Read before the files are locked away.
    let roots = meet::roots();
    // As for a call, a kernel without Landlock protects less; the program tells the user.
    sandbox::sender(meet::PORT);
    if sandbox::calls().is_err() {
        return ExitCode::FAILURE;
    }
    let mut input = BufReader::new(io::stdin());
    let mut line = String::new();
    // Without a line the call has found another way, or is over.
    if !matches!((&mut input).take(NAME as u64 + 1).read_line(&mut line), Ok(n) if n > 0) {
        return ExitCode::SUCCESS;
    }
    let Some(topic) = name(&line) else { return ExitCode::FAILURE };
    let Ok((post, heard)) = mailbox() else { return ExitCode::FAILURE };
    let group = Group::default();
    group.listen(roots, topic, &post);
    std::thread::spawn(move || {
        while let Some(said) = heard.next() {
            let mut output = io::stdout().lock();
            if writeln!(output, "{}", meet::write(&said)).and_then(|()| output.flush()).is_err() {
                break;
            }
        }
    });
    // Until the program closes its end.
    let _ = io::copy(&mut input, &mut io::sink());
    ExitCode::SUCCESS
}

/// The name of a meeting place out of its line. Nothing else gets into a question to a relay.
fn name(line: &str) -> Option<&str> {
    let name = line.strip_suffix('\n')?;
    let digit = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    (name.len() == NAME && name.bytes().all(digit)).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_name_gets_into_a_question() {
        assert_eq!(name("0123456789abcdef0123456789abcdef\n"), Some("0123456789abcdef0123456789abcdef"));
        for wrong in ["", "\n", "0123456789abcdef0123456789abcdef", "0123456789abcdef0123456789abcd\"]\n"] {
            assert_eq!(name(wrong), None, "{wrong:?}");
        }
    }
}
