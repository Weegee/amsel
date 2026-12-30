// SPDX-License-Identifier: GPL-3.0-or-later
//! The way through the firewall of the caller's computer, for a guest in the same network which is
//! Amsel itself.
//!
//! Such a firewall lets in only answers, and the caller does not know where to send first. So the
//! guest says where it is, out of the very sockets of its call, to the group of mDNS: that is what
//! ufw lets in by itself, and firewalld in some of its zones. The caller then sends one byte there,
//! and what the guest sends to the call from now on is an answer to it.
//!
//! An announcement is a question for a name nobody has, so that whoever else listens stays silent.
//! The name is sealed with keys of the link, see `link.rs`: it tells the others nothing, not even
//! that it is Amsel.

use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, UdpSocket};
use std::time::Duration;

use rustix::net::{AddressFamily, SocketFlags, SocketType, bind, socket_with, sockopt};

use crate::link::ANNOUNCED;
use crate::place::Segment;

const PORT: u16 = 5353;
const GROUP_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0xfb);

/// What the caller sends to open the way. Nothing of WebRTC begins like this.
pub const OPENER: [u8; 1] = [0xff];

/// A question with one name, and around the name “.local”, an address, the internet.
const HEAD: [u8; 13] = [0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 2 * ANNOUNCED as u8];
const TAIL: [u8; 11] = [5, b'l', b'o', b'c', b'a', b'l', 0, 0, 1, 0, 1];
const QUESTION: usize = HEAD.len() + 2 * ANNOUNCED + TAIL.len();

/// The announcement as mDNS has it.
pub fn question(said: &[u8; ANNOUNCED]) -> Vec<u8> {
    let digits = said.iter().flat_map(|b| [b >> 4, b & 15]);
    let name = digits.map(|d| char::from_digit(d.into(), 16).expect("four bits") as u8);
    HEAD.into_iter().chain(name).chain(TAIL).collect()
}

/// The announcement in a packet, if it looks like one. Everything else in the network does not.
pub fn said(packet: &[u8]) -> Option<[u8; ANNOUNCED]> {
    let name = packet.strip_prefix(&HEAD)?.strip_suffix(&TAIL)?;
    let mut out = [0; ANNOUNCED];
    if name.len() != 2 * out.len() {
        return None;
    }
    for (byte, digits) in out.iter_mut().zip(name.as_chunks::<2>().0) {
        let [high, low] = digits.map(|d| char::from(d).to_digit(16));
        *byte = (high? << 4 | low?) as u8;
    }
    Some(out)
}

/// Sends an announcement out of a socket of the call into its network. The system may refuse, on
/// Android without the permission for the local network; then the call goes on without.
pub fn announce(socket: &UdpSocket, segment: &Segment, said: &[u8; ANNOUNCED]) {
    let group = match segment.own {
        IpAddr::V4(_) => SocketAddr::from((GROUP_V4, PORT)),
        IpAddr::V6(_) => SocketAddrV6::new(GROUP_V6, PORT, 0, segment.index).into(),
    };
    let _ = socket.send_to(&question(said), group);
}

/// How long a guest waits before the next announcement: Wi-Fi loses such packets easily.
pub fn pause(sent: u32) -> Duration {
    Duration::from_millis(200 << sent.min(4))
}

/// Listens in the network of one own address.
pub struct Ear {
    socket: UdpSocket,
    /// The socket of the call which has this address.
    pub at: usize,
    pub segment: Segment,
}

impl Ear {
    /// None if the system does not allow it: then only this way is missing.
    pub fn open(at: usize, segment: Segment) -> Option<Ear> {
        // The port is shared with avahi and others. Bound to the group and not to every address,
        // this socket takes none of the packets which are meant for them alone.
        let family = if segment.own.is_ipv4() { AddressFamily::INET } else { AddressFamily::INET6 };
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let socket = socket_with(family, SocketType::DGRAM, flags, None).ok()?;
        sockopt::set_socket_reuseaddr(&socket, true).ok()?;
        let socket = match segment.own {
            IpAddr::V4(own) => {
                bind(&socket, &SocketAddr::from((GROUP_V4, PORT))).ok()?;
                let socket = UdpSocket::from(socket);
                socket.join_multicast_v4(&GROUP_V4, &own).ok()?;
                socket
            }
            IpAddr::V6(_) => {
                // With the number of the interface it hears that one alone.
                bind(&socket, &SocketAddrV6::new(GROUP_V6, PORT, 0, segment.index)).ok()?;
                let socket = UdpSocket::from(socket);
                socket.join_multicast_v6(&GROUP_V6, segment.index).ok()?;
                socket
            }
        };
        Some(Ear { socket, at, segment })
    }

    pub fn socket(&self) -> &UdpSocket {
        &self.socket
    }

    /// The next announcement and where it came from, without waiting.
    pub fn next(&self) -> Option<([u8; ANNOUNCED], SocketAddr)> {
        // One byte more shows that a packet is longer.
        let mut buf = [0; QUESTION + 1];
        // A busy network must not keep the loop of the call.
        for _ in 0..64 {
            match self.socket.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if let Some(said) = said(&buf[..n]) {
                        return Some((said, SocketAddr::new(from.ip().to_canonical(), from.port())));
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_announcement_is_a_question_for_a_name_nobody_has() {
        let said_by = std::array::from_fn(|i| i as u8 * 7);
        let packet = question(&said_by);
        assert_eq!(packet.len(), QUESTION);
        assert_eq!(said(&packet), Some(said_by));
        // A label has 63 bytes at most, and nothing in it names Amsel.
        assert!(packet[12] <= 63 && !packet.windows(5).any(|w| w == b"amsel"));
    }

    #[test]
    fn anything_else_in_the_network_is_none() {
        let packet = question(&[0xa5; ANNOUNCED]);
        for at in 0..packet.len() {
            assert_eq!(said(&packet[..at]), None, "{at}");
            let mut other = packet.clone();
            other[at] = b'z';
            assert_eq!(said(&other), None, "{at}");
        }
        assert_eq!(said(&[&packet[..], &[0]].concat()), None);
    }

    #[test]
    fn announcements_become_rare() {
        let waits: Vec<u128> = (0..7).map(|sent| pause(sent).as_millis()).collect();
        assert_eq!(waits, [200, 400, 800, 1600, 3200, 3200, 3200]);
    }
}
