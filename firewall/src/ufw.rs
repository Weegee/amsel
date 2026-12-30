// SPDX-License-Identifier: GPL-3.0-or-later
//! ufw. Its settings are readable for everybody, its rules on some systems only for root.

use std::net::IpAddr;
use std::path::Path;

use crate::{PORT, RANGES, Scope, holds, installed, system};

/// With these comments the rules of Amsel are told from those of the user, which stay untouched.
const HOME: &str = "amsel";
const INTERNET: &str = "amsel-internet";
const ANYWHERE: [&str; 2] = ["0.0.0.0/0", "::/0"];

/// A line of user.rules which begins with “### tuple ###”.
#[derive(Debug, PartialEq, Eq)]
struct Rule {
    /// Otherwise it turns away, and the rules after it do not count for these addresses.
    lets_in: bool,
    from: String,
    comment: String,
}

/// Reads such a line if it is about this port at all addresses of this computer. A rule for a single
/// interface is left out: calls come in by others as well, and which one that is only root may see.
fn read(line: &str, port: u16) -> Option<Rule> {
    let mut words = line.strip_prefix("### tuple ### ")?.split_whitespace();
    let action = words.next()?;
    let [protocol, ports, to, from_port, from] = std::array::from_fn(|_| words.next().unwrap_or_default());
    let (mut inward, mut comment) = (false, String::new());
    for word in words {
        match word.strip_prefix("comment=") {
            Some(hex) => comment = unhex(hex)?,
            None => inward |= word == "in",
        }
    }
    let lets_in = match action.split('_').next()? {
        "allow" | "limit" => true,
        "deny" | "reject" => false,
        _ => return None,
    };
    let good = inward
        && matches!(protocol, "udp" | "any")
        && ports.split(',').any(|ports| covers(ports, port))
        && ANYWHERE.contains(&to)
        && from_port == "any";
    good.then(|| Rule { lets_in, from: from.into(), comment })
}

fn covers(ports: &str, port: u16) -> bool {
    match ports.split_once(':') {
        _ if ports == "any" => true,
        Some((first, last)) => {
            let ends = (first.parse::<u16>(), last.parse::<u16>());
            matches!(ends, (Ok(first), Ok(last)) if (first..=last).contains(&port))
        }
        None => ports.parse() == Ok(port),
    }
}

/// Whether calls from all of this range get in: the first rule about it decides.
fn open(rules: &[Rule], range: &str) -> bool {
    let about = |rule: &&Rule| match rule.lets_in {
        true => holds(&rule.from, range),
        // Turning away a part of it is enough.
        false => holds(&rule.from, range) || holds(range, &rule.from),
    };
    rules.iter().find(about).is_some_and(|rule| rule.lets_in)
}

fn unhex(text: &str) -> Option<String> {
    let bytes =
        text.as_bytes().chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok());
    String::from_utf8(bytes.collect::<Option<_>>()?).ok()
}

/// A value of a file of the form NAME=value, with or without quotes.
fn value(file: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut found =
        text.lines().filter_map(|line| line.trim().strip_prefix(name)?.trim_start().strip_prefix('='));
    Some(found.next_back()?.trim().trim_matches(['"', '\'']).to_lowercase())
}

/// ufw as it is set up below this folder, “/” but in tests.
pub struct Ufw<'a>(pub &'a Path);

