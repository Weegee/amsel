// SPDX-License-Identifier: GPL-3.0-or-later
//! Where this device is in its networks: from which of its addresses the internet is reached, and
//! which others only the home network may see.
//!
//! With a VPN the system sends everything into a tunnel, often except what goes to the home
//! network. A call then needs both: the address of the tunnel for the internet and the one of the
//! Wi-Fi for a device beside this one. What the VPN hides stays hidden: of an interface outside of
//! the tunnel only a private address is ever used, and only towards private addresses. So neither
//! a link, a guest nor a STUN server learns the public address of that connection.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, UdpSocket};
use std::time::{Duration, Instant};

/// Addresses for the home network beside the ones for the internet: each is one more to try.
const NEAR: usize = 2;
/// Routes which are remembered.
const ROUTES: usize = 64;
/// How often a running call looks whether a VPN has come or gone.
const LOOK: Duration = Duration::from_secs(1);

/// What an interface is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Wlan,
    Lan,
    Mobile,
    Tunnel,
    /// Of containers, virtual machines and whatever else is no way to a guest.
    Other,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Wlan => "wlan",
            Kind::Lan => "lan",
            Kind::Mobile => "mobile",
            Kind::Tunnel => "tunnel",
            Kind::Other => "other",
        }
    }

    /// Android shows its apps no more than the name and the flags.
    fn of(name: &str, point_to_point: bool) -> Kind {
        let is = |prefixes: &[&str]| prefixes.iter().any(|p| name.starts_with(p));
        // On a network with IPv6 alone the system translates IPv4 in an interface which looks like
        // a tunnel and is none: “v4-wlan0”, “clat4”. “sit” carries IPv6 over IPv4 and hides nothing.
        if let Some(below) = name.strip_prefix("v4-") {
            return Kind::of(below, false);
        }
        if is(&["clat", "sit"]) {
            Kind::Other
        } else if is(&["ww", "rmnet", "ccmni"]) {
            Kind::Mobile
        } else if point_to_point || is(&["tun", "tap", "wg", "ppp", "ipsec"]) {
            Kind::Tunnel
        } else if is(&["wl", "swlan", "ap"]) {
            Kind::Wlan
        } else if is(&["en", "eth", "bond", "team", "usb", "rndis"])
            || name.strip_prefix("br").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        {
            Kind::Lan
        } else {
            Kind::Other
        }
    }
}

/// An address of this device.
#[derive(Clone, Debug)]
struct Own {
    ip: IpAddr,
    /// Which part of the address names the network.
    mask: Option<IpAddr>,
    name: String,
    kind: Kind,
}

/// The address in what the system hands out, if it is one of the internet.
///
/// # Safety
/// `at` has to point to an address of the size its family says.
unsafe fn read(at: *const libc::sockaddr) -> Option<IpAddr> {
    // SAFETY: as above.
    unsafe {
        match libc::c_int::from((*at).sa_family) {
            libc::AF_INET => {
                let address = at.cast::<libc::sockaddr_in>().read_unaligned();
                Some(Ipv4Addr::from(address.sin_addr.s_addr.to_ne_bytes()).into())
            }
            libc::AF_INET6 => {
                let address = at.cast::<libc::sockaddr_in6>().read_unaligned();
                Some(Ipv6Addr::from(address.sin6_addr.s6_addr).into())
            }
            _ => None,
        }
    }
}

/// The addresses of all interfaces which are up, without the loopback. Empty if the system does
/// not tell.
fn addresses() -> Vec<Own> {
    let mut found = Vec::new();
    let mut first: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills in a list which stays valid until freeifaddrs. Every entry is read
    // only up to there, and an address only as the type its family says.
    unsafe {
        if libc::getifaddrs(&mut first) != 0 {
            return found;
        }
        let mut next = first;
        while let Some(entry) = next.as_ref() {
            next = entry.ifa_next;
            let flags = entry.ifa_flags as libc::c_int;
            if entry.ifa_addr.is_null() || flags & libc::IFF_UP == 0 || flags & libc::IFF_LOOPBACK != 0 {
                continue;
            }
            let Some(ip) = read(entry.ifa_addr) else { continue };
            let mask = entry.ifa_netmask.as_ref().and_then(|mask| read(mask));
            let name = std::ffi::CStr::from_ptr(entry.ifa_name).to_string_lossy().into_owned();
            let kind = Kind::of(&name, flags & libc::IFF_POINTOPOINT != 0);
            found.push(Own { ip, mask, name, kind });
        }
        libc::freeifaddrs(first);
    }
    found
}

