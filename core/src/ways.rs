// SPDX-License-Identifier: GPL-3.0-or-later
//! Ways for a guest from outside, in this order: the router opens the port (PCP, else UPnP), the
//! servers the user has set up help, and only if no port is known then, a public STUN server tells
//! from where it sees this device. Everything here is optional; without an answer the link names
//! the addresses of this device alone.
//!
//! PCP (RFC 6887) and all servers are asked from the sockets of the call. This is what makes it
//! work: the router then uses the same outer port for the call.

use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, ToSocketAddrs, UdpSocket,
};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use amsel_relay::{Answer, Cookie, Token, answer, ask};
use anyhow::{Context, Result};
use aws_lc_rs::rand;

use crate::cover::Cover;
use crate::meet::RELAYS;
use crate::place;
use crate::turn::{self, Access, Allocation, Came};
use crate::upnp;

/// Public STUN servers which may be asked without an account, the first ones first. Each needs a
/// source which allows it in docs/development/relays.md.
pub const PUBLIC: &[&str] = &["stun.cloudflare.com:3478", "stun.cloudflare.com:443"];
/// So many public servers are asked at a time, since each of them learns the address of this
/// device, and the next ones after this time.
const AT_ONCE: usize = 3;
const BATCH: Duration = Duration::from_millis(600);

/// The first question is repeated after this time, then after twice as long and so on.
const REPEAT: Duration = Duration::from_millis(250);
/// The relay is asked again so often: it forgets after 70 seconds, a router often after 30.
const REFRESH: Duration = Duration::from_secs(20);
/// How long the router shall keep the port open; it is asked again after a third of what it grants.
const LIFETIME: u32 = 7200;
/// Questions to a router which stays silent.
const TRIES: u32 = 4;
/// Without an answer over PCP for so long, UPnP has its turn, and after the second time the link
/// waits for PCP no longer.
const SILENT: Duration = Duration::from_millis(500);
const SILENCE: Duration = Duration::from_secs(1);
/// How long the link waits for these ways.
pub const PATIENCE: Duration = Duration::from_millis(3500);

/// What was found, without any address.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Reach {
    /// "pcp" or "upnp", if the router has opened the port.
    pub router: Option<&'static str>,
    /// Whether a relay has answered, if there is one.
    pub relay: Option<bool>,
    /// The same for a TURN server.
    pub turn: Option<bool>,
    /// Whether the words between this device and the TURN server are encrypted, if one is ready.
    pub covered: Option<bool>,
    /// Whether a STUN server has told from where it sees this device.
    pub stun: bool,
    /// Who was asked and so has seen the address of this device: servers of the user, public ones.
    pub own: bool,
    pub public: bool,
    /// Whether this device waits at the meeting place, or has said there where it is. Its relays
    /// have seen the address too.
    pub meet: bool,
}

impl Reach {
    /// Whether a guest from outside has more than luck.
    pub fn outside(&self) -> bool {
        self.router.is_some() || self.relay == Some(true) || self.turn == Some(true)
    }

    /// The public servers which have seen the address of this device, for the person to read.
    pub fn seen_by(&self) -> String {
        let stun = self.public.then(|| host(PUBLIC[0]));
        stun.into_iter().chain(RELAYS.iter().copied().filter(|_| self.meet)).collect::<Vec<_>>().join(", ")
    }
}

/// The public servers a call may ask, for the person to read.
pub fn public_servers() -> String {
    Reach { public: true, meet: true, ..Default::default() }.seen_by()
}

fn host(server: &str) -> &str {
    server.rsplit_once(':').map_or(server, |(name, _)| name)
}

/// Who shall help. Every server is a name or an address, with a port or without.
#[derive(Clone, Default, Debug)]
pub struct Plan {
    /// Whether the router may be asked.
    pub router: bool,
    /// The routers, on a device whose system names them only to the app and not in /proc/net.
    /// See `router_at`.
    pub gateways: Vec<SocketAddr>,
    pub relays: Vec<String>,
    pub turn: Vec<Access>,
    pub stun: Vec<String>,
    /// Asked if nobody above knows a port.
    pub public: Vec<String>,
}

enum Helper {
    Relay,
    Turn(Access),
    Stun,
    Public,
}

enum Found {
    Server(Helper, Vec<SocketAddr>),
    Router(SocketAddrV4),
}

/// Does what needs more than UDP: looks up names and speaks UPnP. A program which gives
/// up rights starts it before. It ends by itself, a slow name server aside, before a guest can have
/// the link.
#[derive(Debug)]
pub struct Scout {
    relay: bool,
    turn: bool,
    own: bool,
    /// The routers to ask, at most one for each family.
    gateways: Vec<SocketAddr>,
    inside: Option<Sender<SocketAddrV4>>,
    found: Receiver<Found>,
}

