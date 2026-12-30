// SPDX-License-Identifier: GPL-3.0-or-later
//! firewalld, over D-Bus with `busctl` of systemd. The rule goes into the lasting settings and into
//! the running ones, each by itself: `runtimeToPermanent` would keep what others have only tried.

use std::net::IpAddr;

use serde_json::Value;

use crate::{PORT, RANGES, Scope, installed, scope, system};

const NAME: &str = "org.fedoraproject.FirewallD1";
const RUNNING: &str = "/org/fedoraproject/FirewallD1";
const LASTING: &str = "/org/fedoraproject/FirewallD1/config";

/// Where the answers come from; another place in the tests.
pub trait Bus {
    /// Calls a method and gives its first result. `signature` is empty for one without arguments.
    fn call(&self, to: [&str; 4], signature: &str, arguments: &[&str]) -> Result<Value, String>;
}

/// The bus of the system.
pub struct System;

impl Bus for System {
    fn call(&self, to: [&str; 4], signature: &str, arguments: &[&str]) -> Result<Value, String> {
        let program = installed(&["/usr/bin/busctl", "/bin/busctl"]).ok_or("busctl is not installed")?;
        let mut words =
            vec!["--system", "--json=short", "--timeout=5", "--allow-interactive-authorization=no"];
        words.extend(["--", "call"]);
        words.extend(to);
        if !signature.is_empty() {
            words.push(signature);
            words.extend(arguments);
        }
        let text = system(program, &words)?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        let mut answer: Value = serde_json::from_str(&text).map_err(|e| format!("busctl: {e}"))?;
        Ok(answer["data"][0].take())
    }
}

/// The rule for guests of one range, as firewalld writes it itself.
fn home(range: &str) -> String {
    guests(range, PORT)
}

fn guests(range: &str, port: u16) -> String {
    let family = if range.contains(':') { "ipv6" } else { "ipv4" };
    format!(
        "rule family=\"{family}\" source address=\"{range}\" port port=\"{port}\" protocol=\"udp\" accept"
    )
}

fn internet() -> String {
    format!("rule port port=\"{PORT}\" protocol=\"udp\" accept")
}

fn strings(value: &Value) -> impl Iterator<Item = &str> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str)
}

/// How far a zone lets calls in.
fn zone_scope(settings: &Value, own: &[IpAddr], wanted: u16) -> Scope {
    let get = |name: &str| &settings[name]["data"];
    let port = |entry: &Value| {
        let (ports, protocol) = (entry[0].as_str().unwrap_or_default(), entry[1].as_str());
        let (first, last) = ports.split_once('-').unwrap_or((ports, ports));
        let ends = (first.parse::<u16>(), last.parse::<u16>());
        protocol == Some("udp") && matches!(ends, (Ok(first), Ok(last)) if (first..=last).contains(&wanted))
    };
    let open = get("target").as_str() == Some("ACCEPT")
        || get("ports").as_array().is_some_and(|ports| ports.iter().any(port))
        || wanted == PORT
            && (strings(get("services")).any(|service| service == "amsel")
                || strings(get("rules_str")).any(|rule| rule == internet()));
    if open {
        return Scope::Everywhere;
    }
    let from: Vec<&str> = RANGES
        .into_iter()
        .filter(|range| strings(get("rules_str")).any(|rule| rule == guests(range, wanted)))
        .collect();
    scope(from.iter().copied(), own)
}

pub struct Firewalld<'a>(pub &'a dyn Bus);