/// The own address the system would send from to get to `to`. Nothing is sent to find it:
/// connecting a UDP socket only chooses the route and with it the source address.
fn source(to: IpAddr) -> Option<IpAddr> {
    let any: IpAddr = if to.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let socket = UdpSocket::bind((any, 0)).ok()?;
    socket.connect((to, 9)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// The first stable global IPv6 address of this interface in the text of /proc/net/if_inet6; a
/// temporary privacy address only if there is no other.
fn stable_ipv6(text: &str, interface: &str) -> Option<Ipv6Addr> {
    let usable = text.lines().filter_map(|line| {
        let mut columns = line.split_whitespace();
        let address = Ipv6Addr::from(u128::from_str_radix(columns.next()?, 16).ok()?);
        let scope = u8::from_str_radix(columns.nth(2)?, 16).ok()?;
        let flags = u8::from_str_radix(columns.next()?, 16).ok()?;
        // Deprecated, tentative and duplicate addresses do not work.
        let works = scope == 0 && global(address) && flags & 0x68 == 0 && columns.next()? == interface;
        works.then_some((flags & 1, address))
    });
    usable.min_by_key(|(temporary, _)| *temporary).map(|(_, address)| address)
}

fn global(ip: Ipv6Addr) -> bool {
    ip.segments()[0] & 0xe000 == 0x2000
}

/// Whether an address belongs to a home network or this device, never to the internet.
pub fn is_near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_private() || a.is_link_local() || a.is_loopback(),
        IpAddr::V6(a) => a.is_loopback() || a.is_unique_local() || a.is_unicast_link_local(),
    }
}

/// The Wi-Fi or cable an own address belongs to.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub own: IpAddr,
    mask: Option<IpAddr>,
    /// The number of the interface.
    pub index: u32,
}

impl Segment {
    /// None for a tunnel, a mobile network and an IPv4 address of the internet.
    pub fn of(own: IpAddr) -> Option<Segment> {
        let found = addresses().into_iter().find(|o| o.ip == own)?;
        let home = matches!(found.kind, Kind::Wlan | Kind::Lan) && (own.is_ipv6() || is_near(own));
        let name = std::ffi::CString::new(found.name).ok().filter(|_| home)?;
        // SAFETY: only reads the name, which ends with a zero.
        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        (index != 0).then_some(Segment { own, mask: found.mask, index })
    }

    #[cfg(test)]
    pub fn test(own: &str, mask: &str) -> Segment {
        Segment { own: own.parse().unwrap(), mask: mask.parse().ok(), index: 1 }
    }

    /// Whether this address is in the same network.
    pub fn holds(&self, other: IpAddr) -> bool {
        match (self.own, self.mask, other) {
            (IpAddr::V4(own), Some(IpAddr::V4(mask)), IpAddr::V4(other)) => {
                is_near(other.into()) && own.to_bits() & mask.to_bits() == other.to_bits() & mask.to_bits()
            }
            // An address given out by a router comes without its network, which is the first half.
            (IpAddr::V6(own), _, IpAddr::V6(other)) => own.segments()[..4] == other.segments()[..4],
            _ => false,
        }
    }
}

/// What a VPN does to a call.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Vpn {
    #[default]
    Off,
    /// The internet is behind a tunnel, the home network is not.
    On,
    /// The tunnel takes what goes to the home network as well, or the VPN blocks it.
    Closed,
}

impl Vpn {
    pub fn word(self) -> &'static str {
        match self {
            Vpn::Off => "off",
            Vpn::On => "on",
            Vpn::Closed => "closed",
        }
    }
}