impl Scout {
    pub fn start(plan: Plan) -> Scout {
        let (tx, found) = channel();
        let (inside, port) = channel();
        let (relay, turn) = (!plan.relays.is_empty(), !plan.turn.is_empty());
        // With a VPN the router would open a port of the connection the VPN hides, for an address
        // it does not know. Its answer must not get into a link.
        let router = plan.router && !place::behind_vpn();
        let gateways = match (router, plan.gateways) {
            (false, _) => Vec::new(),
            (true, told) if told.is_empty() => [true, false].into_iter().filter_map(gateway).collect(),
            (true, told) => told,
        };
        let own = relay || turn || !plan.stun.is_empty();
        let look_up = |helper: Helper, name: String| {
            let tx = tx.clone();
            // Each alone, since a name server which is away can hold it up.
            std::thread::spawn(move || tx.send(Found::Server(helper, resolve(&name))));
        };
        plan.relays.into_iter().for_each(|name| look_up(Helper::Relay, name));
        plan.stun.into_iter().for_each(|name| look_up(Helper::Stun, name));
        plan.public.into_iter().for_each(|name| look_up(Helper::Public, name));
        for access in plan.turn {
            let name = access.server.clone();
            look_up(Helper::Turn(access), name);
        }
        if router {
            let v4 = gateways.iter().find_map(|a| if let IpAddr::V4(ip) = a.ip() { Some(ip) } else { None });
            std::thread::spawn(move || {
                let control = upnp::find(v4?, Instant::now() + Duration::from_millis(1500))?;
                let inside = port.recv_timeout(Duration::from_secs(30)).ok()?;
                let outside = control.open(inside, Instant::now() + Duration::from_secs(1))?;
                tx.send(Found::Router(outside)).ok()
            });
        }
        Scout { relay, turn, own, gateways, inside: router.then_some(inside), found }
    }
}

pub fn resolve(name: &str) -> Vec<SocketAddr> {
    let bare = name.trim_start_matches('[').trim_end_matches(']');
    let found = if let Ok(ip) = bare.parse::<IpAddr>() {
        return vec![SocketAddr::new(ip, amsel_relay::PORT)];
    } else if name.contains(':') {
        name.to_socket_addrs()
    } else {
        (name, amsel_relay::PORT).to_socket_addrs()
    };
    found.map(Iterator::collect).unwrap_or_default()
}

/// The router of the default route in the text of /proc/net/route.
fn default_v4(text: &str) -> Option<Ipv4Addr> {
    text.lines().skip(1).find_map(|line| {
        let mut columns = line.split_whitespace().skip(1);
        let (to, via) = (columns.next()?, columns.next()?);
        let via = u32::from_str_radix(via, 16).ok()?;
        (to == "00000000" && via != 0).then(|| Ipv4Addr::from(via.to_ne_bytes()))
    })
}

/// The same for IPv6, from /proc/net/ipv6_route, and /proc/net/if_inet6 for the number of the
/// network interface, which an address of a router needs.
fn default_v6(routes: &str, interfaces: &str) -> Option<SocketAddrV6> {
    let (via, name) = routes.lines().find_map(|line| {
        let columns: Vec<&str> = line.split_whitespace().collect();
        let via = u128::from_str_radix(columns.get(4)?, 16).ok()?;
        let default = columns[1] == "00" && columns[0].bytes().all(|b| b == b'0');
        (default && via != 0).then(|| (Ipv6Addr::from(via), *columns.last().expect("columns")))
    })?;
    let scope = interfaces.lines().find_map(|line| {
        let columns: Vec<&str> = line.split_whitespace().collect();
        (columns.last() == Some(&name)).then(|| u32::from_str_radix(columns.get(1)?, 16).ok())?
    })?;
    let scope = if via.is_unicast_link_local() { scope } else { 0 };
    Some(SocketAddrV6::new(via, PCP, 0, scope))
}

fn gateway_v4() -> Option<Ipv4Addr> {
    default_v4(&std::fs::read_to_string("/proc/net/route").ok()?)
}

fn gateway(v4: bool) -> Option<SocketAddr> {
    if v4 {
        return Some(SocketAddr::from((gateway_v4()?, PCP)));
    }
    let read = |name| std::fs::read_to_string(name).ok();
    Some(default_v6(&read("/proc/net/ipv6_route")?, &read("/proc/net/if_inet6")?)?.into())
}

/// Where the router with this address is asked. The number of the network interface which leads to it
/// belongs to an address which holds in one network alone.
pub fn router_at(ip: IpAddr, interface: u32) -> SocketAddr {
    match ip {
        IpAddr::V6(ip) if ip.is_unicast_link_local() => SocketAddrV6::new(ip, PCP, 0, interface).into(),
        _ => SocketAddr::new(ip, PCP),
    }
}

/// Whether this can be an address on the internet. Behind a second router or in the network of
/// a provider a router opens a port nobody outside reaches.
pub fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let shared = a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64;
            !(shared
                || a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.octets()[0] == 0
                || a.octets()[0] >= 224)
        }
        IpAddr::V6(a) => a.octets()[0] & 0xe0 == 0x20,
    }
}

const PCP: u16 = 5351;

fn mapped(ip: IpAddr) -> [u8; 16] {
    match ip {
        IpAddr::V4(a) => a.to_ipv6_mapped().octets(),
        IpAddr::V6(a) => a.octets(),
    }
}

/// The question to open the port of `inside`, RFC 6887 sections 7.1 and 11.1.
fn pcp_question(nonce: &[u8; 12], inside: SocketAddr) -> Vec<u8> {
    let port = inside.port().to_be_bytes();
    let any =
        mapped(if inside.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() });
    [
        &[2, 1, 0, 0][..],
        &LIFETIME.to_be_bytes(),
        &mapped(inside.ip()),
        nonce,
        &[17, 0, 0, 0],
        &port,
        &port,
        &any,
    ]
    .concat()
}