impl Ufw<'_> {
    /// Whether it runs and turns away what no rule lets in.
    pub fn active(&self) -> bool {
        value(&self.0.join("etc/ufw/ufw.conf"), "ENABLED").as_deref() == Some("yes")
            && value(&self.0.join("etc/default/ufw"), "DEFAULT_INPUT_POLICY").as_deref() != Some("accept")
    }

    fn ipv6(&self) -> bool {
        value(&self.0.join("etc/default/ufw"), "IPV6").as_deref() == Some("yes")
    }

    /// None if only root may read them.
    fn rules(&self, port: u16) -> Option<Vec<Rule>> {
        let mut text = std::fs::read_to_string(self.0.join("etc/ufw/user.rules")).ok()?;
        text.push('\n');
        text += &std::fs::read_to_string(self.0.join("etc/ufw/user6.rules")).unwrap_or_default();
        Some(text.lines().filter_map(|line| read(line, port)).collect())
    }

    /// How far calls get in to this port. With `own`, the addresses of this computer in home
    /// networks, only the way from those networks counts, otherwise from all of them.
    pub fn scope(&self, own: &[IpAddr], port: u16) -> Option<Scope> {
        let rules = self.rules(port)?;
        let home = match own {
            [] => RANGES.iter().filter(|range| !range.contains(':')).all(|range| open(&rules, range)),
            _ => own.iter().all(|ip| open(&rules, &ip.to_string())),
        };
        Some(match home {
            false => Scope::Nowhere,
            // A single address which the user shuts out leaves the internet open.
            true if rules.iter().any(|rule| rule.lets_in && rule.from == ANYWHERE[0]) => Scope::Everywhere,
            true => Scope::Home,
        })
    }

    /// Adds what is missing. Rules of the user are neither changed nor added again.
    pub fn allow(&self, internet: bool) -> Result<(), String> {
        let rules = self.rules(PORT).ok_or("the rules of ufw cannot be read")?;
        // A new rule comes after those which are there. Turning one of the user around is up to them.
        let shut = |range: &str| rules.iter().any(|rule| !rule.lets_in && holds(&rule.from, range));
        if RANGES.iter().filter(|range| !range.contains(':')).all(|range| shut(range)) {
            return Err("a rule of your own turns calls away first: see “sudo ufw status numbered”".into());
        }
        let there = |from: &str| rules.iter().any(|rule| rule.lets_in && rule.from == from);
        let mut missing: Vec<(&str, &str)> = Vec::new();
        if internet {
            missing.extend(Some(("any", INTERNET)).filter(|_| !there(ANYWHERE[0])));
        } else {
            let wanted = RANGES.iter().filter(|range| self.ipv6() || !range.contains(':'));
            missing.extend(wanted.filter(|range| !there(range)).map(|range| (*range, HOME)));
        }
        for (done, (from, comment)) in missing.iter().enumerate() {
            let added = ufw(&[&["allow"], &words(from)[..], &["comment", comment]].concat());
            if let Err(why) = added {
                // Half a permission would look like a whole one.
                missing[..done].iter().for_each(|(from, _)| drop(delete(from)));
                return Err(why);
            }
        }
        // Whoever asks for the narrow rule does not want the wide one any more.
        if !internet && rules.iter().any(|rule| rule.comment == INTERNET) {
            delete("any")?;
        }
        Ok(())
    }

    /// Removes the rules of Amsel, and no other.
    pub fn remove(&self) -> Result<(), String> {
        let rules = self.rules(PORT).ok_or("the rules of ufw cannot be read")?;
        for range in RANGES {
            if rules.iter().any(|rule| rule.comment == HOME && rule.from == range) {
                delete(range)?;
            }
        }
        if rules.iter().any(|rule| rule.comment == INTERNET && ANYWHERE.contains(&rule.from.as_str())) {
            delete("any")?;
        }
        Ok(())
    }
}

/// The port as a word, checked against `PORT` by a test.
const PORT_WORD: &str = "27843";

fn words(from: &str) -> [&str; 9] {
    ["in", "proto", "udp", "from", from, "to", "any", "port", PORT_WORD]
}

fn delete(from: &str) -> Result<(), String> {
    ufw(&[&["delete", "allow"], &words(from)[..]].concat())
}

