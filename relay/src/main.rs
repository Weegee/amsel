// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the relay until a signal ends it. It keeps no record of anything.

use std::ffi::OsString;
use std::ops::RangeInclusive;
use std::process::ExitCode;
use std::time::Duration;

use amsel_relay::{PORT, Server};

const HELP: &str = "\
Usage: amsel-relay [OPTIONS]

Tell Amsel from where a guest calls, so that both reach each other through
their routers. Picture and sound do not pass this relay, and it stores nothing.

Examples
  Use UDP port 3478 for programs and 40000 to 40099 for guests:
    amsel-relay
  Start a call which uses it:
    amsel call --page=URL --relay=relay.example.org

Options
  -P, --port=PORT        Listen on this UDP port for programs (default: 3478)
  -g, --guests=FROM-TO   Use these UDP ports for guests, one for each call
                         (default: 40000-40099)
  -h, --help             Show this help
  -V, --version          Show the version";

enum Task {
    Serve(u16, RangeInclusive<u16>),
    Say(String),
}

fn range(text: &str) -> Option<RangeInclusive<u16>> {
    let (from, to) = text.split_once('-')?;
    let (from, to) = (from.parse().ok()?, to.parse().ok()?);
    (1024 <= from && from <= to).then_some(from..=to)
}

fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Task, String> {
    use lexopt::prelude::*;
    let (mut port, mut guests) = (PORT, 40000..=40099);
    let mut parser = lexopt::Parser::from_args(args);
    let value =
        |parser: &mut lexopt::Parser| parser.value().and_then(|v| v.string()).map_err(|e| e.to_string());
    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        match arg {
            Short('P') | Long("port") => {
                let text = value(&mut parser)?;
                port = text
                    .parse()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or(format!("--port needs a number from 1 to 65535, not “{text}”."))?;
            }
            Short('g') | Long("guests") => {
                let text = value(&mut parser)?;
                guests = range(&text).ok_or(format!(
                    "--guests needs two ports from 1024 on, such as 40000-40099, not “{text}”."
                ))?;
            }
            Short('h') | Long("help") => return Ok(Task::Say(HELP.into())),
            Short('V') | Long("version") => {
                return Ok(Task::Say(format!("amsel-relay {}", env!("CARGO_PKG_VERSION"))));
            }
            other => return Err(other.unexpected().to_string()),
        }
    }
    if guests.contains(&port) {
        return Err(format!("--port={port} is one of the ports for guests."));
    }
    Ok(Task::Serve(port, guests))
}

fn main() -> ExitCode {
    let (port, guests) = match arguments(std::env::args_os().skip(1)) {
        Ok(Task::Serve(port, guests)) => (port, guests),
        Ok(Task::Say(text)) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Err(what) => {
            eprintln!("amsel-relay: error: {what}\n“amsel-relay --help” lists the options.");
            return ExitCode::from(2);
        }
    };
    let failed = |e: std::io::Error| {
        eprintln!("amsel-relay: error: UDP port {port} cannot be used: {e}");
        ExitCode::FAILURE
    };
    let mut server = match Server::new(port, guests.clone()) {
        Ok(server) => server,
        Err(e) => return failed(e),
    };
    eprintln!("Waiting on UDP port {port}, guests on {} to {}. Ctrl+C stops.", guests.start(), guests.end());
    loop {
        if let Err(e) = server.serve(Duration::from_secs(10)) {
            return failed(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Task, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn options_are_understood() {
        assert!(matches!(parse(&[]), Ok(Task::Serve(PORT, g)) if g == (40000..=40099)));
        assert!(
            matches!(parse(&["-P", "5000", "--guests=6000-6000"]), Ok(Task::Serve(5000, g)) if g == (6000..=6000))
        );
        assert!(matches!(parse(&["--help"]), Ok(Task::Say(_))));
        for args in [
            &["--port=0"][..],
            &["--guests=5"],
            &["--guests=9-5000"],
            &["--guests=6000-5000"],
            &["x"],
            &["--port=40000"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }
}