/// The addresses a call uses.
#[derive(Default, Debug)]
pub struct Place {
    /// From these the internet is reached: the way out of the system.
    pub outward: Vec<IpAddr>,
    /// Private ones of other interfaces, for private addresses alone.
    pub near: Vec<IpAddr>,
    pub vpn: Vpn,
    /// Of every address of this device, also those which are not used.
    kinds: HashMap<IpAddr, Kind>,
    /// Whether the way to this address begins at one of `near`.
    routes: HashMap<IpAddr, bool>,
}

impl Place {
    /// Looks where this device is now, on its way to these addresses of the other side.
    pub fn find(toward: &[IpAddr]) -> Place {
        let table = std::fs::read_to_string("/proc/net/if_inet6").ok();
        // Android keeps the table from its apps; there it is the address the system would take.
        let steady = |own: &Own, taken| table.as_ref().map_or(Some(taken), |t| stable_ipv6(t, &own.name));
        Self::choose(&addresses(), source, steady, toward)
    }

    /// The addresses the person has named; nothing is added to them.
    pub fn named(outward: Vec<IpAddr>) -> Place {
        let Place { vpn, kinds, .. } = Self::find(&[]);
        Place { outward, vpn, kinds, ..Default::default() }
    }

    fn choose(
        own: &[Own],
        source: impl Fn(IpAddr) -> Option<IpAddr>,
        steady: impl Fn(&Own, Ipv6Addr) -> Option<Ipv6Addr>,
        toward: &[IpAddr],
    ) -> Place {
        let at = |ip: IpAddr| own.iter().find(|o| o.ip == ip);
        let tunneled = |ip: IpAddr| at(ip).is_some_and(|o| o.kind == Kind::Tunnel);
        // Addresses for documentation: they lead where everything unknown goes.
        let v4 = source(Ipv4Addr::new(192, 0, 2, 1).into());
        let v6 = source(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1).into());
        let hidden = [v4, v6].into_iter().flatten().any(tunneled);
        let mut place = Place { kinds: own.iter().map(|o| (o.ip, o.kind)).collect(), ..Default::default() };
        for ip in [v4, v6].into_iter().flatten().filter(|ip| !hidden || tunneled(*ip)) {
            let ip = match ip {
                IpAddr::V4(_) => Some(ip),
                IpAddr::V6(a) => {
                    at(ip).map_or(Some(a), |o| steady(o, a)).filter(|a| global(*a)).map(Into::into)
                }
            };
            place.outward.extend(ip);
        }
        let mut add = |ip: IpAddr| {
            if is_near(ip) && !place.outward.contains(&ip) && !place.near.contains(&ip) {
                place.near.push(ip);
            }
        };
        // As a guest: the address the system takes for each address of the other side at home.
        toward.iter().filter(|to| is_near(**to)).filter_map(|to| source(*to)).for_each(&mut add);
        let mut shut = false;
        for o in own.iter().filter(|o| matches!(o.kind, Kind::Wlan | Kind::Lan)) {
            let IpAddr::V4(ip) = o.ip else { continue };
            if !ip.is_private() {
                continue;
            }
            // A neighbour has to be reached from here. One of two may not be an address for a device.
            let beside = [1, u32::MAX].map(|step| Ipv4Addr::from(u32::from(ip).wrapping_add(step)));
            if beside.iter().any(|to| source((*to).into()) == Some(o.ip)) {
                add(o.ip);
            } else {
                shut = true;
            }
        }
        place.near.truncate(NEAR);
        place.vpn = match hidden {
            false => Vpn::Off,
            true if shut && place.near.is_empty() => Vpn::Closed,
            true => Vpn::On,
        };
        place
    }

    /// Whether a packet may go from this own address to the other one. An address of the home
    /// network speaks with that network alone, and with a VPN the tunnel leaves it to that address:
    /// there a packet would carry the address of the tunnel, and no answer comes back.
    pub fn allows(&mut self, own: IpAddr, other: IpAddr) -> bool {
        if self.near.contains(&own) {
            return is_near(other);
        }
        if self.vpn == Vpn::Off || self.near.is_empty() || !is_near(other) {
            return true;
        }
        if self.routes.len() >= ROUTES && !self.routes.contains_key(&other) {
            self.routes.clear();
        }
        let near = &self.near;
        !*self.routes.entry(other).or_insert_with(|| source(other).is_some_and(|ip| near.contains(&ip)))
    }

    /// What the interface with this address is.
    pub fn kind(&self, ip: IpAddr) -> Option<Kind> {
        self.kinds.get(&ip).copied()
    }

    /// Whether the way out has changed since: a VPN came or went, or an address is gone. None
    /// while there is no network at all.
    pub fn changed(&self) -> Option<bool> {
        let now = Self::find(&[]);
        if now.outward.is_empty() && now.near.is_empty() {
            return None;
        }
        let gone = self.outward.iter().any(|ip| !now.kinds.contains_key(ip));
        Some(gone || (now.vpn == Vpn::Off) != (self.vpn == Vpn::Off))
    }

    /// What is here now, if a VPN has come or gone since.
    fn turned(&self) -> Option<Place> {
        let now = Self::find(&[]);
        ((now.vpn == Vpn::Off) != (self.vpn == Vpn::Off)).then_some(now)
    }

    /// Whether an answer from the address `own`, which leaves from `back` as the system would send
    /// it now, takes the same kind of way as the packet it answers. One with the address of the
    /// Wi-Fi which goes into a tunnel is lost, and the other way round.
    fn arrives(&self, own: IpAddr, back: Option<IpAddr>) -> bool {
        let tunneled = |ip| self.kind(ip) == Some(Kind::Tunnel);
        back.is_some_and(|back| tunneled(back) == tunneled(own))
    }

    /// The same addresses for the same ways.
    pub fn same(&self, other: &Place) -> bool {
        (&self.outward, &self.near, self.vpn) == (&other.outward, &other.near, other.vpn)
    }
}

