// SPDX-License-Identifier: GPL-3.0-or-later
//! `amsel firewall`: whether the firewall of this computer lets guests in, and the one rule which
//! does. Looking needs no root. Changing it is left to the helper `amsel-firewall`, which pkexec
//! starts after the password, see firewall/src/main.rs.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, IsTerminal, Write};
use std::net::IpAddr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, ExitCode, Stdio};

use amsel_core::place::Place;
use amsel_firewall::firewalld::{Firewalld, System};
use amsel_firewall::ufw::Ufw;
use amsel_firewall::{PORT, Scope};
use gettextrs::gettext;

use crate::{PROG, complain, fill, note, out, refused, sandbox, style, without_secret};

/// The rule was set, for systems where only root may read the rules.
const ALLOWED: &str = "firewall-allowed";
/// The person does not want to be asked before every call.
pub const LATER: &str = "firewall-later";

/// A firewall which runs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: &'static str,
    /// None if only root can tell.
    pub scope: Option<Scope>,
}

/// The firewalls which run here and which Amsel knows.
fn look() -> Vec<Found> {
    let place = Place::find(&[]);
    let home = |ip: &IpAddr| matches!(ip, IpAddr::V4(ip) if ip.is_private());
    let own: Vec<IpAddr> = place.outward.into_iter().chain(place.near).filter(home).collect();
    let (ufw, firewalld) = (Ufw(Path::new("/")), Firewalld(&System));
    let mut found = Vec::new();
    if ufw.active() {
        found.push(Found { name: "ufw", scope: ufw.scope(&own) });
    }
    if firewalld.active() {
        found.push(Found { name: "firewalld", scope: firewalld.scope(&own) });
    }
    if remembered(ALLOWED) {
        found.iter_mut().for_each(|f| f.scope = f.scope.or(Some(Scope::Home)));
    }
    found
}

/// The one which keeps guests out, or probably does.
pub fn in_the_way() -> Option<Found> {
    let found = look().into_iter().find(|f| f.scope.is_none_or(|scope| scope == Scope::Nowhere));
    if let Some(f) = &found {
        let scope = f.scope.map_or("unknown", Scope::word);
        tracing::warn!(target: "amsel::app", firewall = f.name, reason = scope, "firewall.found");
    }
    found
}

/// What a call without a window says of it: nobody is there to be asked.
pub fn warning(found: Found) -> String {
    let text = match found.scope {
        Some(_) => gettext(
            "The firewall of this computer ({}) keeps guests out. “amsel firewall allow” lets them in.",
        ),
        None => gettext(
            "The firewall of this computer ({}) probably keeps guests out. “amsel firewall allow” lets them in.",
        ),
    };
    fill(text, &[found.name])
}

pub fn remembered(name: &str) -> bool {
    sandbox::state_dir().is_some_and(|folder| folder.join(name).exists())
}

fn remember(name: &str, there: bool) {
    let Some(folder) = sandbox::state_dir() else { return };
    let _ = match there {
        true => std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(folder.join(name), b"1\n")),
        false => std::fs::remove_file(folder.join(name)),
    };
}

/// The installed helper. Only one which nobody but root can replace: the person gives a password for it.
pub fn helper() -> Option<PathBuf> {
    let beside = || Some(std::env::current_exe().ok()?.parent()?.parent()?.join("lib/amsel/amsel-firewall"));
    let places = [beside(), Some("/usr/lib/amsel/amsel-firewall".into())];
    places.into_iter().flatten().filter_map(|file| file.canonicalize().ok()).find(|file| {
        file.ancestors().all(|part| part.metadata().is_ok_and(|m| m.uid() == 0 && m.mode() & 0o022 == 0))
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Status,
    Allow { internet: bool },
    Remove,
    Help,
}

pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Action, String> {
    use lexopt::prelude::*;
    let (mut action, mut internet) = (None, false);
    let mut parser = lexopt::Parser::from_args(args);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('h') | Long("help") => return Ok(Action::Help),
            Long("internet") if action == Some("allow") => internet = true,
            Value(word) if action.is_none() => {
                action = ["status", "allow", "remove"].into_iter().find(|known| word == *known);
                if action.is_none() {
                    let word = without_secret(&word.to_string_lossy());
                    return Err(fill(gettext("There is no command “{}”."), &[&format!("firewall {word}")]));
                }
            }
            other => return Err(refused(other.unexpected())),
        }
    }
    Ok(match action {
        Some("allow") => Action::Allow { internet },
        Some("remove") => Action::Remove,
        _ => Action::Status,
    })
}

