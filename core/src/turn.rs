// SPDX-License-Identifier: GPL-3.0-or-later
//! The little of STUN and TURN (RFC 8489 and 8656) which the program itself speaks: asking from
//! where it is seen, and an address on a TURN server which passes the call on.
//!
//! The guest's browser gets access to the same server through the link, so both sides have an
//! address there. The program lets packets in from the server's own address alone.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use aws_lc_rs::{constant_time::verify_slices_are_equal, hmac};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use md5::{Digest, Md5};

const MAGIC: [u8; 4] = [0x21, 0x12, 0xa4, 0x42];
const HEADER: usize = 20;

const BINDING: u16 = 0x001;
const ALLOCATE: u16 = 0x003;
const REFRESH: u16 = 0x004;
const PERMISSION: u16 = 0x008;
const SEND: u16 = 0x016;
const DATA: u16 = 0x017;
const SUCCESS: u16 = 0x100;
const FAILURE: u16 = 0x110;

const USERNAME: u16 = 0x0006;
const INTEGRITY: u16 = 0x0008;
const ERROR: u16 = 0x0009;
const LIFETIME: u16 = 0x000d;
const PEER: u16 = 0x0012;
const CONTENT: u16 = 0x0013;
const REALM: u16 = 0x0014;
const NONCE: u16 = 0x0015;
const RELAYED: u16 = 0x0016;
const FAMILY: u16 = 0x0017;
const TRANSPORT: u16 = 0x0019;
const MAPPED: u16 = 0x0020;

/// How long the access in a link holds; never longer than a day.
pub const ACCESS: Duration = Duration::from_secs(24 * 3600);
/// A permission ends after five minutes, RFC 8656 section 9.
const RENEW: Duration = Duration::from_secs(120);
/// More tries with a new nonce or another failure than this mean that the server does not want.
const REFUSALS: u32 = 4;

pub type Id = [u8; 12];

/// Access to a TURN server for a short time. It goes into the link, so nothing lasting belongs here.
#[derive(Clone, PartialEq, Eq)]
pub struct Access {
    /// A name or an address, with a port or without.
    pub server: String,
    pub user: String,
    pub password: String,
}

/// Never shows what is in it: a debug output may end up in a log.
impl std::fmt::Debug for Access {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Access")
    }
}

impl Access {
    /// Makes access for a day out of the lasting key, as “use-auth-secret” of coturn and others
    /// want it. `now` is in seconds since 1970.
    pub fn from_key(server: &str, key: &str, now: u64) -> Access {
        let user = (now + ACCESS.as_secs()).to_string();
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key.as_bytes());
        let password = STANDARD.encode(hmac::sign(&key, user.as_bytes()));
        Access { server: server.into(), user, password }
    }
}

/// The attributes of a message, each padded to four bytes.
struct Writer(Vec<u8>);

impl Writer {
    fn new(kind: u16, id: &Id) -> Writer {
        let mut b = kind.to_be_bytes().to_vec();
        b.extend([0, 0]);
        b.extend(MAGIC);
        b.extend(id);
        Writer(b)
    }

    fn put(&mut self, kind: u16, value: &[u8]) {
        self.0.extend(kind.to_be_bytes());
        self.0.extend((value.len() as u16).to_be_bytes());
        self.0.extend(value);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        let length = (self.0.len() - HEADER) as u16;
        self.0[2..4].copy_from_slice(&length.to_be_bytes());
    }

    fn address(&mut self, kind: u16, address: SocketAddr) {
        let id: Id = self.0[8..HEADER].try_into().expect("12 bytes");
        let ip = match address.ip() {
            IpAddr::V4(a) => a.octets().to_vec(),
            IpAddr::V6(a) => a.octets().to_vec(),
        };
        let mut value = vec![0, if ip.len() == 4 { 1 } else { 2 }];
        value.extend((address.port() ^ 0x2112).to_be_bytes());
        value.extend(ip.iter().zip(MAGIC.iter().chain(&id)).map(|(a, b)| a ^ b));
        self.put(kind, &value);
    }