/// What a VPN which comes or goes during a call does to it: packets may still arrive at the old
/// address, yet the answers take the new way with that address and get lost. Where the system does
/// not check the way back itself (as systemd sets it up), such packets would pass for a sign that
/// the call is alive: nothing would be tried, and nobody told.
#[derive(Default)]
pub struct Turned {
    looked: Option<Instant>,
    /// Since a VPN has come or gone: what is here now, and the way back to each address heard.
    now: Option<(Place, HashMap<IpAddr, Option<IpAddr>>)>,
}

impl Turned {
    /// Whether a packet which came from `other` to `own` can still be answered.
    pub fn answers(&mut self, place: &Place, own: IpAddr, other: IpAddr, now: Instant) -> bool {
        if self.looked.is_none_or(|looked| now >= looked + LOOK) {
            self.looked = Some(now);
            self.now = place.turned().map(|here| (here, HashMap::new()));
        }
        let Some((here, routes)) = &mut self.now else { return true };
        if routes.len() >= ROUTES && !routes.contains_key(&other) {
            routes.clear();
        }
        here.arrives(own, *routes.entry(other).or_insert_with(|| source(other)))
    }
}

/// Whether a VPN takes what goes to the internet.
pub fn behind_vpn() -> bool {
    Place::find(&[]).vpn != Vpn::Off
}

#[cfg(test)]
mod tests {
    use super::*;

    const WLAN: &str = "192.168.1.5";
    const TUNNEL: &str = "10.64.0.2";
    const PUBLIC: &str = "2001:db8:1::5";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    fn own(list: &[(&str, &str, bool)]) -> Vec<Own> {
        let own = |&(name, address, p2p): &(&str, &str, bool)| Own {
            ip: ip(address),
            mask: None,
            name: name.into(),
            kind: Kind::of(name, p2p),
        };
        list.iter().map(own).collect()
    }

    /// Chooses with routes as pairs of the beginning of an address and the source for it.
    fn choose(list: &[Own], routes: &[(&str, &str)], toward: &[&str]) -> Place {
        let source = |to: IpAddr| {
            let to = to.to_string();
            routes.iter().find(|(prefix, _)| to.starts_with(prefix)).map(|(_, from)| ip(from))
        };
        let toward: Vec<IpAddr> = toward.iter().map(|t| ip(t)).collect();
        Place::choose(list, source, |_, taken| Some(taken), &toward)
    }

    fn phone() -> Vec<Own> {
        own(&[
            ("wlan0", WLAN, false),
            ("wlan0", PUBLIC, false),
            ("tun1", TUNNEL, true),
            ("tun1", "fc00:bbbb::2", true),
            ("rmnet1", "10.33.0.7", false),
            ("docker0", "172.17.0.1", false),
        ])
    }