/// The outer address and how long it holds, or None if the router refuses. An answer to another
/// question is no answer at all.
fn pcp_answer(data: &[u8], nonce: &[u8; 12], inside: SocketAddr) -> Option<Option<(SocketAddr, u32)>> {
    let number = |at: usize| u16::from_be_bytes([data[at], data[at + 1]]);
    // A router with only the older NAT-PMP says so in a short answer of version 0.
    if data.len() >= 4 && data[0] == 0 {
        return Some(None);
    }
    if data.len() < 60 || data[..2] != [2, 0x81] || data[24..36] != nonce[..] || number(40) != inside.port() {
        return None;
    }
    let lifetime = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let ip: [u8; 16] = data[44..60].try_into().expect("16 bytes");
    let outside = SocketAddr::new(Ipv6Addr::from(ip).to_canonical(), number(42));
    Some((data[3] == 0 && lifetime > 0 && public(outside.ip())).then_some((outside, lifetime)))
}

enum Server {
    Router {
        nonce: [u8; 12],
    },
    Relay {
        token: Token,
        cookie: Cookie,
    },
    Stun {
        id: turn::Id,
    },
    /// The cover is there from the start and goes only if the server has none to offer.
    Turn {
        allocation: Box<Allocation>,
        id: turn::Id,
        cover: Option<Box<Cover>>,
    },
}

struct Way {
    /// The number of the socket and its address.
    socket: usize,
    inside: SocketAddr,
    server: Server,
    address: SocketAddr,
    tries: u32,
    /// When to ask next; None after a refusal.
    next: Option<Instant>,
    began: Instant,
    /// How often to ask once there was an answer.
    period: Option<Duration>,
    outside: Option<SocketAddr>,
    /// The port of the relay for the guest.
    door: Option<SocketAddr>,
}

impl Way {
    fn cover(&self) -> Option<&Cover> {
        match &self.server {
            Server::Turn { cover, .. } => cover.as_deref(),
            _ => None,
        }
    }

    /// When there is something to do again. Nothing is asked before the cover is open.
    fn due(&self) -> Option<Instant> {
        match self.cover() {
            Some(cover) if !cover.open() => Some(cover.next()),
            Some(cover) => self.next.map(|t| t.min(cover.next())),
            None => self.next,
        }
    }

    /// The cover does not hold. A server which has none is asked without, for a call that gets
    /// through counts more than hiding the way to it. After an open one the address there is lost.
    fn uncover(&mut self, now: Instant) {
        let Server::Turn { allocation, cover, .. } = &mut self.server else { return };
        if cover.take().is_some_and(|c| c.open()) {
            allocation.end();
            (self.next, self.door) = (None, None);
        } else {
            (self.next, self.tries) = (Some(now), 0);
        }
    }

    /// Hands a message to the server, under the cover if there is one.
    fn say(&mut self, message: Vec<u8>, now: Instant) -> Vec<Vec<u8>> {
        let Server::Turn { cover: Some(cover), .. } = &mut self.server else { return vec![message] };
        if cover.send(&message).is_err() {
            self.uncover(now);
            return Vec::new();
        }
        cover.packets()
    }

    /// Reads what came from a TURN server.
    fn hear(&mut self, data: &[u8], now: Instant) -> Heard {
        let Server::Turn { allocation, cover, .. } = &mut self.server else { return Heard::Mine };
        let told = match cover {
            Some(cover) => cover.receive(data, now),
            None => Ok(vec![data.to_vec()]),
        };
        let Ok(told) = told else {
            self.uncover(now);
            return Heard::Mine;
        };
        let mut packets = Vec::new();
        for mut message in told {
            match allocation.receive(&message) {
                Some((Came::Packet { from, at }, _)) => {
                    message.truncate(at.end);
                    message.drain(..at.start);
                    packets.push((from, message));
                }
                Some((Came::Answer, wait)) => {
                    self.tries = 0;
                    self.next = (!allocation.refused()).then(|| now + wait.unwrap_or_default());
                    self.door = allocation.address();
                }
                None => {}
            }
        }
        match allocation.address() {
            Some(to) if !packets.is_empty() => Heard::Passed { to, packets },
            _ => Heard::Mine,
        }
    }
}

/// What a packet from the outside was.
pub enum Heard {
    /// Nothing of this.
    Other,
    /// An answer to an own question.
    Mine,
    /// The relay hands on what a guest has sent from this address.
    Guest { from: SocketAddr, at: usize },
    /// Packets for the address `to` on the TURN server, each with where it came from.
    Passed { to: SocketAddr, packets: Vec<(SocketAddr, Vec<u8>)> },
}

#[derive(Default)]
pub struct Ways {
    list: Vec<Way>,
    scout: Option<Scout>,
    /// Whether there should be a relay, and a TURN server.
    relay: bool,
    turn: bool,
    /// Whether servers of the user, and public ones, were asked.
    own: bool,
    asked: bool,
    upnp: Option<SocketAddr>,
    /// Public servers which were not asked yet, and when the next ones may be.
    public: Vec<SocketAddr>,
    batch: Option<Instant>,
    /// Whether a STUN server has said anything, also an address nobody outside reaches.
    answered: bool,
}

