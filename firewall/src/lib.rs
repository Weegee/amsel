// SPDX-License-Identifier: GPL-3.0-or-later
//! The rule with which the firewall of this computer lets calls in, for ufw and firewalld: whether
//! it is there, which the program finds out without root, and how the helper sets and removes it.
//! What it says is fixed here: one UDP port, and by default only addresses which are never on the
//! internet. Nothing of it comes from whoever starts the helper.

pub mod firewalld;
pub mod ufw;

use std::net::IpAddr;
use std::process::{Command, Stdio};

/// The same as `amsel_core::net::PORT`, which a test of the program compares.
pub const PORT: u16 = 27843;

/// Where a guest in the same network has its address: private and link-local ones.
pub const RANGES: [&str; 6] =
    ["10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "fe80::/10", "fc00::/7"];

/// From where calls are let in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Scope {
    Nowhere,
    Home,
    Everywhere,
}

impl Scope {
    pub fn word(self) -> &'static str {
        match self {
            Scope::Nowhere => "blocked",
            Scope::Home => "home",
            Scope::Everywhere => "everywhere",
        }
    }
}

/// Whether `ip` lies in `range`, such as 10.0.0.0/8.
pub fn within(ip: IpAddr, range: &str) -> bool {
    let (base, length) = match range.split_once('/') {
        Some((base, length)) => (base, length.parse::<u32>().ok()),
        None => (range, Some(128)),
    };
    let (Ok(base), Some(length)) = (base.parse::<IpAddr>(), length) else { return false };
    match (ip, base) {
        (IpAddr::V4(ip), IpAddr::V4(base)) => {
            let mask = u32::MAX.checked_shl(32 - length.min(32)).unwrap_or(0);
            u32::from(ip) & mask == u32::from(base) & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(base)) => {
            let mask = u128::MAX.checked_shl(128 - length.min(128)).unwrap_or(0);
            u128::from(ip) & mask == u128::from(base) & mask
        }
        _ => false,
    }
}

/// Whether every address of `inner` is in `outer`, both ranges or single addresses.
fn holds(outer: &str, inner: &str) -> bool {
    let length =
        |range: &str| range.split_once('/').map_or(Some(128), |(_, length)| length.parse::<u32>().ok());
    let Ok(base) = inner.split_once('/').map_or(inner, |(base, _)| base).parse::<IpAddr>() else {
        return false;
    };
    within(base, outer) && matches!((length(outer), length(inner)), (Some(o), Some(i)) if o <= i)
}

/// How far calls get in, when they are let in from these ranges. With `own`, the addresses of this
/// computer in home networks, it is enough that the networks they belong to are among them.
fn scope<'a>(from: impl Iterator<Item = &'a str> + Clone, own: &[IpAddr]) -> Scope {
    let all = if own.is_empty() {
        RANGES.iter().filter(|r| !r.contains(':')).all(|r| from.clone().any(|f| f == *r))
    } else {
        own.iter().all(|ip| from.clone().any(|f| within(*ip, f)))
    };
    if all { Scope::Home } else { Scope::Nowhere }
}

/// Starts a program of the system with fixed words, no shell and nothing of the caller's
/// environment. Gives what it prints, or what it says went wrong.
fn system(program: &str, arguments: &[&str]) -> Result<String, String> {
    let done = Command::new(program)
        .args(arguments)
        .env_clear()
        .env("PATH", "/usr/bin:/usr/sbin:/bin:/sbin")
        .env("LC_ALL", "C.UTF-8")
        .current_dir("/")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if done.status.success() {
        return Ok(String::from_utf8_lossy(&done.stdout).into_owned());
    }
    Err(format!("{program}: {}", String::from_utf8_lossy(&done.stderr).trim()))
}

/// The first of these files which is there.
fn installed(places: &[&'static str]) -> Option<&'static str> {
    places.iter().copied().find(|place| std::path::Path::new(place).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_which_are_never_on_the_internet_are_let_in() {
        let inside = |ip: &str| RANGES.iter().any(|range| within(ip.parse().unwrap(), range));
        for ip in [
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.178.20",
            "169.254.9.9",
            "fe80::1",
            "fd12::1",
        ] {
            assert!(inside(ip), "{ip}");
        }
        for ip in
            ["172.32.0.1", "192.169.0.1", "203.0.113.7", "100.64.0.1", "2001:db8::1", "::1", "9.255.255.255"]
        {
            assert!(!inside(ip), "{ip}");
        }
        assert!(
            within("203.0.113.7".parse().unwrap(), "0.0.0.0/0") && within("::1".parse().unwrap(), "::/0")
        );
        assert!(
            !within("10.0.0.1".parse().unwrap(), "::/0") && !within("10.0.0.1".parse().unwrap(), "junk/8")
        );
    }
}