    /// Signs what is there. The length in the header counts the signature already.
    fn sign(&mut self, key: &[u8]) {
        self.put(INTEGRITY, &[0; 20]);
        let end = self.0.len() - 24;
        let sum = signature(key, &self.0[..end]);
        self.0[end + 4..].copy_from_slice(&sum);
    }
}

fn signature(key: &[u8], text: &[u8]) -> [u8; 20] {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key);
    hmac::sign(&key, text).as_ref().try_into().expect("SHA-1 has 20 bytes")
}

/// A message as it came. Nothing in it is believed yet.
struct Message<'a> {
    kind: u16,
    id: Id,
    data: &'a [u8],
}

impl<'a> Message<'a> {
    fn read(data: &'a [u8]) -> Option<Self> {
        let length = usize::from(u16::from_be_bytes(data.get(2..4)?.try_into().ok()?));
        if data.len() < HEADER || data[4..8] != MAGIC || data.len() != HEADER + length {
            return None;
        }
        let kind = u16::from_be_bytes([data[0], data[1]]);
        Some(Message { kind, id: data[8..HEADER].try_into().ok()?, data })
    }

    /// Where an attribute begins, and what it says.
    fn find(&self, wanted: u16) -> Option<(usize, &'a [u8])> {
        let mut at = HEADER;
        while let Some(head) = self.data.get(at..at + 4) {
            let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
            let value = self.data.get(at + 4..at + 4 + length)?;
            if u16::from_be_bytes([head[0], head[1]]) == wanted {
                return Some((at, value));
            }
            at += 4 + length.next_multiple_of(4);
        }
        None
    }

    fn get(&self, wanted: u16) -> Option<&'a [u8]> {
        self.find(wanted).map(|(_, value)| value)
    }

    fn address(&self, wanted: u16) -> Option<SocketAddr> {
        let value = self.get(wanted)?;
        let port = u16::from_be_bytes([*value.get(2)?, *value.get(3)?]) ^ 0x2112;
        let mut ip = value[4..].to_vec();
        ip.iter_mut().zip(MAGIC.iter().chain(&self.id)).for_each(|(a, b)| *a ^= b);
        let ip = match value[1] {
            1 => IpAddr::from(<[u8; 4]>::try_from(ip).ok()?),
            2 => IpAddr::from(<[u8; 16]>::try_from(ip).ok()?),
            _ => return None,
        };
        Some(SocketAddr::new(ip, port))
    }

    fn error(&self) -> u16 {
        let value = self.get(ERROR).unwrap_or_default();
        value.get(2..4).map_or(0, |v| u16::from(v[0] & 7) * 100 + u16::from(v[1]))
    }

    fn signed(&self, key: &[u8]) -> bool {
        let Some((at, sum)) = self.find(INTEGRITY) else { return false };
        // As the signer saw it: the length ends with the signature.
        let mut text = self.data[..at].to_vec();
        text[2..4].copy_from_slice(&((at + 24 - HEADER) as u16).to_be_bytes());
        verify_slices_are_equal(&signature(key, &text), sum).is_ok()
    }
}

/// Asks a STUN server from where it sees this device.
pub fn question(id: &Id) -> Vec<u8> {
    Writer::new(BINDING, id).0
}

/// What a STUN server says to the question with this number.
pub fn place(data: &[u8], id: &Id) -> Option<SocketAddr> {
    let m = Message::read(data).filter(|m| m.kind == BINDING | SUCCESS && m.id == *id)?;
    m.address(MAPPED)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    /// The first question; the server answers with its realm and a nonce.
    Knock,
    Allocate,
    Permit,
    /// The way is there.
    Open,
    Refused,
    /// The key is right, but the server passes nothing on between two of its own addresses.
    Forbidden,
}

