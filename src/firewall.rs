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

use amsel_core::Place;
use amsel_firewall::firewalld::{Firewalld, System};
use amsel_firewall::ufw::Ufw;
use amsel_firewall::{PORT, RANGES, Scope, within};
use gettextrs::gettext;

use crate::{PROG, complain, fill, note, out, refused, sandbox, style, without_secret};

/// How far the rule was set to let guests in, for systems where only root may read the rules.
const ALLOWED: &str = "firewall-allowed";
/// The person does not want to be asked before every call.
pub const LATER: &str = "firewall-later";

/// A firewall which runs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: &'static str,
    /// None if only root can tell.
    pub scope: Option<Scope>,
    /// The scope is what Amsel has set once. Only root can tell whether it is still so.
    pub assumed: bool,
    /// Of the call.
    pub port: u16,
}

impl Found {
    /// Whether the rule of Amsel is for the port of this call.
    pub fn is_usual(&self) -> bool {
        self.port == PORT
    }
}

/// The addresses of this computer in home networks.
fn own() -> Vec<IpAddr> {
    let place = Place::find(&[]);
    let home = |ip: &IpAddr| matches!(ip, IpAddr::V4(ip) if ip.is_private());
    place.outward.into_iter().chain(place.near).filter(home).collect()
}

/// The firewalls which run here and which Amsel knows, and how far they let calls in to this port.
fn look(port: u16) -> Vec<Found> {
    let own = own();
    let (ufw, firewalld) = (Ufw(Path::new("/")), Firewalld(&System));
    let mut found = Vec::new();
    if ufw.active() {
        found.push(Found { name: "ufw", scope: ufw.scope(&own, port), assumed: false, port });
    }
    if firewalld.active() {
        found.push(Found { name: "firewalld", scope: firewalld.scope(&own, port), assumed: false, port });
    }
    if port == PORT {
        let kept = allowed();
        found.iter_mut().for_each(|f| assume(f, kept));
    }
    found
}

/// What was set once stands in for rules which cannot be read.
fn assume(found: &mut Found, kept: Option<Scope>) {
    if found.scope.is_none() && kept.is_some() {
        (found.scope, found.assumed) = (kept, true);
    }
}

fn allowed() -> Option<Scope> {
    let word = std::fs::read_to_string(sandbox::state_dir()?.join(ALLOWED)).ok()?;
    [Scope::Home, Scope::Everywhere].into_iter().find(|scope| scope.word() == word.trim())
}

/// The one which keeps guests out of this port, or probably does. One which is only assumed to let
/// them in comes back as well: if nobody gets in, it is the first to be doubted.
pub fn in_the_way(port: u16) -> Option<Found> {
    let port = if port == 0 { PORT } else { port };
    let shut = |f: &Found| f.assumed || f.scope.is_none_or(|scope| scope == Scope::Nowhere);
    let found = look(port).into_iter().filter(shut).min_by_key(|f| f.assumed);
    if let Some(f) = found.as_ref().filter(|f| !f.assumed) {
        let scope = f.scope.map_or("unknown", Scope::word);
        tracing::warn!(target: "amsel::app", firewall = f.name, reason = scope, "firewall.found");
    }
    found
}

