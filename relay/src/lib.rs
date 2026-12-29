// SPDX-License-Identifier: GPL-3.0-or-later
//! The relay: it tells a program from where its guest calls. No picture and no sound passes it.
//!
//! The program asks for a port over UDP, from the socket of its call. It learns its own public
//! address and the port, and puts both into the link. The browser of the guest tries that port like
//! every address of the link, with its sealed first packet. The relay hands this packet and the
//! address it came from to the program, which then sends to the guest itself. That opens the
//! firewalls on both sides. The relay never sends anything to a guest.
//!
//! Every message starts with `MAGIC`, a kind and the 16 random bytes by which the program knows
//! its own request again:
//!
//! | Kind | From | Content |
//! |---|---|---|
//! | 1 ask | program | cookie (8), zeros up to 64 bytes |
//! | 2 prove | relay | cookie (8) |
//! | 3 place | relay | the program's address (18), port for the guest (2) |
//! | 4 guest | relay | the guest's address (18), its packet |
//!
//! Only who receives at an address knows the cookie for it, so nobody can have packets sent to
//! somebody else. No answer is longer than the question.

use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::ops::RangeInclusive;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// The port of STUN, which is what a guest sends.
pub const PORT: u16 = 3478;

const MAGIC: [u8; 5] = *b"AMSR\x01";
const ASK: usize = 64;
/// Longer than any first packet of a guest and far shorter than a packet of a picture.
const PACKET: usize = 600;
/// A program which has not asked again for so long is gone.
const GONE: Duration = Duration::from_secs(70);
/// Packets handed on per call and second. A browser repeats what gets lost.
const PACKETS: u32 = 20;
/// Calls of one address at a time.
const CALLS_PER_SOURCE: usize = 8;
/// How long a cookie stays the same. The one before is good as well.
const COOKIE: Duration = Duration::from_secs(120);

pub type Token = [u8; 16];
pub type Cookie = [u8; 8];

/// What the relay tells a program.
#[derive(Debug, PartialEq)]
pub enum Answer<'a> {
    Prove(Cookie),
    Place { own: SocketAddr, port: u16 },
    Guest { from: SocketAddr, packet: &'a [u8] },
}

fn message(kind: u8, token: &Token) -> Vec<u8> {
    [&MAGIC[..], &[kind], token].concat()
}

fn put(address: SocketAddr) -> [u8; 18] {
    let mut b = [0; 18];
    let ip = match address.ip() {
        IpAddr::V4(a) => a.to_ipv6_mapped(),
        IpAddr::V6(a) => a,
    };
    b[..16].copy_from_slice(&ip.octets());
    b[16..].copy_from_slice(&address.port().to_be_bytes());
    b
}

fn get(b: &[u8; 18]) -> SocketAddr {
    let (ip, port) = b.split_first_chunk::<16>().expect("18 bytes");
    SocketAddr::new(Ipv6Addr::from(*ip).to_canonical(), u16::from_be_bytes([port[0], port[1]]))
}

/// The question of a program for a port; the cookie is zero until the relay has told one.
pub fn ask(token: &Token, cookie: &Cookie) -> Vec<u8> {
    let mut b = message(1, token);
    b.extend(cookie);
    b.resize(ASK, 0);
    b
}

fn asked(data: &[u8]) -> Option<(Token, Cookie)> {
    let rest = data.strip_prefix(&MAGIC)?.strip_prefix(&[1])?;
    if data.len() != ASK {
        return None;
    }
    let (token, rest) = rest.split_first_chunk()?;
    Some((*token, *rest.first_chunk()?))
}

/// Reads an answer to the question with this token.
pub fn answer<'a>(data: &'a [u8], token: &Token) -> Option<Answer<'a>> {
    let (kind, rest) = data.strip_prefix(&MAGIC)?.split_first()?;
    let rest = rest.strip_prefix(token)?;
    match kind {
        2 => Some(Answer::Prove(rest.try_into().ok()?)),
        3 => {
            let (own, port) = rest.split_first_chunk()?;
            Some(Answer::Place { own: get(own), port: u16::from_be_bytes(port.try_into().ok()?) })
        }
        4 => {
            let (from, packet) = rest.split_first_chunk()?;
            Some(Answer::Guest { from: get(from), packet })
        }
        _ => None,
    }
}

/// Whether this is the question with which a browser tries an address, and nothing else.
fn is_first_packet(data: &[u8]) -> bool {
    (20..=PACKET).contains(&data.len())
        && data[..2] == [0, 1]
        && usize::from(u16::from_be_bytes([data[2], data[3]])) + 20 == data.len()
        && data[4..8] == [0x21, 0x12, 0xa4, 0x42]
}

/// Who counts as one: an IPv4 address or the IPv6 network of a household.
fn household(address: SocketAddr) -> IpAddr {
    match address.ip().to_canonical() {
        IpAddr::V6(a) => IpAddr::V6(Ipv6Addr::from_bits(a.to_bits() & !u128::from(u64::MAX))),
        v4 => v4,
    }
}