/// What came from the TURN server.
pub enum Came {
    /// An answer to an own question; ask on at once if there is something to ask.
    Answer,
    /// A packet from `from`, which lies at these bytes.
    Packet { from: SocketAddr, at: std::ops::Range<usize> },
}

/// An address on a TURN server.
pub struct Allocation {
    access: Access,
    v4: bool,
    step: Step,
    /// The number of the open question.
    id: Id,
    realm: Vec<u8>,
    nonce: Vec<u8>,
    key: Vec<u8>,
    address: Option<SocketAddr>,
    /// Whether the open question renews the allocation, not the permission.
    renewing: bool,
    refusals: u32,
}

impl Allocation {
    pub fn new(access: Access, v4: bool) -> Allocation {
        Allocation {
            access,
            v4,
            step: Step::Knock,
            id: [0; 12],
            realm: Vec::new(),
            nonce: Vec::new(),
            key: Vec::new(),
            address: None,
            renewing: false,
            refusals: 0,
        }
    }

    pub fn access(&self) -> &Access {
        &self.access
    }

    /// The address on the server, once packets get through to it.
    pub fn address(&self) -> Option<SocketAddr> {
        self.address.filter(|_| self.step == Step::Open)
    }

    pub fn refused(&self) -> bool {
        matches!(self.step, Step::Refused | Step::Forbidden)
    }

    /// Whether the server took the key, and then did not let both sides meet.
    pub fn forbidden(&self) -> bool {
        self.step == Step::Forbidden
    }

    /// The way to the server is gone, and the address there with it.
    pub fn end(&mut self) {
        self.step = Step::Refused;
    }