/// What a call without a window says of it: nobody is there to be asked.
pub fn warning(found: Found) -> String {
    if found.port != PORT {
        // The rule of Amsel is for its usual port alone.
        let text = match found.scope {
            Some(_) => gettext(
                "The firewall of this computer ({}) keeps guests out of UDP port {}. This lets them in: {}",
            ),
            None => gettext(
                "The firewall of this computer ({}) probably keeps guests out of UDP port {}. This lets them in: {}",
            ),
        };
        let command = by_hand(found.name, &own(), false, found.port);
        return fill(text, &[found.name, &found.port.to_string(), &command]);
    }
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

fn remember(name: &str, what: Option<&str>) {
    let Some(folder) = sandbox::state_dir() else { return };
    let _ = match what {
        Some(what) => std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(folder.join(name), format!("{what}\n"))),
        None => std::fs::remove_file(folder.join(name)),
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
    let found = look(PORT);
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
            Some(Scope::Home) if f.assumed => {
                ("○", gettext("{} probably lets guests in from home networks; only root may read its rules"))
            }
            Some(Scope::Everywhere) if f.assumed => {
                ("○", gettext("{} probably lets guests in from everywhere; only root may read its rules"))
            }
            Some(Scope::Home) => ("●", gettext("{} lets guests in from home networks")),
            Some(Scope::Everywhere) => ("●", gettext("{} lets guests in from everywhere")),
        };
        out(&format!("{}{sign} {}{}", s.bold, fill(text, &[f.name]), s.off));
        if f.assumed {
            row(ALLOW, &gettext("Set the rule again if guests do not get in"));
        }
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

/// What sets the rule by hand, for the home networks of this computer or for everybody.
fn by_hand(name: &str, own: &[IpAddr], internet: bool, port: u16) -> String {
    let mut home: Vec<&str> =
        RANGES.into_iter().filter(|range| own.iter().any(|ip| within(*ip, range))).collect();
    if home.is_empty() {
        home.push("192.168.0.0/16");
    }
    if name == "ufw" {
        let from = if internet { vec!["any"] } else { home };
        let rule = |from: &str| format!("sudo ufw allow in proto udp from {from} to any port {port}");
        return from.into_iter().map(rule).collect::<Vec<_>>().join(" && ");
    }
    let rules = match internet {
        true => format!("--add-port={port}/udp"),
        false => {
            let rule = |from: &str| {
                let rule = "rule family=ipv4 source address=";
                format!("--add-rich-rule='{rule}{from} port port={port} protocol=udp accept'")
            };
            home.into_iter().map(rule).collect::<Vec<_>>().join(" ")
        }
    };
    format!("sudo firewall-cmd --permanent {rules} && sudo firewall-cmd --reload")
}

fn change(action: &Action) -> ExitCode {
    let allow = matches!(action, Action::Allow { .. });
    let found = look(PORT);
    let Some(first) = found.first() else {
        out(&gettext("Neither ufw nor firewalld is active, so nothing was changed."));
        return ExitCode::SUCCESS;
    };
    let Some(helper) = helper() else {
        let internet = matches!(action, Action::Allow { internet: true });
        let command = by_hand(first.name, &own(), internet, PORT);
        let help = match allow {
            true => fill(gettext("Install Amsel as a package, or set the rule yourself: {}"), &[&command]),
            false => String::new(),
        };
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
    remember(
        ALLOWED,
        allow.then(|| if word == "allow" { Scope::Home.word() } else { Scope::Everywhere.word() }),
    );
    remember(LATER, (!allow).then_some("1"));
    let shut = |f: &&Found| !f.assumed && f.scope == Some(Scope::Nowhere);
    if let Some(still) = look(PORT).iter().find(shut).filter(|_| allow) {
        complain(
            &fill(gettext("The rule is there, but {} still keeps guests out."), &[still.name]),
            &gettext("Probably a rule of your own turns them away first."),
        );
        return ExitCode::FAILURE;
    }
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

    #[test]
    fn the_rule_by_hand_fits_the_network_and_the_wish() {
        let own = |ip: &str| vec![ip.parse::<IpAddr>().unwrap()];
        let ufw =
            |from: &str, port: u16| format!("sudo ufw allow in proto udp from {from} to any port {port}");
        assert_eq!(by_hand("ufw", &own("10.1.2.3"), false, PORT), ufw("10.0.0.0/8", PORT));
        assert_eq!(by_hand("ufw", &own("172.20.0.2"), false, 40000), ufw("172.16.0.0/12", 40000));
        assert_eq!(by_hand("ufw", &own("10.1.2.3"), true, PORT), ufw("any", PORT));
        assert_eq!(by_hand("ufw", &[], false, PORT), ufw("192.168.0.0/16", PORT));
        let two = [own("10.1.2.3"), own("192.168.1.2")].concat();
        assert_eq!(by_hand("ufw", &two, false, 1).matches(" && ").count(), 1);
        let command = by_hand("firewalld", &two, false, PORT);
        assert!(command.contains("address=10.0.0.0/8 port port=27843 protocol=udp accept'"), "{command}");
        assert_eq!(command.matches("--add-rich-rule=").count(), 2);
        assert!(by_hand("firewalld", &two, true, PORT).contains(" --add-port=27843/udp "));
    }

    /// What was set once is no proof: rules can be reset, and then only root can tell.
    #[test]
    fn what_was_set_once_is_told_as_probable() {
        let look = |scope, kept| {
            let mut found = Found { name: "ufw", scope, assumed: false, port: PORT };
            assume(&mut found, kept);
            (found.scope, found.assumed)
        };
        assert_eq!(look(None, Some(Scope::Everywhere)), (Some(Scope::Everywhere), true));
        assert_eq!(look(None, None), (None, false));
        assert_eq!(look(Some(Scope::Nowhere), Some(Scope::Home)), (Some(Scope::Nowhere), false));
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
