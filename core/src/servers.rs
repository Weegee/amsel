// SPDX-License-Identifier: GPL-3.0-or-later
//! The servers a person has set up, as every device keeps and asks them. Where the list and the
//! keys are kept is up to the device.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::turn::{ACCESS, Access};
use crate::ways::{self, Check, Plan};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Relay,
    Turn,
    Stun,
    Cloudflare,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Relay, Kind::Turn, Kind::Stun, Kind::Cloudflare];

    /// As in commands and files.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Relay => "amsel",
            Kind::Turn => "turn",
            Kind::Stun => "stun",
            Kind::Cloudflare => "cloudflare",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.word() == text)
    }

    /// Whether it needs a key.
    pub fn secret(self) -> bool {
        matches!(self, Kind::Turn | Kind::Cloudflare)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub kind: Kind,
    /// Its address, for Cloudflare the number of the key.
    pub name: String,
}

impl Server {
    /// None if this cannot be the name of such a server.
    pub fn new(kind: Kind, name: &str) -> Option<Server> {
        let extra = if kind == Kind::Cloudflare { "" } else { ".-:[]" };
        let fits = |c: char| c.is_ascii_alphanumeric() || extra.contains(c);
        let good = (1..=200).contains(&name.len()) && name.chars().all(fits);
        good.then(|| Server { kind, name: name.into() })
    }

    /// Has it help in this plan, with the access it needs.
    pub fn join(&self, plan: &mut Plan, access: Option<Access>) {
        match self.kind {
            Kind::Relay => plan.relays.push(self.name.clone()),
            Kind::Stun => plan.stun.push(self.name.clone()),
            Kind::Turn | Kind::Cloudflare => plan.turn.extend(access),
        }
    }

    /// Asks this server alone.
    pub fn check(&self, access: Option<Access>) -> Check {
        if self.kind.secret() && access.is_none() {
            return Check::Refused;
        }
        let mut plan = Plan::default();
        self.join(&mut plan, access);
        ways::check(plan)
    }
}

/// Access to a TURN server for a day, out of the lasting key, which stays on this device.
pub fn turn(name: &str, key: &str) -> Access {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    Access::from_key(name, key, now.map_or(0, |t| t.as_secs()))
}

/// Cloudflare makes access for a day out of the lasting key. The device asks it over HTTPS, since
/// the core speaks UDP only.
pub mod cloudflare {
    use super::{ACCESS, Access, Check};

    /// Where to ask.
    pub const HOST: &str = "https://rtc.live.cloudflare.com";

    /// Whether this can be the number of a key or its token. Nothing else gets into a question.
    pub fn clean(text: &str) -> bool {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    }

    /// What follows the host for the key of this number.
    pub fn path(id: &str) -> String {
        format!("/v1/turn/keys/{id}/credentials/generate-ice-servers")
    }

    /// What to send there, as JSON.
    pub fn body() -> String {
        format!("{{\"ttl\": {}}}", ACCESS.as_secs())
    }

    /// Reads the answer, whose status is 0 if there was none.
    pub fn access(status: u16, body: &str) -> Result<Access, Check> {
        match status {
            200 | 201 => read(body).ok_or(Check::Silent),
            400 | 401 | 403 | 404 => Err(Check::Refused),
            _ => Err(Check::Silent),
        }
    }

    fn read(body: &str) -> Option<Access> {
        let told: serde_json::Value = serde_json::from_str(body).ok()?;
        let text = |v: &serde_json::Value, key: &str| Some(v.get(key)?.as_str()?.to_string());
        told["iceServers"].as_array()?.iter().find_map(|entry| {
            let (user, password) = (text(entry, "username")?, text(entry, "credential")?);
            let servers =
                entry["urls"].as_array()?.iter().filter_map(|url| url.as_str()?.strip_prefix("turn:"));
            let udp = servers.filter_map(|s| s.strip_suffix("?transport=udp"));
            let server = udp.min_by_key(|s| !s.ends_with(":3478"))?.to_string();
            Some(Access { server, user, password })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_fits_its_kind() {
        for (kind, name, good) in [
            (Kind::Turn, "turn.example.org:3478", true),
            (Kind::Relay, "[2001:db8::1]:3478", true),
            (Kind::Turn, "turn:relay.example.org?x", false),
            (Kind::Stun, "a b", false),
            (Kind::Turn, "", false),
            (Kind::Cloudflare, "0a1b", true),
            (Kind::Cloudflare, "a.b", false),
        ] {
            assert_eq!(Server::new(kind, name).is_some(), good, "{name}");
        }
    }

    #[test]
    fn a_server_without_its_access_is_left_out() {
        let server = Server::new(Kind::Turn, "turn.example.org").unwrap();
        let mut plan = Plan::default();
        server.join(&mut plan, None);
        assert!(plan.turn.is_empty());
        assert_eq!(server.check(None), Check::Refused);
        server.join(&mut plan, Some(turn("turn.example.org", "north")));
        // The lasting key is not in what goes into the link.
        assert!(!plan.turn[0].password.contains("north") && !plan.turn[0].user.contains("north"));
    }

    #[test]
    fn an_answer_of_cloudflare_is_read() {
        assert_eq!(cloudflare::access(401, "{}"), Err(Check::Refused));
        assert_eq!(cloudflare::access(201, "{}"), Err(Check::Silent));
        assert_eq!(cloudflare::access(0, ""), Err(Check::Silent));
        assert!(cloudflare::clean("to-ken") && !cloudflare::clean("x\"\nurl") && !cloudflare::clean(""));
    }
}