    /// The question which is due. `id` is fresh; a repeated question may have a new number.
    pub fn ask(&mut self, id: Id) -> Vec<u8> {
        self.id = id;
        let mut w;
        match self.step {
            Step::Knock | Step::Allocate | Step::Refused | Step::Forbidden => {
                w = Writer::new(ALLOCATE, &id);
                w.put(TRANSPORT, &[17, 0, 0, 0]);
                if !self.v4 {
                    w.put(FAMILY, &[2, 0, 0, 0]);
                }
            }
            Step::Open if self.renewing => {
                w = Writer::new(REFRESH, &id);
                w.put(LIFETIME, &600u32.to_be_bytes());
            }
            Step::Permit | Step::Open => {
                w = Writer::new(PERMISSION, &id);
                // The guest's address there is not known yet, and the port does not matter.
                let own = self.address.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |a| a.ip());
                w.address(PEER, SocketAddr::new(own, 0));
            }
        }
        if !self.key.is_empty() {
            w.put(USERNAME, self.access.user.as_bytes());
            w.put(REALM, &self.realm);
            w.put(NONCE, &self.nonce);
            w.sign(&self.key);
        }
        w.0
    }

    /// Reads what came from the server, and for an answer when to ask next: None means at once,
    /// or never after a refusal.
    pub fn receive(&mut self, data: &[u8]) -> Option<(Came, Option<Duration>)> {
        let m = Message::read(data)?;
        if m.kind == DATA {
            let from = m.address(PEER)?;
            let (at, value) = m.find(CONTENT)?;
            return Some((Came::Packet { from, at: at + 4..at + 4 + value.len() }, None));
        }
        if m.id != self.id || m.kind & FAILURE < SUCCESS {
            return None;
        }
        if m.kind & FAILURE == FAILURE {
            self.failed(&m);
            return Some((Came::Answer, None));
        }
        // Without the signature anybody could name an address.
        if !m.signed(&self.key) {
            return None;
        }
        self.refusals = 0;
        match (self.step, m.kind ^ SUCCESS) {
            (Step::Allocate, ALLOCATE) => {
                self.address = Some(m.address(RELAYED)?);
                self.step = Step::Permit;
                Some((Came::Answer, None))
            }
            (Step::Permit, PERMISSION) => {
                self.step = Step::Open;
                self.renewing = true;
                Some((Came::Answer, Some(RENEW)))
            }
            // Both are renewed in turn, so each every four minutes; an allocation holds for ten.
            (Step::Open, REFRESH | PERMISSION) => {
                self.renewing = !self.renewing;
                Some((Came::Answer, Some(RENEW)))
            }
            _ => None,
        }
    }

    fn failed(&mut self, m: &Message<'_>) {
        self.refusals += 1;
        let fresh = m.get(NONCE).filter(|n| !n.is_empty() && n.len() <= 763);
        match (m.error(), fresh) {
            // The first answer, and 438 whenever the nonce has become old.
            (401 | 438, Some(nonce))
                if self.refusals < REFUSALS && (m.error() == 438 || self.key.is_empty()) =>
            {
                self.nonce = nonce.to_vec();
                if let Some(realm) = m.get(REALM).filter(|r| r.len() <= 763) {
                    self.realm = realm.to_vec();
                }
                let text = [
                    self.access.user.as_bytes(),
                    b":",
                    &self.realm[..],
                    b":",
                    self.access.password.as_bytes(),
                ];
                self.key = Md5::digest(text.concat()).to_vec();
                if self.step == Step::Knock {
                    self.step = Step::Allocate;
                }
            }
            _ if self.step == Step::Permit => self.step = Step::Forbidden,
            _ => self.step = Step::Refused,
        }
    }

    /// Wraps a packet for the server, which passes it on to `to`.
    pub fn wrap(&self, to: SocketAddr, data: &[u8], id: &Id) -> Vec<u8> {
        let mut w = Writer::new(SEND, id);
        w.address(PEER, to);
        w.put(CONTENT, data);
        w.0
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    const ID: Id = [7; 12];

    /// The answer of a STUN server to this question.
    pub fn seen(question: &[u8], address: SocketAddr) -> Vec<u8> {
        let mut w = Writer::new(BINDING | SUCCESS, question[8..HEADER].try_into().unwrap());
        w.address(MAPPED, address);
        w.0
    }

    /// A TURN server on this computer until the test ends. It knows one user and lets everybody
    /// meet, which is enough for the ways of a call.
    /// With `covered` it speaks DTLS alone, otherwise it knows none and stays silent then.
    pub fn server(covered: bool) -> (Access, std::sync::mpsc::Sender<()>) {
        use crate::cover::tests::Server;
        use std::collections::HashMap;
        use std::net::UdpSocket;
        let open = || {
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.set_nonblocking(true).unwrap();
            socket
        };
        let socket = open();
        let mut access = access();
        access.server = socket.local_addr().unwrap().to_string();
        let key = Md5::digest(format!("{}:example.org:{}", access.user, access.password)).to_vec();
        let (stop, stopped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut places: Vec<(SocketAddr, UdpSocket)> = Vec::new();
            let mut buf = [0; 2000];
            let mut covers: HashMap<SocketAddr, Server> = HashMap::new();
            let say = |covers: &mut HashMap<SocketAddr, Server>, to: SocketAddr, data: Vec<u8>| {
                let packets = if covered { covers.get_mut(&to).unwrap().send(&data) } else { vec![data] };
                packets.iter().for_each(|p| assert_eq!(socket.send_to(p, to).unwrap(), p.len()));
            };
            while stopped.try_recv() != Err(std::sync::mpsc::TryRecvError::Disconnected) {
                while let Ok((n, from)) = socket.recv_from(&mut buf) {
                    let mut data = buf[..n].to_vec();
                    if covered {
                        let (mut told, back) = covers.entry(from).or_insert_with(Server::new).receive(&data);
                        back.iter().for_each(|p| assert_eq!(socket.send_to(p, from).unwrap(), p.len()));
                        let Some(message) = told.pop() else { continue };
                        data = message;
                    }
                    let Some(m) = Message::read(&data) else { continue };
                    if m.kind == SEND {
                        let (_, place) = places.iter().find(|(owner, _)| *owner == from).unwrap();
                        let _ = place.send_to(m.get(CONTENT).unwrap(), m.address(PEER).unwrap());
                        continue;
                    }
                    if !m.signed(&key) {
                        say(&mut covers, from, answer(m.kind | FAILURE, &m.id, &[], refusal(401)));
                        continue;
                    }
                    if m.kind == ALLOCATE && places.iter().all(|(owner, _)| *owner != from) {
                        places.push((from, open()));
                    }
                    let (_, place) = places.iter().find(|(owner, _)| *owner == from).unwrap();
                    let own = place.local_addr().unwrap();
                    let said = answer(m.kind | SUCCESS, &m.id, &key, |w| w.address(RELAYED, own));
                    say(&mut covers, from, said);
                }
                for (owner, place) in &places {
                    while let Ok((n, from)) = place.recv_from(&mut buf) {
                        let mut w = Writer::new(DATA, &ID);
                        w.address(PEER, from);
                        w.put(CONTENT, &buf[..n]);
                        say(&mut covers, *owner, w.0);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        (access, stop)
    }

    fn access() -> Access {
        Access::from_key("192.0.2.2", "north", 1_700_000_000)
    }

    #[test]
    fn access_is_made_as_the_servers_expect_it() {
        // printf 1700086400 | openssl dgst -sha1 -hmac north -binary | base64
        let a = access();
        assert_eq!((a.user.as_str(), a.password.as_str()), ("1700086400", "K+RlgFj3QLvB7WAVHfjfgMgyBeA="));
        assert_eq!(format!("{a:?}"), "Access");
    }

    #[test]
    fn a_place_is_read_only_from_the_own_question() {
        for seen in ["203.0.113.9:40000", "[2001:db8::9]:40000"] {
            let seen = seen.parse().unwrap();
            let mut w = Writer::new(BINDING | SUCCESS, &ID);
            w.put(0x8022, b"odd");
            w.address(MAPPED, seen);
            assert_eq!(place(&w.0, &ID), Some(seen));
            assert_eq!(place(&w.0, &[8; 12]), None);
            for end in 0..w.0.len() {
                assert_eq!(place(&w.0[..end], &ID), None);
            }
        }
        assert_eq!(place(&question(&ID), &ID), None);
    }

    /// The example with a lasting password in RFC 5769, section 2.4.
    #[test]
    fn a_signature_is_as_in_the_rfc() {
        let key = Md5::digest("\u{30de}\u{30c8}\u{30ea}\u{30c3}\u{30af}\u{30b9}:example.org:TheMatrIX");
        let id = [0x78, 0xad, 0x34, 0x33, 0xc6, 0xad, 0x72, 0xc0, 0x29, 0xda, 0x41, 0x2e];
        let mut w = Writer::new(BINDING, &id);
        w.put(USERNAME, "\u{30de}\u{30c8}\u{30ea}\u{30c3}\u{30af}\u{30b9}".as_bytes());
        w.put(NONCE, b"f//499k954d6OL34oL9FSTvy64sA");
        w.put(REALM, b"example.org");
        w.sign(&key);
        assert_eq!(w.0[w.0.len() - 20..][..4], [0xf6, 0x70, 0x24, 0x65]);
        assert!(Message::read(&w.0).unwrap().signed(&key));
        *w.0.last_mut().unwrap() ^= 1;
        assert!(!Message::read(&w.0).unwrap().signed(&key));
    }

    fn answer(kind: u16, id: &Id, key: &[u8], fill: impl Fn(&mut Writer)) -> Vec<u8> {
        let mut w = Writer::new(kind, id);
        fill(&mut w);
        if !key.is_empty() {
            w.sign(key);
        }
        w.0
    }

    fn refusal(code: u16) -> impl Fn(&mut Writer) {
        move |w| {
            w.put(ERROR, &[0, 0, (code / 100) as u8, (code % 100) as u8]);
            w.put(REALM, b"example.org");
            w.put(NONCE, b"once");
        }
    }

    #[test]
    fn an_allocation_opens_step_by_step() {
        let seat: SocketAddr = "192.0.2.2:50000".parse().unwrap();
        let mut a = Allocation::new(access(), true);
        assert!(Message::read(&a.ask(ID)).unwrap().get(USERNAME).is_none());
        a.receive(&answer(ALLOCATE | FAILURE, &ID, &[], refusal(401))).unwrap();
        let asked = a.ask(ID);
        let key = a.key.clone();
        assert!(Message::read(&asked).unwrap().signed(&key));
        let good = |w: &mut Writer| w.address(RELAYED, seat);
        assert!(a.receive(&answer(ALLOCATE | SUCCESS, &ID, b"other", good)).is_none());
        a.receive(&answer(ALLOCATE | SUCCESS, &ID, &key, good)).unwrap();
        assert_eq!(a.address(), None);
        let asked = a.ask(ID);
        let peer = Message::read(&asked).unwrap().address(PEER).unwrap();
        assert_eq!(peer.ip(), seat.ip());
        let (_, next) = a.receive(&answer(PERMISSION | SUCCESS, &ID, &key, |_| ())).unwrap();
        assert_eq!((a.address(), next), (Some(seat), Some(RENEW)));
        for kind in [REFRESH, PERMISSION, REFRESH] {
            assert_eq!(Message::read(&a.ask(ID)).unwrap().kind, kind);
            a.receive(&answer(kind | SUCCESS, &ID, &key, |_| ())).unwrap();
        }
        // An old nonce is replaced, and the call goes on.
        a.ask(ID);
        a.receive(&answer(PERMISSION | FAILURE, &ID, &[], refusal(438))).unwrap();
        assert_eq!(a.address(), Some(seat));
    }

    #[test]
    fn a_wrong_key_ends_the_questions() {
        let mut a = Allocation::new(access(), true);
        for _ in 0..2 {
            a.ask(ID);
            a.receive(&answer(ALLOCATE | FAILURE, &ID, &[], refusal(401))).unwrap();
        }
        assert!(a.refused() && !a.forbidden() && a.address().is_none());
    }

    #[test]
    fn a_server_may_keep_both_sides_apart() {
        let mut a = Allocation::new(access(), true);
        a.ask(ID);
        a.receive(&answer(ALLOCATE | FAILURE, &ID, &[], refusal(401))).unwrap();
        a.ask(ID);
        let good = |w: &mut Writer| w.address(RELAYED, "192.0.2.2:50000".parse().unwrap());
        let key = a.key.clone();
        a.receive(&answer(ALLOCATE | SUCCESS, &ID, &key, good)).unwrap();
        a.ask(ID);
        a.receive(&answer(PERMISSION | FAILURE, &ID, &[], refusal(403))).unwrap();
        assert!(a.refused() && a.forbidden() && a.address().is_none());
    }

    #[test]
    fn a_packet_goes_through_unchanged() {
        let guest: SocketAddr = "192.0.2.2:50001".parse().unwrap();
        let mut a = Allocation::new(access(), true);
        for data in [&b"five!"[..], &[0; 1200]] {
            let mut sent = a.wrap(guest, data, &ID);
            assert_eq!(Message::read(&sent).unwrap().address(PEER), Some(guest));
            sent[..2].copy_from_slice(&DATA.to_be_bytes());
            let Some((Came::Packet { from, at }, _)) = a.receive(&sent) else { panic!("a packet") };
            assert_eq!((from, &sent[at]), (guest, data));
        }
    }

    #[test]
    fn junk_is_no_answer() {
        let mut a = Allocation::new(access(), true);
        let mut data = answer(ALLOCATE | FAILURE, &ID, &[], refusal(401));
        for at in 0..data.len() {
            for value in [0, 1, 0x7f, 0xff] {
                let before = std::mem::replace(&mut data[at], value);
                let _ = a.receive(&data);
                let _ = place(&data, &ID);
                data[at] = before;
            }
        }
    }
}