impl Ways {
    /// Begins to look for ways to these sockets.
    pub fn new(sockets: &[SocketAddr], scout: Option<Scout>) -> Result<Ways> {
        let relay = scout.as_ref().is_some_and(|s| s.relay);
        let turn = scout.as_ref().is_some_and(|s| s.turn);
        let own = scout.as_ref().is_some_and(|s| s.own);
        // Without a router and a server of the user there is nobody to wait for.
        let others = scout.as_ref().is_some_and(|s| !s.gateways.is_empty() || s.own || s.inside.is_some());
        let batch = Some(Instant::now() + if others { SILENCE } else { Duration::ZERO });
        let mut ways = Ways { scout, relay, turn, own, batch, ..Default::default() };
        if let Some(scout) = &ways.scout {
            let gateways = scout.gateways.clone();
            for (socket, address) in sockets.iter().enumerate() {
                if let Some(router) = gateways.iter().find(|a| a.is_ipv4() == address.is_ipv4()) {
                    let mut nonce = [0; 12];
                    rand::fill(&mut nonce).context("random numbers")?;
                    ways.add(socket, *address, *router, Server::Router { nonce });
                }
            }
        }
        Ok(ways)
    }

    /// The link is made: what is found from now on helps nobody.
    pub fn close(&mut self) {
        self.scout = None;
        self.public.clear();
        for way in self.list.iter_mut().filter(|w| matches!(w.server, Server::Stun { .. })) {
            way.next = way.next.filter(|_| way.outside.is_some());
        }
    }

    /// The guest is there. The call itself keeps the port of the router open from now on, so the
    /// STUN servers need not see this device any longer.
    pub fn joined(&mut self) {
        self.list.iter_mut().filter(|w| matches!(w.server, Server::Stun { .. })).for_each(|w| w.next = None);
    }

    /// Whether the port is known under which the internet sees the socket for IPv4.
    fn placed(&self) -> bool {
        self.upnp.is_some() || self.list.iter().any(|w| w.inside.is_ipv4() && w.outside.is_some())
    }

    fn add(&mut self, socket: usize, inside: SocketAddr, address: SocketAddr, server: Server) {
        let began = Instant::now();
        self.list.push(Way {
            socket,
            inside,
            server,
            address,
            tries: 0,
            next: Some(began),
            began,
            period: None,
            outside: None,
            door: None,
        });
    }