const ALLOW: &str = "amsel firewall allow";
const ALLOW_INTERNET: &str = "amsel firewall allow --internet";
const REMOVE: &str = "amsel firewall remove";

fn row(command: &str, what: &str) {
    let s = style(std::io::stdout().is_terminal());
    out(&format!("  {}{command:<32}{} {what}", s.code, s.off));
}

fn help() {
    let s = style(std::io::stdout().is_terminal());
    let command = "[status|allow|remove]";
    out(&format!("{} {}{PROG} firewall {command}{}\n", gettext("Usage:"), s.code, s.off));
    out(&gettext("Let guests through the firewall of this computer, for ufw and firewalld."));
    out(&fill(gettext("The rule stays and opens UDP port {} alone."), &[&PORT.to_string()]));
    out(&format!("\n{}{}{}", s.bold, gettext("Commands"), s.off));
    row("amsel firewall", &gettext("Show whether guests get in"));
    row(ALLOW, &gettext("Let guests in from home networks"));
    row(ALLOW_INTERNET, &gettext("Let guests in from the internet as well"));
    row(REMOVE, &gettext("Remove the rule of Amsel again"));
    out(&format!("\n{}", gettext("The system asks for your password before anything changes.")));
}

fn status() -> ExitCode {
    let s = style(std::io::stdout().is_terminal());
    let found = look();
    if found.is_empty() {
        out(&format!("{}● {}{}", s.bold, gettext("Neither ufw nor firewalld is active"), s.off));
        out(&gettext("Amsel cannot see the rules of another firewall, such as your own for nftables."));
        out(&gettext("If guests do not get in, a server of your own helps:"));
        row("amsel relay", &gettext("Show and add your servers"));
        return ExitCode::SUCCESS;
    }
    for f in found {
        let (sign, text) = match f.scope {
            None => ("○", gettext("{} probably keeps guests out; only root may read its rules")),
            Some(Scope::Nowhere) => ("○", gettext("{} keeps guests out")),
            Some(Scope::Home) => ("●", gettext("{} lets guests in from home networks")),
            Some(Scope::Everywhere) => ("●", gettext("{} lets guests in from everywhere")),
        };
        out(&format!("{}{sign} {}{}", s.bold, fill(text, &[f.name]), s.off));
        match f.scope {
            None | Some(Scope::Nowhere) => row(ALLOW, &gettext("Let guests in from home networks")),
            Some(Scope::Home) => {
                row(ALLOW_INTERNET, &gettext("Let guests in from the internet as well"));
                row(REMOVE, &gettext("Remove the rule of Amsel again"));
            }
            Some(Scope::Everywhere) => row(REMOVE, &gettext("Remove the rule of Amsel again")),
        }
    }
    ExitCode::SUCCESS
}

/// What sets the rule by hand where the helper is not installed.
fn by_hand(name: &str) -> String {
    let command = match name {
        "ufw" => format!("sudo ufw allow in proto udp from 192.168.0.0/16 to any port {PORT}"),
        _ => {
            let rule = "rule family=ipv4 source address=192.168.0.0/16 port protocol=udp";
            format!(
                "sudo firewall-cmd --permanent --add-rich-rule='{rule} port={PORT} accept' && sudo firewall-cmd --reload"
            )
        }
    };
    fill(gettext("Install Amsel as a package, or set the rule yourself: {}"), &[&command])
}