impl Firewalld<'_> {
    pub fn active(&self) -> bool {
        let bus = ["org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner"];
        self.0.call(bus, "s", &[NAME]) == Ok(Value::Bool(true))
    }

    fn running(&self, method: &str, signature: &str, arguments: &[&str]) -> Result<Value, String> {
        let interface = if method == "getDefaultZone" { NAME } else { "org.fedoraproject.FirewallD1.zone" };
        self.0.call([NAME, RUNNING, interface, method], signature, arguments)
    }

    fn lasting(
        &self,
        zone: &str,
        method: &str,
        signature: &str,
        arguments: &[&str],
    ) -> Result<Value, String> {
        let find = [NAME, LASTING, "org.fedoraproject.FirewallD1.config", "getZoneByName"];
        let path = self.0.call(find, "s", &[zone])?;
        let path = path.as_str().ok_or("firewalld gives no path for a zone")?;
        self.0.call([NAME, path, "org.fedoraproject.FirewallD1.config.zone", method], signature, arguments)
    }

    /// The zones a call can come in by, with their settings: those of the interfaces, and the one
    /// for new interfaces. One of these which lets everything in is not among them.
    fn zones(&self) -> Result<Vec<(String, Value)>, String> {
        let active = self.running("getActiveZones", "", &[])?;
        let mut names: Vec<String> = Vec::new();
        names.extend(self.running("getDefaultZone", "", &[])?.as_str().map(Into::into));
        for (name, zone) in active.as_object().into_iter().flatten() {
            if strings(&zone["interfaces"]).next().is_some() && !names.contains(name) {
                names.push(name.clone());
            }
        }
        let read = |name: String| Ok((name.clone(), self.running("getZoneSettings2", "s", &[&name])?));
        let zones = names.into_iter().map(read).collect::<Result<Vec<_>, String>>()?;
        Ok(zones.into_iter().filter(|(_, s)| s["target"]["data"].as_str() != Some("ACCEPT")).collect())
    }

    /// None if firewalld tells only root.
    pub fn scope(&self, own: &[IpAddr], port: u16) -> Option<Scope> {
        let zones = self.zones().ok()?;
        Some(
            zones
                .iter()
                .map(|(_, settings)| zone_scope(settings, own, port))
                .min()
                .unwrap_or(Scope::Everywhere),
        )
    }

    /// Adds what is missing in the zones a call can come in by.
    pub fn allow(&self, everywhere: bool) -> Result<(), String> {
        let mut added = Vec::new();
        for (zone, settings) in self.zones()? {
            // The user has opened it already.
            if zone_scope(&settings, &[], PORT) == Scope::Everywhere
                && !strings(&settings["rules_str"]["data"]).any(|rule| rule == internet())
            {
                continue;
            }
            let wanted = if everywhere { vec![internet()] } else { RANGES.map(home).to_vec() };
            for rule in wanted {
                if let Err(why) = self.add(&zone, &rule, &mut added) {
                    // Half a permission would look like a whole one.
                    added.iter().for_each(|(zone, rule)| drop(self.take(zone, rule)));
                    return Err(why);
                }
            }
            // Whoever asks for the narrow rule does not want the wide one any more.
            if !everywhere {
                self.take(&zone, &internet())?;
            }
        }
        Ok(())
    }

    fn add(&self, zone: &str, rule: &str, added: &mut Vec<(String, String)>) -> Result<(), String> {
        let (kept, runs) = self.there(zone, rule)?;
        if !kept || !runs {
            added.push((zone.into(), rule.into()));
        }
        if !kept {
            self.lasting(zone, "addRichRule", "s", &[rule])?;
        }
        if !runs {
            // 0: without an end.
            self.running("addRichRule", "ssi", &[zone, rule, "0"])?;
        }
        Ok(())
    }

    /// Whether a rule is in the lasting and in the running settings of a zone.
    fn there(&self, zone: &str, rule: &str) -> Result<(bool, bool), String> {
        let kept = self.lasting(zone, "queryRichRule", "s", &[rule])? == Value::Bool(true);
        Ok((kept, self.running("queryRichRule", "ss", &[zone, rule])? == Value::Bool(true)))
    }

    fn take(&self, zone: &str, rule: &str) -> Result<(), String> {
        let (kept, runs) = self.there(zone, rule)?;
        if kept {
            self.lasting(zone, "removeRichRule", "s", &[rule])?;
        }
        if runs {
            self.running("removeRichRule", "ss", &[zone, rule])?;
        }
        Ok(())
    }

    /// Removes the rules of Amsel from all zones: the interface may have moved to another one.
    pub fn remove(&self) -> Result<(), String> {
        let zones = self.running("getZones", "", &[])?;
        for zone in strings(&zones) {
            let settings = self.running("getZoneSettings2", "s", &[zone])?;
            let kept = self.lasting(zone, "getSettings2", "", &[]).unwrap_or_default();
            for rule in RANGES.map(home).into_iter().chain([internet()]) {
                if [&settings, &kept].iter().any(|s| strings(&s["rules_str"]["data"]).any(|r| r == rule)) {
                    self.take(zone, &rule)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    /// firewalld as far as it is asked: the rules of each zone, lasting and running.
    struct Fake {
        rules: RefCell<BTreeMap<(String, bool), Vec<String>>>,
        ports: Value,
        breaks_at: usize,
        calls: RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(ports: Value) -> Fake {
            Fake { rules: RefCell::default(), ports, breaks_at: usize::MAX, calls: RefCell::default() }
        }
    }

    impl Bus for Fake {
        fn call(&self, to: [&str; 4], signature: &str, arguments: &[&str]) -> Result<Value, String> {
            assert_eq!(signature.len(), arguments.len(), "{to:?}");
            self.calls.borrow_mut().push(to[3].into());
            let lasting = to[1].starts_with(LASTING);
            let (zone, rest) = match to[1].rsplit_once("/zone/") {
                Some((_, zone)) => (zone.to_string(), arguments),
                None => {
                    (arguments.first().unwrap_or(&"").to_string(), arguments.get(1..).unwrap_or_default())
                }
            };
            let mut rules = self.rules.borrow_mut();
            let rules = rules.entry((zone.clone(), lasting)).or_default();
            Ok(match to[3] {
                "NameHasOwner" => json!(true),
                "getDefaultZone" => json!("public"),
                "getZones" => json!(["public", "home", "docker"]),
                "getActiveZones" => {
                    json!({"home": {"interfaces": ["wlan0"]}, "docker": {"interfaces": ["d0"]}, "work": {"sources": ["192.0.2.0/24"]}})
                }
                "getZoneByName" => json!(format!("{LASTING}/zone/{zone}")),
                "getZoneSettings2" | "getSettings2" => {
                    let target = if zone == "docker" { "ACCEPT" } else { "default" };
                    json!({"target": {"type": "s", "data": target}, "ports": {"type": "a(ss)", "data": self.ports},
                        "rules_str": {"type": "as", "data": rules.clone()}})
                }
                "queryRichRule" => json!(rules.iter().any(|r| r == rest[0])),
                "addRichRule" => {
                    if self.calls.borrow().iter().filter(|c| *c == "addRichRule").count() > self.breaks_at {
                        return Err("INVALID_RULE".into());
                    }
                    rules.push(rest[0].into());
                    Value::Null
                }
                "removeRichRule" => {
                    rules.retain(|r| r != rest[0]);
                    Value::Null
                }
                other => panic!("{other} is not wanted"),
            })
        }
    }

    fn count(fake: &Fake) -> usize {
        fake.rules.borrow().values().map(Vec::len).sum()
    }

    #[test]
    fn the_rule_comes_into_both_settings_and_goes_again() {
        let fake = Fake::new(json!([]));
        let firewall = Firewalld(&fake);
        assert!(firewall.active());
        assert_eq!(firewall.scope(&[], PORT), Some(Scope::Nowhere));
        fake.rules.borrow_mut().insert(("home".into(), true), vec!["rule of the user".into()]);
        firewall.allow(false).unwrap();
        assert_eq!(firewall.scope(&[], PORT), Some(Scope::Home));
        assert_eq!(count(&fake), 1 + 2 * 2 * RANGES.len(), "two zones, lasting and running, not docker");
        firewall.allow(false).unwrap();
        assert_eq!(count(&fake), 1 + 2 * 2 * RANGES.len(), "nothing twice");
        firewall.allow(true).unwrap();
        assert_eq!(firewall.scope(&[], PORT), Some(Scope::Everywhere));
        firewall.allow(false).unwrap();
        assert_eq!(
            firewall.scope(&[], PORT),
            Some(Scope::Home),
            "the narrow rule takes the place of the wide one"
        );
        firewall.remove().unwrap();
        assert_eq!(count(&fake), 1, "the rule of the user stays");
    }

    #[test]
    fn half_a_permission_is_taken_back() {
        let fake = Fake { breaks_at: 5, ..Fake::new(json!([])) };
        assert!(Firewalld(&fake).allow(false).is_err());
        assert_eq!(count(&fake), 0);
    }

    #[test]
    fn a_zone_the_user_has_opened_stays_as_it_is() {
        let fake = Fake::new(json!([["1025-65535", "udp"]]));
        assert_eq!(Firewalld(&fake).scope(&[], PORT), Some(Scope::Everywhere), "as in Fedora Workstation");
        Firewalld(&fake).allow(false).unwrap();
        assert_eq!(count(&fake), 0);
        for other in [json!([["1025-65535", "tcp"]]), json!([["80", "udp"]])] {
            assert_eq!(Firewalld(&Fake::new(other)).scope(&[], PORT), Some(Scope::Nowhere));
        }
    }
}