    /// Takes what the scout has found since, and has it ask over UPnP if PCP does not help.
    fn news(&mut self, sockets: &[SocketAddr], now: Instant) -> Result<()> {
        let Some(scout) = &mut self.scout else { return self.ask_public(sockets, now) };
        let mut routers =
            self.list.iter().filter(|w| w.inside.is_ipv4() && matches!(w.server, Server::Router { .. }));
        let waiting = |w: &Way| w.outside.is_some() || w.next.is_some() && now < w.began + SILENT;
        if !routers.any(waiting)
            && let Some(inside) = scout.inside.take()
            && let Some(SocketAddr::V4(own)) = sockets.iter().find(|a| a.is_ipv4())
        {
            let _ = inside.send(*own);
        }
        let mut servers = Vec::new();
        loop {
            match scout.found.try_recv() {
                Ok(Found::Router(address)) => {
                    self.upnp = Some(SocketAddr::V4(address)).filter(|a| public(a.ip()));
                }
                Ok(Found::Server(Helper::Public, found)) => {
                    self.public.extend(found.iter().find(|a| a.is_ipv4()));
                }
                Ok(Found::Server(helper, found)) => servers.push((helper, found)),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.scout = None;
                    break;
                }
            }
        }
        for (helper, found) in servers {
            // One address for each family: every one more is a port the guest has to try.
            for (socket, own) in sockets.iter().enumerate() {
                let Some(address) = found.iter().find(|a| a.is_ipv4() == own.is_ipv4()) else { continue };
                let server = match &helper {
                    Helper::Relay => {
                        let mut token = [0; 16];
                        rand::fill(&mut token).context("random numbers")?;
                        Server::Relay { token, cookie: [0; 8] }
                    }
                    Helper::Turn(access) => {
                        let allocation = Box::new(Allocation::new(access.clone(), own.is_ipv4()));
                        Server::Turn { allocation, id: [0; 12], cover: Some(Box::new(Cover::new(now)?)) }
                    }
                    Helper::Stun | Helper::Public => Server::Stun { id: number()? },
                };
                let turn = matches!(server, Server::Turn { .. });
                self.add(socket, *own, *address, server);
                if turn {
                    break;
                }
            }
        }
        self.ask_public(sockets, now)
    }

    /// The last way: public servers, a few at a time, and only as long as no port is known.
    fn ask_public(&mut self, sockets: &[SocketAddr], now: Instant) -> Result<()> {
        if self.public.is_empty() || self.batch.is_none_or(|at| now < at) || self.placed() {
            return Ok(());
        }
        let Some((socket, own)) = sockets.iter().enumerate().find(|(_, a)| a.is_ipv4()) else {
            self.public.clear();
            return Ok(());
        };
        let some = self.public.len().min(AT_ONCE);
        for address in self.public.drain(..some).collect::<Vec<_>>() {
            self.add(socket, *own, address, Server::Stun { id: number()? });
        }
        self.asked = true;
        self.batch = Some(now + BATCH);
        Ok(())
    }

    /// The questions which are due now, each with the number of its socket.
    pub fn due(&mut self, sockets: &[SocketAddr], now: Instant) -> Result<Vec<(usize, SocketAddr, Vec<u8>)>> {
        self.news(sockets, now)?;
        let mut out = Vec::new();
        for way in self.list.iter_mut().filter(|w| w.due().is_some_and(|t| now >= t)) {
            if let Server::Turn { cover: Some(cover), .. } = &mut way.server {
                let gone = now >= cover.next() && cover.step(now).is_err();
                out.extend(cover.packets().into_iter().map(|p| (way.socket, way.address, p)));
                if gone {
                    way.uncover(now);
                }
            }
            if way.cover().is_some_and(|c| !c.open()) || way.next.is_none_or(|t| now < t) {
                continue;
            }
            let question = match &mut way.server {
                Server::Router { nonce } => pcp_question(nonce, way.inside),
                Server::Relay { token, cookie } => ask(token, cookie),
                Server::Stun { id } => turn::question(id),
                Server::Turn { allocation, id, .. } => {
                    // A repeated question keeps its number, so that the server knows it again.
                    if way.tries == 0 {
                        *id = number()?;
                    }
                    allocation.ask(*id)
                }
            };
            let (socket, address) = (way.socket, way.address);
            out.extend(way.say(question, now).into_iter().map(|p| (socket, address, p)));
            let wait = way.period.unwrap_or((REPEAT * (1 << way.tries.min(7))).min(REFRESH));
            way.tries += 1;
            let silent = matches!(way.server, Server::Router { .. }) && way.period.is_none();
            way.next = (!silent || way.tries < TRIES).then(|| now + wait);
        }
        Ok(out)
    }

    /// When `due` has something to do again.
    pub fn next(&self) -> Option<Instant> {
        self.list.iter().filter_map(Way::due).min()
    }

    pub fn receive(&mut self, socket: usize, source: SocketAddr, data: &[u8], now: Instant) -> Heard {
        let Some(way) = self.list.iter_mut().find(|w| w.socket == socket && w.address == source) else {
            return Heard::Other;
        };
        match &mut way.server {
            Server::Router { nonce } => match pcp_answer(data, nonce, way.inside) {
                Some(Some((outside, lifetime))) => {
                    let period = Duration::from_secs(u64::from(lifetime / 3).max(30));
                    (way.outside, way.period, way.next) = (Some(outside), Some(period), Some(now + period));
                }
                Some(None) if way.outside.is_none() => way.next = None,
                _ => {}
            },
            Server::Relay { token, cookie } => match answer(data, token) {
                Some(Answer::Prove(new)) if new != *cookie => (*cookie, way.next) = (new, Some(now)),
                Some(Answer::Place { own, port }) => {
                    way.outside = Some(own);
                    way.door = Some(SocketAddr::new(way.address.ip(), port));
                    (way.period, way.next) = (Some(REFRESH), Some(now + REFRESH));
                }
                Some(Answer::Guest { from, packet }) => {
                    return Heard::Guest { from, at: data.len() - packet.len() };
                }
                _ => {}
            },
            Server::Stun { id } => {
                if let Some(seen) = turn::place(data, id) {
                    self.answered = true;
                    way.outside = Some(seen).filter(|a| public(a.ip()));
                    // Asked again so that the router keeps the port.
                    (way.period, way.next) = (Some(REFRESH), way.next.map(|_| now + REFRESH));
                }
            }
            Server::Turn { .. } => return way.hear(data, now),
        }
        Heard::Mine
    }

    /// The address on the first TURN server which is ready, and the access to it for the guest.
    pub fn seat(&self) -> Option<(SocketAddr, &Access)> {
        self.list.iter().find_map(|w| match &w.server {
            Server::Turn { allocation, .. } => Some((allocation.address()?, allocation.access())),
            _ => None,
        })
    }

    /// Wraps a packet which leaves from an address on a TURN server: the number of the socket, the
    /// server and what to send there.
    pub fn wrap(
        &mut self,
        from: SocketAddr,
        to: SocketAddr,
        data: &[u8],
    ) -> Option<(usize, SocketAddr, Vec<Vec<u8>>)> {
        self.list.iter_mut().find_map(|w| match &w.server {
            Server::Turn { allocation, .. } if allocation.address() == Some(from) => {
                let message = allocation.wrap(to, data, &number().ok()?);
                Some((w.socket, w.address, w.say(message, Instant::now())))
            }
            _ => None,
        })
    }

    /// Whether every question is answered or given up.
    pub fn settled(&self, now: Instant) -> bool {
        let router = |w: &Way| matches!(w.server, Server::Router { .. });
        let done = |w: &Way| {
            let brief = matches!(w.server, Server::Router { .. } | Server::Stun { .. });
            w.outside.is_some() || w.door.is_some() || w.next.is_none() || brief && now >= w.began + SILENCE
        };
        // A router which has opened the port over PCP is not asked over UPnP, so the end of that
        // search does not matter.
        let opened = self.list.iter().any(|w| router(w) && w.inside.is_ipv4() && w.outside.is_some());
        let asked = |wanted: bool, kind: fn(&Way) -> bool| !wanted || self.list.iter().any(kind);
        let scouted = self.scout.is_none()
            || opened
                && asked(self.relay, |w| matches!(w.server, Server::Relay { .. }))
                && asked(self.turn, |w| matches!(w.server, Server::Turn { .. }));
        scouted && (self.public.is_empty() || self.placed()) && self.list.iter().all(done)
    }

    /// The addresses for the link: what the router has opened first, the doors of the relays last.
    pub fn addresses(&self) -> Vec<SocketAddr> {
        let router = |w: &&Way| matches!(w.server, Server::Router { .. });
        let opened = self.list.iter().filter(router).filter_map(|w| w.outside);
        let seen = self.list.iter().filter(|w| !router(w)).filter_map(|w| w.outside);
        opened.chain(self.upnp).chain(seen).chain(self.doors()).collect()
    }

    fn doors(&self) -> impl Iterator<Item = SocketAddr> {
        self.list.iter().filter(|w| matches!(w.server, Server::Relay { .. })).filter_map(|w| w.door)
    }

    /// Whether the relay has seen a guest and this device behind the same router. Then the guest
    /// is at home too, and the address it has there leads to it.
    pub fn at_home(&self, guest: IpAddr) -> bool {
        self.list.iter().any(|w| w.door.is_some() && w.outside.is_some_and(|a| a.ip() == guest))
    }

    pub fn reach(&self) -> Reach {
        let opened =
            self.list.iter().any(|w| matches!(w.server, Server::Router { .. }) && w.outside.is_some());
        let router = if opened { Some("pcp") } else { self.upnp.map(|_| "upnp") };
        Reach {
            router,
            relay: self.relay.then(|| self.doors().next().is_some()),
            turn: self.turn.then(|| self.seat().is_some()),
            covered: self.list.iter().find_map(|w| match &w.server {
                Server::Turn { allocation, cover, .. } => allocation.address().map(|_| cover.is_some()),
                _ => None,
            }),
            stun: self.list.iter().any(|w| matches!(w.server, Server::Stun { .. }) && w.outside.is_some()),
            own: self.own,
            public: self.asked,
            meet: false,
        }
    }
}

