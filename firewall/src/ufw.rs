// SPDX-License-Identifier: GPL-3.0-or-later
//! ufw. Its settings are readable for everybody, its rules on some systems only for root.

use std::net::IpAddr;
use std::path::Path;

use crate::{PORT, RANGES, Scope, installed, scope, system};

/// With these comments the rules of Amsel are told from those of the user, which stay untouched.
const HOME: &str = "amsel";
const INTERNET: &str = "amsel-internet";
const ANYWHERE: [&str; 2] = ["0.0.0.0/0", "::/0"];

/// A line of user.rules which begins with “### tuple ###”.
#[derive(Debug, PartialEq, Eq)]
struct Rule {
    from: String,
    comment: String,
}

/// Reads such a line if it lets our port in at all addresses of this computer.
fn read(line: &str) -> Option<Rule> {
    let mut words = line.strip_prefix("### tuple ### ")?.split_whitespace();
    let action = words.next()?;
    let [protocol, ports, to, from_port, from] = std::array::from_fn(|_| words.next().unwrap_or_default());
    let (mut inward, mut comment) = (false, String::new());
    for word in words {
        match word.strip_prefix("comment=") {
            Some(hex) => comment = unhex(hex)?,
            None => inward |= word == "in" || word.starts_with("in_"),
        }
    }
    let lets_in = matches!(action.split('_').next(), Some("allow" | "limit"));
    let good = lets_in
        && inward
        && matches!(protocol, "udp" | "any")
        && ports.split(',').any(covers)
        && ANYWHERE.contains(&to)
        && from_port == "any";
    good.then(|| Rule { from: from.into(), comment })
}

fn covers(ports: &str) -> bool {
    match ports.split_once(':') {
        _ if ports == "any" => true,
        Some((first, last)) => {
            let ends = (first.parse::<u16>(), last.parse::<u16>());
            matches!(ends, (Ok(first), Ok(last)) if (first..=last).contains(&PORT))
        }
        None => ports.parse() == Ok(PORT),
    }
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
    fn rules(&self) -> Option<Vec<Rule>> {
        let mut text = std::fs::read_to_string(self.0.join("etc/ufw/user.rules")).ok()?;
        text.push('\n');
        text += &std::fs::read_to_string(self.0.join("etc/ufw/user6.rules")).unwrap_or_default();
        Some(text.lines().filter_map(read).collect())
    }

    pub fn scope(&self, own: &[IpAddr]) -> Option<Scope> {
        let rules = self.rules()?;
        if rules.iter().any(|rule| rule.from == ANYWHERE[0]) {
            return Some(Scope::Everywhere);
        }
        Some(scope(rules.iter().map(|rule| rule.from.as_str()), own))
    }

    /// Adds what is missing. Rules of the user are neither changed nor added again.
    pub fn allow(&self, internet: bool) -> Result<(), String> {
        let rules = self.rules().ok_or("the rules of ufw cannot be read")?;
        let there = |from: &str| rules.iter().any(|rule| rule.from == from);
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
        let rules = self.rules().ok_or("the rules of ufw cannot be read")?;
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
        assert_eq!(read(OURS), Some(Rule { from: "192.168.0.0/16".into(), comment: "amsel".into() }));
        for good in [
            "### tuple ### allow any any 0.0.0.0/0 any 192.168.178.0/24 in",
            "### tuple ### limit udp 27843 0.0.0.0/0 any 0.0.0.0/0 in_wlan0",
            "### tuple ### allow_log udp 5000,27000:28000 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 Amsel - in",
        ] {
            assert!(read(good).is_some(), "{good}");
        }
        for bad in [
            "### tuple ### deny udp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow tcp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27844 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 out",
            "### tuple ### route:allow udp 27843 0.0.0.0/0 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843 192.0.2.1 any 0.0.0.0/0 in",
            "### tuple ### allow udp 27843",
            "-A ufw-user-input -p udp --dport 27843 -j ACCEPT",
        ] {
            assert_eq!(read(bad), None, "{bad}");
        }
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
            assert_eq!(Ufw(&root).scope(&own), expected, "{name}");
            std::fs::remove_dir_all(root).unwrap();
        }
        assert!(!Ufw(Path::new("/nowhere")).active(), "without ufw nothing is claimed");
    }
}