fn change(action: &Action) -> ExitCode {
    let allow = matches!(action, Action::Allow { .. });
    let found = look();
    let Some(first) = found.first() else {
        out(&gettext("Neither ufw nor firewalld is active, so nothing was changed."));
        return ExitCode::SUCCESS;
    };
    let Some(helper) = helper() else {
        let help = if allow { by_hand(first.name) } else { String::new() };
        complain(&gettext("The part of Amsel which changes the firewall is not installed."), &help);
        return ExitCode::FAILURE;
    };
    let word = match action {
        Action::Allow { internet: true } => "allow-internet",
        Action::Allow { .. } => "allow",
        _ => "remove",
    };
    let nothing = gettext("The firewall was not changed.");
    let status = Command::new("pkexec").arg(helper).arg(word).stdin(Stdio::inherit()).status();
    match status.map(|status| status.code()) {
        Ok(Some(0)) => {}
        Ok(Some(126)) => {
            complain(&nothing, &gettext("The question for the password was closed."));
            return ExitCode::FAILURE;
        }
        Ok(Some(127)) => {
            complain(&nothing, &gettext("The system did not give its permission."));
            return ExitCode::FAILURE;
        }
        Ok(_) => {
            // The helper has said why.
            complain(&nothing, "");
            return ExitCode::FAILURE;
        }
        Err(_) => {
            complain(&nothing, &gettext("pkexec is missing. Check that the package polkit is installed."));
            return ExitCode::FAILURE;
        }
    }
    remember(ALLOWED, allow);
    remember(LATER, !allow);
    let names = found.iter().map(|f| f.name).collect::<Vec<_>>().join(", ");
    let text = match word {
        "allow" => gettext("{} now lets guests in from home networks, on UDP port {}. This stays."),
        "allow-internet" => gettext("{} now lets guests in from everywhere, on UDP port {}. This stays."),
        _ => gettext("The rule of Amsel is gone from {}, UDP port {}."),
    };
    out(&fill(text, &[&names, &PORT.to_string()]));
    if allow {
        note(&fill(gettext("“{}” takes it back."), &[REMOVE]));
    }
    ExitCode::SUCCESS
}

pub fn run(action: Action) -> ExitCode {
    match action {
        Action::Help => {
            help();
            ExitCode::SUCCESS
        }
        Action::Status => status(),
        action => change(&action),
    }
}

/// Lets a process which has given up the right to do so ask for the rule: a shell, started before,
/// which waits for a line and runs `amsel firewall allow`, three times at most. All that a taken
/// over call can do with it is to have the system ask the person for the password.
pub struct Door(ChildStdin, Option<ChildStdout>);

impl Door {
    pub fn new() -> Option<Door> {
        helper()?;
        let mut shell = Command::new("/bin/sh");
        let script = "for try in 1 2 3; do read -r go || exit; \
                      \"$0\" firewall allow </dev/null >/dev/null 2>&1; echo $?; done";
        shell.args(["-c", script]).arg(std::env::current_exe().ok()?);
        let mut shell = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
        Some(Door(shell.stdin.take()?, shell.stdout.take()))
    }

    /// Tells `answer` after every attempt whether guests get in now.
    pub fn listen(&mut self, answer: impl Fn(bool) + Send + 'static) {
        let Some(told) = self.1.take() else { return };
        std::thread::spawn(move || {
            BufReader::new(told).lines().map_while(Result::ok).for_each(|line| answer(line == "0"));
        });
    }

    /// Whether somebody is there to ask.
    pub fn ask(&mut self) -> bool {
        self.0.write_all(b"allow\n").is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Action, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn commands_are_understood() {
        assert_eq!(parse(&[]), Ok(Action::Status));
        assert_eq!(parse(&["status"]), Ok(Action::Status));
        assert_eq!(parse(&["allow"]), Ok(Action::Allow { internet: false }));
        assert_eq!(parse(&["allow", "--internet"]), Ok(Action::Allow { internet: true }));
        assert_eq!(parse(&["remove"]), Ok(Action::Remove));
        assert_eq!(parse(&["allow", "-h"]), Ok(Action::Help));
        for bad in [&["open"][..], &["remove", "--internet"], &["--internet"], &["allow", "40000"]] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    /// The port and the path are written in files which cannot ask the program for them.
    #[test]
    fn what_the_package_brings_names_the_same_port_and_helper() {
        assert_eq!(PORT, amsel_core::net::PORT);
        let read = |name: &str| {
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(name)).unwrap()
        };
        assert!(read("amsel.ufw").contains(&format!("\nports={PORT}/udp\n")));
        assert!(read("amsel-firewalld.xml").contains(&format!("<port protocol=\"udp\" port=\"{PORT}\"/>")));
        let policy = read("io.github.weegee.amsel.policy");
        for word in ["allow", "allow-internet", "remove", "status"] {
            let line = format!("<annotate key=\"org.freedesktop.policykit.exec.argv1\">{word}</annotate>");
            assert_eq!(policy.matches(&line).count(), 1, "{word}");
        }
        assert_eq!(policy.matches("@LIBDIR@/amsel/amsel-firewall</annotate>").count(), 4);
        assert_eq!(policy.matches(">auth_admin</allow_").count(), 12, "a password every time, never kept");
        assert_eq!(policy.matches("</allow_").count(), 12);
    }
}