/// What a single server says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    Works,
    /// It works, but the words between this device and the TURN server are not encrypted.
    Bare,
    /// Nobody answers there.
    Silent,
    /// It answers, but not to this key.
    Refused,
    /// It takes the key, but does not let both sides meet there.
    Forbidden,
    /// The name leads nowhere.
    Unknown,
}

impl Check {
    /// Whether a call can use the server.
    pub fn works(self) -> bool {
        matches!(self, Check::Works | Check::Bare)
    }
}

/// Asks the servers of this plan from a port of its own, and says whether one of them works.
pub fn check(plan: Plan) -> Check {
    let names = plan.relays.iter().chain(&plan.stun).chain(plan.turn.iter().map(|a| &a.server));
    if names.flat_map(|name| resolve(name)).next().is_none() {
        return Check::Unknown;
    }
    let bind = |any: IpAddr| {
        let socket = UdpSocket::bind((any, 0)).ok()?;
        socket.set_read_timeout(Some(Duration::from_millis(20))).ok()?;
        Some((socket.local_addr().ok()?, socket))
    };
    let any = [bind(Ipv4Addr::UNSPECIFIED.into()), bind(Ipv6Addr::UNSPECIFIED.into())];
    let (own, sockets): (Vec<_>, Vec<_>) = any.into_iter().flatten().unzip();
    let Ok(mut ways) = Ways::new(&own, Some(Scout::start(plan))) else { return Check::Silent };
    let (end, mut buf) = (Instant::now() + PATIENCE, [0; 1500]);
    while Instant::now() < end {
        for (socket, to, question) in ways.due(&own, Instant::now()).unwrap_or_default() {
            let _ = sockets[socket].send_to(&question, to);
        }
        for (i, socket) in sockets.iter().enumerate() {
            if let Ok((n, source)) = socket.recv_from(&mut buf) {
                ways.receive(i, source, &buf[..n], Instant::now());
            }
        }
        let reach = ways.reach();
        if reach.covered == Some(false) {
            return Check::Bare;
        }
        if reach.relay == Some(true) || reach.turn == Some(true) || ways.answered {
            return Check::Works;
        }
        let refused = ways.list.iter().find_map(|w| match &w.server {
            Server::Turn { allocation, .. } if allocation.refused() => Some(allocation.forbidden()),
            _ => None,
        });
        if let Some(forbidden) = refused {
            return if forbidden { Check::Forbidden } else { Check::Refused };
        }
    }
    Check::Silent
}