    #[test]
    fn a_vpn_hides_all_but_the_private_address() {
        // The home network is not in the tunnel, and neither is IPv6: a VPN may forget it.
        for v6 in [("2001:", PUBLIC), ("2001:", "fc00:bbbb::2")] {
            let place = choose(&phone(), &[("192.168.1.", WLAN), ("192.", TUNNEL), v6], &[]);
            assert_eq!(place.outward, [ip(TUNNEL)]);
            assert_eq!((place.near, place.vpn), (vec![ip(WLAN)], Vpn::On));
        }
        // A tunnel for IPv6 alone hides the public address of IPv4 as well.
        let list = own(&[("eth0", "198.51.100.9", false), ("wg0", "2001:db8:7::2", true)]);
        let place = choose(&list, &[("192.", "198.51.100.9"), ("2001:", "2001:db8:7::2")], &[]);
        assert_eq!((place.outward, place.near), (vec![ip("2001:db8:7::2")], vec![]));
    }

    #[test]
    fn an_address_of_the_home_network_speaks_only_there() {
        let mut place = choose(&phone(), &[("192.168.1.", WLAN), ("192.", TUNNEL)], &[]);
        for (from, to, may) in [
            (WLAN, "192.168.1.9", true),
            (WLAN, "198.51.100.1", false),
            (WLAN, "2001:db8::1", false),
            (WLAN, "::ffff:198.51.100.1", false),
            (TUNNEL, "198.51.100.1", true),
        ] {
            assert_eq!(place.allows(ip(from), ip(to)), may, "{from} to {to}");
        }
    }

    #[test]
    fn what_cannot_be_answered_after_a_vpn_came_is_not_heard() {
        // Looked at again after the VPN came on.
        let here = choose(&phone(), &[("192.168.1.", WLAN), ("192.", TUNNEL)], &[]);
        // The old address of the Wi-Fi still hears the internet, but the answer takes the tunnel.
        assert!(!here.arrives(ip(WLAN), Some(ip(TUNNEL))));
        assert!(!here.arrives(ip(WLAN), None));
        // The home network is left out of the tunnel, and a new address is in it.
        assert!(here.arrives(ip(WLAN), Some(ip(WLAN))));
        assert!(here.arrives(ip(TUNNEL), Some(ip(TUNNEL))));
        // Another address of the same interface, as IPv6 changes it for privacy, is as good.
        assert!(here.arrives(ip(PUBLIC), Some(ip(WLAN))));
    }

    #[test]
    fn a_vpn_which_takes_the_home_network_too_is_told_apart() {
        let place = choose(&phone(), &[("192.", TUNNEL)], &["192.168.1.9"]);
        assert_eq!((place.near, place.vpn), (vec![], Vpn::Closed));
        // Only mobile data beside the tunnel: there is no home network which could be shut off.
        let away = own(&[("rmnet1", "10.33.0.7", false), ("tun1", TUNNEL, true)]);
        assert_eq!(choose(&away, &[("192.", TUNNEL)], &[]).vpn, Vpn::On);
    }

    #[test]
    fn a_guest_takes_the_address_which_leads_to_the_other_side() {
        // A tunnel to the network at work, beside the way out.
        let list = own(&[("eth0", WLAN, false), ("wg0", "10.8.0.2", true)]);
        let routes = [("10.8.", "10.8.0.2"), ("192.", WLAN), ("198.", "10.8.0.2")];
        let place = choose(&list, &routes, &["10.8.0.1", "198.51.100.7"]);
        assert_eq!((place.outward, place.vpn), (vec![ip(WLAN)], Vpn::Off));
        assert_eq!(place.near, [ip("10.8.0.2")]);
        // Not to the public one: that way was not chosen for the internet.
        assert!(choose(&list, &routes, &["198.51.100.7"]).near.is_empty());
        // Who made a link names the way out alone, and never containers.
        assert!(choose(&list, &routes, &[]).near.is_empty());
    }

