// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs the relay until a signal ends it. It keeps no record of anything.

use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use amsel_relay::{PORT, Server};
use gettextrs::{LocaleCategory, gettext};

const PROG: &str = "amsel-relay";

/// The version of Amsel, to which the relay belongs.
fn version() -> &'static str {
    let lines = include_str!("../../Cargo.toml").lines();
    lines.filter_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).next().unwrap_or("unknown")
}

fn translations() {
    // SAFETY: called first in main, before any other thread exists.
    unsafe {
        gettextrs::setlocale(LocaleCategory::LcMessages, "");
        gettextrs::setlocale(LocaleCategory::LcCType, "");
    }
    let beside = || Some(std::env::current_exe().ok()?.parent()?.parent()?.join("share/locale"));
    if let Some(dir) = std::env::var_os("TEXTDOMAINDIR").map(PathBuf::from).or_else(beside) {
        let _ = gettextrs::bindtextdomain("amsel", dir);
    }
    let _ = gettextrs::bind_textdomain_codeset("amsel", "UTF-8");
    let _ = gettextrs::textdomain("amsel");
}

/// Replaces `{}` in a translated text, one argument after the other.
fn fill(text: String, args: &[&str]) -> String {
    args.iter().fold(text, |t, a| t.replacen("{}", a, 1))
}

/// Codes for bold, commands, errors and the end of each, or nothing.
fn style(terminal: bool) -> [&'static str; 4] {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let dumb = std::env::var_os("TERM").is_none_or(|t| t == "dumb");
    if !set("NO_COLOR") && (set("FORCE_COLOR") || (terminal && !dumb)) {
        ["\x1b[1m", "\x1b[36m", "\x1b[31m", "\x1b[0m"]
    } else {
        [""; 4]
    }
}

fn complain(what: &str) {
    let [_, _, bad, off] = style(std::io::stderr().is_terminal());
    eprintln!("{PROG}: {bad}{}{off} {what}", gettext("error:"));
}

fn help() -> String {
    let [bold, code, _, off] = style(std::io::stdout().is_terminal());
    let example = |what: String, command: &str| format!("  {what}\n    {code}{command}{off}");
    let option = |name: &str, what: String| format!("  {code}{name:<22}{off} {what}");
    [
        format!("{} {code}{PROG} [{}]{off}\n", gettext("Usage:"), gettext("OPTIONS")),
        gettext("Tell Amsel from where a guest calls, so that both reach each other through"),
        gettext("their routers. Picture and sound do not pass this relay, and it stores nothing."),
        format!("\n{bold}{}{off}", gettext("Examples")),
        example(gettext("Use UDP port 3478 for programs and 40000 to 40099 for guests:"), PROG),
        example(gettext("Start a call which uses it:"), "amsel call --page=URL --relay=relay.example.org"),
        format!("\n{bold}{}{off}", gettext("Options")),
        option("-P, --port=PORT", gettext("Listen on this UDP port for programs (default: 3478)")),
        option("-g, --guests=FROM-TO", gettext("Use these UDP ports for guests, one for each call")),
        option("", gettext("(default: 40000-40099)")),
        option("-h, --help", gettext("Show this help")),
        option("-V, --version", gettext("Show the version")),
    ]
    .join("\n")
}

/// Says in the user's language what `lexopt` refused.
fn refused(error: lexopt::Error) -> String {
    use lexopt::Error::*;
    match error {
        MissingValue { option: Some(option) } => fill(gettext("The option “{}” needs a value."), &[&option]),
        UnexpectedOption(option) => fill(gettext("There is no option “{}”."), &[&option]),
        UnexpectedArgument(value) => {
            fill(gettext("The argument “{}” is one too many."), &[&value.to_string_lossy()])
        }
        UnexpectedValue { option, .. } => fill(gettext("The option “{}” takes no value."), &[&option]),
        other => fill(gettext("The options cannot be read: {}"), &[&other.to_string()]),
    }
}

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
    let value = |parser: &mut lexopt::Parser| parser.value().and_then(|v| v.string()).map_err(refused);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('P') | Long("port") => {
                let text = value(&mut parser)?;
                let what = || fill(gettext("--port needs a number from 1 to 65535, not “{}”."), &[&text]);
                port = text.parse().ok().filter(|p| *p > 0).ok_or_else(what)?;
            }
            Short('g') | Long("guests") => {
                let text = value(&mut parser)?;
                let what = gettext("--guests needs two ports from 1024 on, such as 40000-40099, not “{}”.");
                guests = range(&text).ok_or_else(|| fill(what, &[&text]))?;
            }
            Short('h') | Long("help") => return Ok(Task::Say(help())),
            Short('V') | Long("version") => {
                return Ok(Task::Say(format!("{PROG} {}", version())));
            }
            other => return Err(refused(other.unexpected())),
        }
    }
    if guests.contains(&port) {
        return Err(fill(gettext("--port={} is one of the ports for guests."), &[&port.to_string()]));
    }
    Ok(Task::Serve(port, guests))
}

fn main() -> ExitCode {
    translations();
    let (port, guests) = match arguments(std::env::args_os().skip(1)) {
        Ok(Task::Serve(port, guests)) => (port, guests),
        Ok(Task::Say(text)) => {
            // A closed pipe ends silently.
            let _ = writeln!(std::io::stdout(), "{text}");
            return ExitCode::SUCCESS;
        }
        Err(what) => {
            complain(&what);
            eprintln!("{}", fill(gettext("“{} --help” lists the options."), &[PROG]));
            return ExitCode::from(2);
        }
    };
    let failed = |e: std::io::Error| {
        let what = gettext("UDP port {} cannot be used: {}");
        complain(&fill(what, &[&port.to_string(), &e.to_string()]));
        ExitCode::FAILURE
    };
    let mut server = match Server::new(port, guests.clone()) {
        Ok(server) => server,
        Err(e) => return failed(e),
    };
    let numbers = [port, *guests.start(), *guests.end()].map(|p| p.to_string());
    let waiting = gettext("Waiting on UDP port {}, guests on {} to {}. Ctrl+C stops.");
    eprintln!("{}", fill(waiting, &numbers.each_ref().map(String::as_str)));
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
    fn the_version_is_the_one_of_amsel() {
        assert!(version().split('.').filter(|n| n.parse::<u32>().is_ok()).count() == 3, "{}", version());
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
