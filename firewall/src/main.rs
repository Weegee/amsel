// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of Amsel which runs as root, started by pkexec after the password. It takes one of four
//! words and nothing else: no port, no address, no text. Everything it does is fixed in the library.
//! Exit: 0 done, 1 a firewall refused, 2 wrong usage, 3 neither ufw nor firewalld is active.

use std::path::Path;
use std::process::ExitCode;

use amsel_firewall::firewalld::{Firewalld, System};
use amsel_firewall::ufw::Ufw;
use amsel_firewall::{PORT, Scope};

fn main() -> ExitCode {
    let words: Vec<_> = std::env::args_os().skip(1).take(2).collect();
    let word = match &words[..] {
        [word] => word.to_str().unwrap_or_default(),
        _ => "",
    };
    if !matches!(word, "allow" | "allow-internet" | "remove" | "status") {
        eprintln!(
            "Usage: amsel-firewall allow|allow-internet|remove|status\n“amsel firewall” starts this for you."
        );
        return ExitCode::from(2);
    }
    if !rustix::process::geteuid().is_root() {
        eprintln!("amsel-firewall: error: only root may do this. “amsel firewall” asks for the password.");
        return ExitCode::from(2);
    }
    let (ufw, firewalld) = (Ufw(Path::new("/")), Firewalld(&System));
    let mut done: Vec<(&str, Result<Option<Scope>, String>)> = Vec::new();
    if ufw.active() {
        let result = match word {
            "status" => Ok(ufw.scope(&[], PORT)),
            "remove" => ufw.remove().map(|()| None),
            _ => ufw.allow(word == "allow-internet").map(|()| None),
        };
        done.push(("ufw", result));
    }
    if firewalld.active() {
        let result = match word {
            "status" => Ok(firewalld.scope(&[], PORT)),
            "remove" => firewalld.remove().map(|()| None),
            _ => firewalld.allow(word == "allow-internet").map(|()| None),
        };
        done.push(("firewalld", result));
    }
    if done.is_empty() {
        eprintln!("amsel-firewall: neither ufw nor firewalld is active, so nothing was changed.");
        return ExitCode::from(3);
    }
    let mut code = ExitCode::SUCCESS;
    for (name, result) in done {
        match result {
            Ok(scope) if word == "status" => println!("{name} {}", scope.map_or("unknown", Scope::word)),
            Ok(_) => {}
            Err(why) => {
                eprintln!("amsel-firewall: error: {why}");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}