struct Call {
    program: SocketAddr,
    port: u16,
    socket: UdpSocket,
    asked: Instant,
    second: Instant,
    packets: u32,
}

/// All it knows is in memory, and a call is forgotten soon after its program has ended.
pub struct Server {
    socket: UdpSocket,
    ports: RangeInclusive<u16>,
    calls: HashMap<Token, Call>,
    /// Random numbers of this process, for the cookies.
    secret: RandomState,
    started: Instant,
}

/// One socket for IPv6 and IPv4 where the system has both.
fn bind(port: u16) -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, port)).or_else(|e| match e.kind() {
        ErrorKind::AddrInUse | ErrorKind::PermissionDenied => Err(e),
        _ => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)),
    })?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

impl Server {
    /// `port` is for programs, `ports` are for guests, one per call.
    pub fn new(port: u16, ports: RangeInclusive<u16>) -> std::io::Result<Server> {
        Ok(Server {
            socket: bind(port)?,
            ports,
            calls: HashMap::new(),
            secret: RandomState::new(),
            started: Instant::now(),
        })
    }

    pub fn port(&self) -> std::io::Result<u16> {
        Ok(self.socket.local_addr()?.port())
    }

    fn cookie(&self, source: SocketAddr, now: Instant, back: u64) -> Cookie {
        let period = (now - self.started).as_secs() / COOKIE.as_secs() + 1;
        self.secret.hash_one((source, period - back.min(period))).to_be_bytes()
    }

    /// Handles everything that has arrived, waiting up to `limit` for it.
    pub fn serve(&mut self, limit: Duration) -> std::io::Result<()> {
        let timeout = Timespec { tv_sec: limit.as_secs() as _, tv_nsec: limit.subsec_nanos() as _ };
        let mut fds = vec![PollFd::new(&self.socket, PollFlags::IN)];
        fds.extend(self.calls.values().map(|c| PollFd::new(&c.socket, PollFlags::IN)));
        match poll(&mut fds, Some(&timeout)) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
        drop(fds);
        let now = Instant::now();
        self.calls.retain(|_, c| now < c.asked + GONE);
        let mut buf = [0u8; 1500];
        for (token, call) in &mut self.calls {
            // An error on a UDP socket tells of one packet; the next one may be fine.
            for _ in 0..PACKETS {
                let Ok((n, from)) = call.socket.recv_from(&mut buf) else { break };
                if now >= call.second + Duration::from_secs(1) {
                    (call.second, call.packets) = (now, 0);
                }
                if call.packets < PACKETS && is_first_packet(&buf[..n]) {
                    call.packets += 1;
                    let mut told = message(4, token);
                    told.extend(put(from));
                    told.extend(&buf[..n]);
                    let _ = self.socket.send_to(&told, call.program);
                }
            }
        }
        for _ in 0..256 {
            let Ok((n, source)) = self.socket.recv_from(&mut buf) else { break };
            if let Some((token, cookie)) = asked(&buf[..n]) {
                self.place(token, cookie, source, now);
            }
        }
        Ok(())
    }

    fn place(&mut self, token: Token, cookie: Cookie, source: SocketAddr, now: Instant) {
        if ![0, 1].iter().any(|back| self.cookie(source, now, *back) == cookie) {
            let mut told = message(2, &token);
            told.extend(self.cookie(source, now, 0));
            let _ = self.socket.send_to(&told, source);
            return;
        }
        let port = match self.calls.get_mut(&token) {
            Some(call) => {
                // The program may have another address by now.
                (call.program, call.asked) = (source, now);
                call.port
            }
            None => {
                let same = self.calls.values().filter(|c| household(c.program) == household(source));
                if same.count() >= CALLS_PER_SOURCE {
                    return;
                }
                let free = |p: &u16| self.calls.values().all(|c| c.port != *p);
                // Another program may have one of the ports.
                let Some((port, socket)) =
                    self.ports.clone().filter(free).find_map(|p| Some((p, bind(p).ok()?)))
                else {
                    return;
                };
                let call = Call { program: source, port, socket, asked: now, second: now, packets: 0 };
                self.calls.insert(token, call);
                port
            }
        };
        let mut told = message(3, &token);
        told.extend(put(source));
        told.extend(port.to_be_bytes());
        let _ = self.socket.send_to(&told, source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: Token = [7; 16];

    fn server(ports: RangeInclusive<u16>) -> (Server, SocketAddr) {
        let server = Server::new(0, ports).unwrap();
        let address = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), server.port().unwrap());
        (server, address)
    }

    fn socket() -> UdpSocket {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        socket
    }

    /// Sends one message and returns the answer, if there is one.
    fn talk(server: &mut Server, socket: &UdpSocket, to: SocketAddr, data: &[u8]) -> Option<Vec<u8>> {
        socket.send_to(data, to).unwrap();
        server.serve(Duration::from_secs(1)).unwrap();
        receive(socket)
    }