    #[test]
    fn without_a_vpn_wifi_and_cable_are_both_named() {
        let list = own(&[("enp3s0", "10.0.0.4", false), ("wlp2s0", WLAN, false), ("wlp2s0", PUBLIC, false)]);
        let routes = [("10.0.0.", "10.0.0.4"), ("192.168.1.", WLAN), ("192.", "10.0.0.4"), ("2001:", PUBLIC)];
        let place = choose(&list, &routes, &[]);
        assert_eq!((place.outward, place.near), (vec![ip("10.0.0.4"), ip(PUBLIC)], vec![ip(WLAN)]));
        // Both in one network: only one of them is the way there.
        let list = own(&[("enp3s0", "192.168.1.4", false), ("wlp2s0", WLAN, false)]);
        assert!(choose(&list, &[("192.", "192.168.1.4")], &[]).near.is_empty());
    }

    #[test]
    fn interfaces_are_told_apart_by_name_and_flags() {
        for (name, p2p, kind) in [
            ("wlan0", false, Kind::Wlan),
            ("wlp2s0", false, Kind::Wlan),
            ("eth0", false, Kind::Lan),
            ("enp3s0", false, Kind::Lan),
            ("br0", false, Kind::Lan),
            ("br-1a2b3c", false, Kind::Other),
            ("virbr0", false, Kind::Other),
            ("rmnet_data0", true, Kind::Mobile),
            ("v4-rmnet_data0", true, Kind::Mobile),
            ("v4-wlan0", true, Kind::Wlan),
            ("wwan0", true, Kind::Mobile),
            ("tun1", false, Kind::Tunnel),
            ("wg0-mullvad", true, Kind::Tunnel),
            ("proton0", true, Kind::Tunnel),
            ("sit0", true, Kind::Other),
        ] {
            assert_eq!(Kind::of(name, p2p), kind, "{name}");
        }
    }

    #[test]
    fn only_stable_global_ipv6_addresses_are_offered() {
        let lines = "\
            00000000000000000000000000000001 01 80 10 80       lo\n\
            20010db8000000000000000000000009 03 40 00 00    wlan0\n\
            fd000000000000000000000000000001 02 40 00 80     eth0\n\
            20010db8000000000000000000000002 02 40 00 01     eth0\n\
            20010db8000000000000000000000003 02 40 00 20     eth0\n\
            20010db8000000000000000000000001 02 40 00 00     eth0\n";
        assert_eq!(stable_ipv6(lines, "eth0"), Some("2001:db8::1".parse().unwrap()));
        let temporary = "20010db8000000000000000000000002 02 40 00 01 eth0\n";
        assert_eq!(stable_ipv6(temporary, "eth0"), Some("2001:db8::2".parse().unwrap()));
        assert_eq!(stable_ipv6(lines, "tun0"), None);
    }

    #[test]
    fn this_device_can_be_asked() {
        // Whatever it has: what is used belongs to it, and it does not change by being asked.
        let place = Place::find(&[]);
        assert!(place.outward.iter().chain(&place.near).all(|ip| place.kind(*ip).is_some()), "{place:?}");
        assert_ne!(place.changed(), Some(true));
        assert!(place.same(&Place::find(&[])));
    }

    #[test]
    fn a_segment_holds_the_own_network_alone() {
        let of = |own, mask: Option<&str>| Segment { own: ip(own), mask: mask.map(ip), index: 1 };
        let wlan = of(WLAN, Some("255.255.255.0"));
        assert!(wlan.holds(ip("192.168.1.77")));
        for other in ["192.168.2.5", "10.0.0.1", "198.51.100.1", "2001:db8:1::7"] {
            assert!(!wlan.holds(ip(other)), "{other}");
        }
        // Without a mask nothing is known about the network.
        assert!(!of(WLAN, None).holds(ip("192.168.1.77")));
        // An address of the internet is no home, whatever the mask says.
        assert!(!of("192.0.2.1", Some("255.255.255.0")).holds(ip("192.0.2.2")));
        let v6 = of(PUBLIC, Some("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff"));
        assert!(v6.holds(ip("2001:db8:1::7")) && !v6.holds(ip("2001:db8:2::7")) && !v6.holds(ip(WLAN)));
        assert!(Segment::of(Ipv4Addr::LOCALHOST.into()).is_none());
    }
}
