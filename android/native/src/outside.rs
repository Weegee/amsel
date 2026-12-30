// SPDX-License-Identifier: GPL-3.0-or-later
//! The ways for a guest from outside, as lines between the app and the core. Nothing here needs a
//! phone, so its tests run on any computer.

use amsel_core::servers::{self, Kind, Server, cloudflare};
use amsel_core::turn::Access;
use amsel_core::ways::{self, Check, Plan, Reach};

/// What the ways from outside came to, without any address: whether a server of the person helps
/// (“silent” and “lost” if one does not, with another way left or without), what the router did,
/// who has seen the address of this device, whether the TURN server is spoken to over
/// DTLS, and the names of the public servers which have seen the address.
pub fn told(reach: &Reach, without: bool) -> String {
    let silent = without || reach.relay == Some(false) || reach.turn == Some(false);
    let own = match (silent, reach.outside()) {
        (true, true) => "silent",
        (true, false) => "lost",
        _ => "",
    };
    let seen = match (reach.own, reach.public || reach.meet) {
        (false, false) => "guest",
        (true, false) => "own",
        (false, true) => "public",
        (true, true) => "both",
    };
    let covered = reach.covered.map_or("", |c| if c { "dtls" } else { "bare" });
    format!("{own}\t{}\t{seen}\t{covered}\t{}", reach.router.unwrap_or(""), reach.seen_by())
}

/// One server as the app hands it over: kind, name and what is secret, separated by tabs. For
/// Cloudflare that is what it answered: the status, a space and the text.
pub fn server(line: &str) -> Option<(Server, Result<Option<Access>, Check>)> {
    let mut parts = line.splitn(3, '\t');
    let (kind, name, secret) = (Kind::parse(parts.next()?)?, parts.next()?, parts.next().unwrap_or(""));
    let server = Server::new(kind, name)?;
    let access = match kind {
        Kind::Relay | Kind::Stun => Ok(None),
        _ if secret.is_empty() => Err(Check::Refused),
        Kind::Turn => Ok(Some(servers::turn(name, secret))),
        Kind::Cloudflare => {
            let (status, body) = secret.split_once(' ').unwrap_or((secret, ""));
            cloudflare::access(status.parse().unwrap_or(0), body).map(Some)
        }
    };
    Some((server, access))
}

/// Who may help, a line each: “router” with an address and the number of its network interface,
/// “public”, or a server of the person. Also whether one of these can give no access now.
pub fn plan(ways: &str) -> (Plan, bool) {
    let (mut plan, mut without) = (Plan::default(), false);
    for line in ways.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[..] {
            ["public"] => plan.public = ways::PUBLIC.iter().map(|name| name.to_string()).collect(),
            ["router", ip, interface] => {
                if let (Ok(ip), Ok(interface)) = (ip.parse(), interface.parse()) {
                    plan.router = true;
                    plan.gateways.push(ways::router_at(ip, interface));
                }
            }
            _ => match server(line) {
                Some((server, Ok(access))) => server.join(&mut plan, access),
                Some((_, Err(_))) => without = true,
                None => {}
            },
        }
    }
    (plan, without)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ways_of_the_app_become_a_plan() {
        let cloud = r#"cloudflare	0a1b	201 {"iceServers":[{"urls":["turn:turn.example.org:3478?transport=udp"],"username":"a","credential":"b"}]}"#;
        let text =
            format!("public\nrouter\tfe80::1\t3\nturn\t192.0.2.7\tnorth\nstun\t192.0.2.8\t\n{cloud}\nodd");
        let (told, without) = plan(&text);
        assert!(told.router && !without && told.relays.is_empty());
        assert_eq!((told.gateways[0].to_string().as_str(), told.public.len()), ("[fe80::1%3]:5351", 2));
        assert_eq!(
            (told.turn[1].server.as_str(), told.stun[0].as_str()),
            ("turn.example.org:3478", "192.0.2.8")
        );
        assert!(!told.turn[0].password.contains("north"));
        // A key the keystore does not give out, and one Cloudflare refuses.
        let (told, without) = plan("turn\t192.0.2.7\t\ncloudflare\t0a1b\t401 ");
        assert!(without && told.turn.is_empty() && !told.router && told.public.is_empty());
    }

    #[test]
    fn a_server_which_does_not_help_is_told() {
        let reach =
            |turn| Reach { turn: Some(turn), own: true, covered: turn.then_some(true), ..Default::default() };
        assert_eq!(told(&reach(true), false), "\t\town\tdtls\t");
        assert_eq!(told(&reach(false), false), "lost\t\town\t\t");
        assert_eq!(told(&Reach { router: Some("pcp"), ..reach(false) }, false), "silent\tpcp\town\t\t");
    }
}