    fn receive(socket: &UdpSocket) -> Option<Vec<u8>> {
        let mut buf = [0; 1500];
        socket.recv_from(&mut buf).ok().map(|(n, _)| buf[..n].to_vec())
    }

    fn register(server: &mut Server, socket: &UdpSocket, to: SocketAddr, token: &Token) -> Option<u16> {
        let first = talk(server, socket, to, &ask(token, &[0; 8]))?;
        let Some(Answer::Prove(cookie)) = answer(&first, token) else { panic!("no cookie") };
        let second = talk(server, socket, to, &ask(token, &cookie))?;
        let Some(Answer::Place { own, port }) = answer(&second, token) else { panic!("no port") };
        assert_eq!(own, socket.local_addr().unwrap());
        Some(port)
    }

    fn first_packet(len: usize) -> Vec<u8> {
        let mut data = vec![0; len];
        data[1] = 1;
        data[2..4].copy_from_slice(&(len as u16 - 20).to_be_bytes());
        data[4..8].copy_from_slice(&[0x21, 0x12, 0xa4, 0x42]);
        data
    }

    #[test]
    fn a_first_packet_reaches_the_program_with_its_source() {
        let (mut server, relay) = server(47000..=47009);
        let (program, guest) = (socket(), socket());
        let port = register(&mut server, &program, relay, &TOKEN).unwrap();
        // Asking again, as every 20 seconds, keeps the port.
        assert_eq!(register(&mut server, &program, relay, &TOKEN), Some(port));
        let packet = first_packet(200);
        let door = SocketAddr::new(relay.ip(), port);
        assert_eq!(talk(&mut server, &guest, door, &packet), None, "a guest gets no answer");
        let told = receive(&program).unwrap();
        let from = guest.local_addr().unwrap();
        assert_eq!(answer(&told, &TOKEN), Some(Answer::Guest { from, packet: &packet }));
        assert_eq!(answer(&told, &[8; 16]), None, "told to another call");
    }

    #[test]
    fn nothing_but_first_packets_passes() {
        let (mut server, relay) = server(47010..=47019);
        let (program, guest) = (socket(), socket());
        let port = register(&mut server, &program, relay, &TOKEN).unwrap();
        let door = SocketAddr::new(relay.ip(), port);
        let mut wrong_length = first_packet(100);
        wrong_length[3] += 4;
        let mut response = first_packet(100);
        response[0] = 1;
        for data in [&b"hello"[..], &[0x80; 200], &first_packet(PACKET + 4), &wrong_length, &response] {
            talk(&mut server, &guest, door, data);
            assert_eq!(receive(&program), None, "{} bytes", data.len());
        }
        for _ in 0..2 * PACKETS {
            guest.send_to(&first_packet(100), door).unwrap();
        }
        while server.serve(Duration::from_millis(20)).is_ok() && {
            let mut b = [0; 1];
            server.calls[&TOKEN].socket.peek_from(&mut b).is_ok()
        } {}
        let passed = std::iter::from_fn(|| receive(&program)).count();
        assert_eq!(passed, PACKETS as usize, "in one second");
    }

    #[test]
    fn a_port_needs_the_cookie_of_the_address() {
        let (mut server, relay) = server(47020..=47029);
        let (one, other) = (socket(), socket());
        let first = talk(&mut server, &one, relay, &ask(&TOKEN, &[0; 8])).unwrap();
        assert!(first.len() < ASK);
        let Some(Answer::Prove(cookie)) = answer(&first, &TOKEN) else { panic!("no cookie") };
        let stolen = talk(&mut server, &other, relay, &ask(&TOKEN, &cookie)).unwrap();
        assert!(matches!(answer(&stolen, &TOKEN), Some(Answer::Prove(c)) if c != cookie));
        assert!(server.calls.is_empty());
        for junk in [&b""[..], b"AMSR", &ask(&TOKEN, &cookie)[..63], &[0; 64]] {
            assert_eq!(talk(&mut server, &one, relay, junk), None);
        }
    }

    #[test]
    fn ports_are_limited_and_come_back() {
        let (mut server, relay) = server(47030..=47049);
        let program = socket();
        for n in 0..CALLS_PER_SOURCE as u8 {
            assert!(register(&mut server, &program, relay, &[n; 16]).is_some());
        }
        assert_eq!(register(&mut server, &program, relay, &[99; 16]), None);
        for call in server.calls.values_mut() {
            call.asked -= GONE;
        }
        server.serve(Duration::ZERO).unwrap();
        assert!(server.calls.is_empty());
        assert!(register(&mut server, &program, relay, &[99; 16]).is_some());
    }

    #[test]
    fn addresses_survive_the_way() {
        for text in ["192.0.2.7:40000", "[2001:db8::7]:9"] {
            let address: SocketAddr = text.parse().unwrap();
            assert_eq!(get(&put(address)), address);
        }
    }
}