fn number() -> Result<turn::Id> {
    let mut id = [0; 12];
    rand::fill(&mut id).context("random numbers")?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::tests::Server as Covered;

    const NONCE: [u8; 12] = [9; 12];

    fn granted(inside: SocketAddr, outside: SocketAddr) -> Vec<u8> {
        let mut b = pcp_question(&NONCE, inside);
        b[1] |= 0x80;
        b[8..24].fill(0);
        b[42..44].copy_from_slice(&outside.port().to_be_bytes());
        b[44..60].copy_from_slice(&mapped(outside.ip()));
        b
    }

    #[test]
    fn a_question_has_the_form_of_the_rfc() {
        let b = pcp_question(&NONCE, "192.0.2.5:40000".parse().unwrap());
        assert_eq!(b.len(), 60);
        assert_eq!(b[..8], [2, 1, 0, 0, 0, 0, 0x1c, 0x20]);
        assert_eq!(b[8..24], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 192, 0, 2, 5]);
        assert_eq!(b[24..44], [&NONCE[..], &[17, 0, 0, 0, 0x9c, 0x40, 0x9c, 0x40]].concat());
        assert_eq!(b[44..], [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 0, 0]);
    }

    #[test]
    fn an_answer_is_read_only_if_it_fits() {
        let inside = "192.0.2.5:40000".parse().unwrap();
        let outside = "203.0.113.9:41000".parse().unwrap();
        let good = granted(inside, outside);
        assert_eq!(pcp_answer(&good, &NONCE, inside), Some(Some((outside, LIFETIME))));
        assert_eq!(pcp_answer(&good, &[8; 12], inside), None);
        assert_eq!(pcp_answer(&good[..59], &NONCE, inside), None);
        assert_eq!(pcp_answer(&good, &NONCE, "192.0.2.5:40001".parse().unwrap()), None);
        let mut refused = good.clone();
        refused[3] = 2;
        assert_eq!(pcp_answer(&refused, &NONCE, inside), Some(None));
        // A router which only knows NAT-PMP, and one behind another router.
        assert_eq!(pcp_answer(&[0, 128, 0, 1, 0, 0, 0, 0], &NONCE, inside), Some(None));
        for hidden in ["192.168.1.2:41000", "100.64.0.1:41000", "10.0.0.1:41000"] {
            let answer = granted(inside, hidden.parse().unwrap());
            assert_eq!(pcp_answer(&answer, &NONCE, inside), Some(None), "{hidden}");
        }
        let v6 = "[2001:db8::5]:40000".parse().unwrap();
        assert_eq!(pcp_answer(&granted(v6, v6), &NONCE, v6), Some(Some((v6, LIFETIME))));
    }

    #[test]
    fn a_silent_router_is_given_up_and_a_relay_is_not() {
        let own: SocketAddr = "192.0.2.5:40000".parse().unwrap();
        let mut ways = Ways::default();
        ways.add(0, own, "192.0.2.1:5351".parse().unwrap(), Server::Router { nonce: NONCE });
        ways.add(0, own, "192.0.2.2:3478".parse().unwrap(), Server::Relay { token: [1; 16], cookie: [0; 8] });
        let mut now = Instant::now();
        let mut asked = [0, 0];
        for _ in 0..3000 {
            for (_, to, _) in ways.due(&[own], now).unwrap() {
                asked[usize::from(to.port() == 3478)] += 1;
            }
            now += Duration::from_millis(100);
        }
        assert_eq!(asked[0], TRIES);
        assert!((15..=25).contains(&asked[1]), "{} questions to the relay in 300 s", asked[1]);
        assert!(!ways.settled(now) && ways.addresses().is_empty());
        assert_eq!(ways.reach(), Reach::default());
    }

    /// Which servers are asked within so many milliseconds. Nobody answers.
    fn asked(ways: &mut Ways, own: SocketAddr, milliseconds: u64) -> Vec<SocketAddr> {
        let begun = ways.batch.unwrap() - SILENCE;
        let mut found = Vec::new();
        for ms in (0..milliseconds).step_by(20) {
            for (_, to, _) in ways.due(&[own], begun + Duration::from_millis(ms)).unwrap() {
                if !found.contains(&to) {
                    found.push(to);
                }
            }
        }
        found
    }

    #[test]
    fn public_servers_come_last_and_a_few_at_a_time() {
        let own: SocketAddr = "192.0.2.5:40000".parse().unwrap();
        let names = |some: std::ops::Range<u8>| some.map(|n| format!("192.0.2.{n}")).collect::<Vec<_>>();
        let new = || {
            let plan = Plan { stun: names(10..11), public: names(20..25), ..Default::default() };
            let ways = Ways::new(&[own], Some(Scout::start(plan))).unwrap();
            // The names are addresses, so looking them up takes no time worth the name.
            std::thread::sleep(Duration::from_millis(100));
            ways
        };
        assert_eq!(asked(&mut new(), own, 900).len(), 1);
        assert_eq!(asked(&mut new(), own, 1500).len(), 1 + AT_ONCE);
        let mut ways = new();
        assert_eq!(asked(&mut ways, own, 3000).len(), 6);
        assert!(!ways.reach().stun);
        // One which the user has set up answers, and the public ones are left alone.
        let mut ways = new();
        // The first time only begins it.
        assert!(ways.due(&[own], Instant::now()).unwrap().is_empty());
        let now = Instant::now();
        let (_, to, question) = ways.due(&[own], now).unwrap().remove(0);
        let seen: SocketAddr = "203.0.113.9:41000".parse().unwrap();
        ways.receive(0, to, &turn::tests::seen(&question, seen), now);
        assert_eq!((ways.addresses(), ways.reach().stun), (vec![seen], true));
        assert_eq!(asked(&mut ways, own, 3000), []);
        ways.joined();
        assert_eq!(ways.next(), None);
    }

    /// Asks until the server has said yes to everything, and returns what went over the wire.
    fn asked_covered(ways: &mut Ways, own: SocketAddr, server: &mut Covered, end: usize) -> Vec<Vec<u8>> {
        let (mut wire, now) = (Vec::new(), Instant::now());
        for _ in 0..end {
            for (_, address, packet) in ways.due(&[own], now).unwrap() {
                server.receive(&packet).1.iter().for_each(|p| {
                    ways.receive(0, address, p, now);
                });
                wire.push(packet);
            }
        }
        wire
    }

    #[test]
    fn a_turn_server_is_asked_in_the_clear_only_if_it_has_no_dtls() {
        let own: SocketAddr = "192.0.2.5:40000".parse().unwrap();
        let access = Access::from_key("203.0.113.2", "north", 1_700_000_000);
        let scout = || Scout::start(Plan { turn: vec![access.clone()], ..Default::default() });
        let plain = |wire: &[Vec<u8>]| wire.iter().any(|p| p.get(4..8) == Some(&[0x21, 0x12, 0xa4, 0x42]));
        let begin = || {
            let mut ways = Ways::new(&[own], Some(scout())).unwrap();
            while ways.list.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
                ways.news(&[own], Instant::now()).unwrap();
            }
            ways
        };
        let address = "203.0.113.2:3478".parse().unwrap();
        // With DTLS nothing goes out in the clear, also after the cover is gone.
        let mut ways = begin();
        assert!(!plain(&asked_covered(&mut ways, own, &mut Covered::new(), 8)));
        assert!(ways.list[0].cover().is_some_and(Cover::open));
        ways.list[0].uncover(Instant::now());
        assert!(ways.due(&[own], Instant::now()).unwrap().is_empty() && ways.next().is_none());
        // A refusal, here “handshake failure”, needs no waiting.
        let mut ways = begin();
        let hello = ways.due(&[own], Instant::now()).unwrap();
        assert_eq!((hello.len(), plain(std::slice::from_ref(&hello[0].2))), (1, false));
        let alert = [21, 0xfe, 0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 2, 40];
        ways.receive(0, address, &alert, Instant::now());
        let asked = ways.due(&[own], Instant::now()).unwrap();
        assert!(asked.len() == 1 && plain(std::slice::from_ref(&asked[0].2)));
        // Silence does.
        let mut ways = begin();
        let now = Instant::now();
        let wire = |ways: &mut Ways, at| -> Vec<Vec<u8>> {
            ways.due(&[own], now + Duration::from_millis(at)).unwrap().into_iter().map(|(.., p)| p).collect()
        };
        assert!((0..9).all(|i| !plain(&wire(&mut ways, i * 100))));
        assert!(plain(&wire(&mut ways, 1100)));
    }

    #[test]
    fn the_router_is_found_in_the_routes() {
        let v4 = "Iface\tDestination\tGateway\tFlags\nlan0\t0002A8C0\t00000000\t0001\nlan0\t00000000\t0102A8C0\t0003\n";
        assert_eq!(default_v4(v4), Some("192.168.2.1".parse().unwrap()));
        assert_eq!(default_v4("Iface\tDestination\n"), None);
        let zero = "0".repeat(32);
        let routes = format!(
            "20010db8000000000000000000000000 40 {zero} 00 {zero} 00000100 1 0 00000001 lan0\n\
             {zero} 00 {zero} 00 fe800000000000000000000000000001 00000400 1 0 00000003 lan0\n"
        );
        let interfaces = "20010db8000000000000000000000005 07 40 00 00     lan0\n";
        let found = default_v6(&routes, interfaces).unwrap();
        assert_eq!((found.to_string().as_str(), found.scope_id()), ("[fe80::1%7]:5351", 7));
        assert_eq!(default_v6(&routes, ""), None);
    }

    #[test]
    fn a_router_the_device_names_is_asked() {
        let own: SocketAddr = "192.0.2.9:4000".parse().unwrap();
        let router = router_at("192.0.2.1".parse().unwrap(), 3);
        let plan = Plan { gateways: vec![router], ..Default::default() };
        // Not allowed, nobody is asked, whoever is named.
        let mut ways = Ways::new(&[own], Some(Scout::start(plan.clone()))).unwrap();
        assert!(ways.due(&[own], Instant::now()).unwrap().is_empty());
        if !place::behind_vpn() {
            let mut ways = Ways::new(&[own], Some(Scout::start(Plan { router: true, ..plan }))).unwrap();
            let asked = ways.due(&[own], Instant::now()).unwrap();
            assert_eq!(asked.first().map(|(_, to, _)| *to), Some(router));
        }
        let near = router_at("fe80::1".parse().unwrap(), 3);
        assert_eq!(near.to_string(), "[fe80::1%3]:5351");
        assert_eq!(router_at("2001:db8::1".parse().unwrap(), 3).to_string(), "[2001:db8::1]:5351");
    }

    #[test]
    fn a_relay_may_have_a_port_or_not() {
        for (name, address) in [
            ("192.0.2.2", "192.0.2.2:3478"),
            ("192.0.2.2:5000", "192.0.2.2:5000"),
            ("2001:db8::2", "[2001:db8::2]:3478"),
            ("[2001:db8::2]", "[2001:db8::2]:3478"),
            ("[2001:db8::2]:5000", "[2001:db8::2]:5000"),
        ] {
            assert_eq!(resolve(name), [address.parse().unwrap()], "{name}");
        }
    }
}