fn ufw(arguments: &[&str]) -> Result<(), String> {
    let program = installed(&["/usr/bin/ufw", "/usr/sbin/ufw"]).ok_or("ufw is not installed")?;
    system(program, arguments).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = "### tuple ### allow udp 27843 0.0.0.0/0 any 192.168.0.0/16 in comment=616d73656c";

    /// A folder with the files of ufw.
    fn folder(name: &str, conf: &str, default: &str, rules: Option<&str>) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("amsel-ufw-{name}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("etc/ufw")).unwrap();
        std::fs::create_dir_all(root.join("etc/default")).unwrap();
        std::fs::write(root.join("etc/ufw/ufw.conf"), conf).unwrap();
        std::fs::write(root.join("etc/default/ufw"), default).unwrap();
        if let Some(rules) = rules {
            std::fs::write(root.join("etc/ufw/user.rules"), rules).unwrap();
        }
        root
    }

    #[test]
    fn the_port_is_written_the_same_everywhere() {
        assert_eq!(PORT_WORD, PORT.to_string());
    }

    #[test]
    fn a_rule_counts_only_if_it_lets_our_port_in() {
        assert_eq!(
            read(OURS, PORT),
            Some(Rule { lets_in: true, from: "192.168.0.0/16".into(), comment: "amsel".into() })
        );
        for good in [
            "### tuple ### allow any any 0.0.0.0/0 any 192.168.178.0/24 in",
            "### tuple ### limit udp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow_log udp 5000,27000:28000 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 Amsel - in",
        ] {
            assert!(read(good, PORT).is_some_and(|rule| rule.lets_in), "{good}");
        }
        for bad in [
            "### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 in_docker0",
            "### tuple ### allow tcp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27844 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 out",
            "### tuple ### route:allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 192.0.2.1 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843",
            "-A ufw-user-input -p udp --dport 27843 -j ACCEPT",
        ] {
            assert_eq!(read(bad, PORT), None, "{bad}");
        }
    }

    /// ufw goes through its rules from the top, and the first one about a call decides.
    #[test]
    fn the_first_rule_about_a_call_decides() {
        let line = |action: &str, port: &str, from: &str| {
            format!("### tuple ### {action} udp {port} 0.0.0.0/0 any {from} in\n")
        };
        let (any, home) = ("0.0.0.0/0", "192.168.0.0/16");
        let ours = line("allow", "27843", home);
        for (name, rules, port, expected) in [
            ("deny-first", line("deny", "27843", any) + &ours, PORT, Scope::Nowhere),
            ("reject-home", line("reject", "any", home) + &line("allow", "27843", any), PORT, Scope::Nowhere),
            ("deny-last", ours.clone() + &line("deny", "27843", any), PORT, Scope::Home),
            ("deny-other", line("deny", "27843", "10.0.0.0/8") + &ours, PORT, Scope::Home),
            (
                "deny-one",
                line("deny", "any", "203.0.113.9") + &line("allow", "27843", any),
                PORT,
                Scope::Everywhere,
            ),
            ("other-port", ours.clone(), 40000, Scope::Nowhere),
            ("its-port", line("allow", "40000", home), 40000, Scope::Home),
        ] {
            let root = folder(name, "ENABLED=yes\n", "", Some(&rules));
            let own = ["192.168.178.20".parse().unwrap()];
            assert_eq!(Ufw(&root).scope(&own, port), Some(expected), "{name}");
            std::fs::remove_dir_all(root).unwrap();
        }
        // Nothing is added behind a rule which turns every call away.
        let root = folder("shut", "ENABLED=yes\n", "", Some(&line("deny", "27843", any)));
        assert!(Ufw(&root).allow(false).unwrap_err().contains("your own"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn whether_ufw_is_in_the_way_is_read_without_root() {
        let own: [IpAddr; 1] = ["192.168.178.20".parse().unwrap()];
        let drop = "IPV6=yes\nDEFAULT_INPUT_POLICY=\"DROP\"\n";
        for (name, conf, default, rules, active, expected) in [
            ("off", "ENABLED=no\n", drop, Some(""), false, Some(Scope::Nowhere)),
            (
                "accept",
                "ENABLED=yes\n",
                "DEFAULT_INPUT_POLICY=\"ACCEPT\"\n",
                Some(""),
                false,
                Some(Scope::Nowhere),
            ),
            ("blocked", "# ENABLED=no\nENABLED=yes\n", drop, Some("*filter\n"), true, Some(Scope::Nowhere)),
            ("secret", "ENABLED=yes\n", drop, None, true, None),
            ("ours", "ENABLED=yes\n", drop, Some(OURS), true, Some(Scope::Home)),
            (
                "wide",
                "ENABLED=yes\n",
                drop,
                Some("### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 in\n"),
                true,
                Some(Scope::Everywhere),
            ),
            (
                "other",
                "ENABLED=yes\n",
                drop,
                Some("### tuple ### allow any any 0.0.0.0/0 any 192.168.1.0/24 in\n"),
                true,
                Some(Scope::Nowhere),
            ),
        ] {
            let root = folder(name, conf, default, rules);
            assert_eq!(Ufw(&root).active(), active, "{name}");
            assert_eq!(Ufw(&root).scope(&own, PORT), expected, "{name}");
            std::fs::remove_dir_all(root).unwrap();
        }
        assert!(!Ufw(Path::new("/nowhere")).active(), "without ufw nothing is claimed");
    }
}
