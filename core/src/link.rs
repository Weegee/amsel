// SPDX-License-Identifier: GPL-3.0-or-later
//! What the link carries, and the check of a guest's first packet.
//!
//! The guest cannot answer over a second channel. It packs what the native side has to know (its
//! certificate fingerprint, payload types, SSRCs) into the ICE username of its first STUN packet,
//! sealed with keys from the link. Whoever hands this packet on or sees it learns nothing of it.

use std::net::{IpAddr, SocketAddr, SocketAddrV4};

use anyhow::{Context, Result};
use aws_lc_rs::cipher::{AES_256, DecryptingKey, DecryptionContext, UnboundCipherKey};
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::{constant_time::verify_slices_are_equal, hkdf, hmac, rand};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD as ICE, URL_SAFE_NO_PAD as URL};
use str0m::ice::StunMessage;

use crate::turn::Access;

pub const VERSION: u8 = 4;
/// Every username fragment of a guest starts with this.
const PREFIX: &str = "amsel4";
/// What follows is a TURN server: name, user and password with their lengths, and the address there.
const TURN: u8 = 7;
/// What follows is nothing: the caller waits for its guest at the meeting place, see `meet.rs`.
const MEET: u8 = 8;
/// Bytes of the seal, and of what is always behind it.
const SEAL: usize = 12;
const DATA: usize = 54;
/// Bytes of an announcement: the seal, an IPv6 address and a port.
pub const ANNOUNCED: usize = SEAL + 18;
/// Addresses a guest may name at the meeting place, and the bytes of that: the seal and always as many
/// addresses, so that the length tells nothing.
pub const NAMED: usize = 3;
pub const SAID: usize = SEAL + NAMED * 18;
/// The ICE library panics when it has to send a longer STUN username (`is` 0.12.1, stun.rs).
const USERNAME_MAX: usize = 128;

/// Why a text is no link this version can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    /// Not a link, or a part of one.
    Incomplete,
    /// From another version of Amsel.
    OtherVersion,
}

/// A link somebody sent: what a guest needs to reach the other side.
#[derive(Clone)]
pub struct Link {
    pub invite: Invite,
    pub addresses: Vec<SocketAddr>,
    /// Where the other side is on a TURN server, and the access to that server.
    pub seat: Option<(SocketAddr, Access)>,
    /// Whether the other side waits at the meeting place.
    pub meets: bool,
}

/// It holds the secret, so it never says what is in it.
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Link")
    }
}

impl Link {
    /// Reads a whole link or only the part after `#`: the counterpart of `Invite::fragment`.
    pub fn read(text: &str) -> Result<Link, Unreadable> {
        let text = text.trim();
        let fragment = text.rsplit_once('#').map_or(text, |(_, fragment)| fragment);
        let b = URL.decode(fragment).map_err(|_| Unreadable::Incomplete)?;
        let (&version, b) = b.split_first().ok_or(Unreadable::Incomplete)?;
        if version != VERSION {
            return Err(Unreadable::OtherVersion);
        }
        Self::parts(b).ok_or(Unreadable::Incomplete)
    }

    fn parts(b: &[u8]) -> Option<Link> {
        let (secret, b) = b.split_first_chunk::<32>()?;
        let (fingerprint, b) = b.split_first_chunk::<32>()?;
        let mut b = b;
        let mut addresses = Vec::new();
        let (mut seat, mut meets) = (None, false);
        while let Some(&kind) = b.first() {
            if kind == TURN && seat.is_none() {
                b = &b[1..];
                let access = Access { server: text(&mut b)?, user: text(&mut b)?, password: text(&mut b)? };
                seat = Some((take(&mut b)?, access));
            } else if kind == MEET {
                (b, meets) = (&b[1..], true);
            } else {
                addresses.push(take(&mut b)?);
            }
        }
        let invite = Invite::with_secret(*secret, *fingerprint);
        (!addresses.is_empty()).then_some(Link { invite, addresses, seat, meets })
    }
}

/// One call: a fresh secret and the fingerprint of a fresh certificate.
#[derive(Clone)]
pub struct Invite {
    secret: [u8; 32],
    fingerprint: [u8; 32],
    password: String,
    key: hmac::Key,
    cover: [u8; 32],
    /// Of the announcements in the own network.
    near: hmac::Key,
    near_cover: [u8; 32],
    /// The same for the meeting place, and the name to wait under there.
    meet: hmac::Key,
    meet_cover: [u8; 32],
    topic: String,
    psk: [u8; 32],
}

/// What a guest told about itself. Only `Invite::check` makes one, after the signature was right.
#[derive(Clone, Debug, PartialEq)]
pub struct Guest {
    /// The username fragment the guest gave us, which contains all of the below.
    pub local_ufrag: String,
    pub ufrag: String,
    pub password: String,
    pub fingerprint: Vec<u8>,
    pub opus: u8,
    pub h264: u8,
    /// Payload type of H.264 retransmissions, if the browser has one.
    pub rtx: Option<u8>,
    pub mid_ext: u8,
    pub twcc_ext: u8,
    pub audio_ssrc: u32,
    pub video_ssrc: u32,
    pub rtx_ssrc: Option<u32>,
    /// Where it is in its own network, if the browser tells.
    pub local: Option<SocketAddrV4>,
}

/// Why a packet did not come from an invited guest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Refusal {
    /// Not a STUN request for Amsel at all; stay silent about it.
    Noise,
    /// Made for Amsel, but without the secret of this link.
    WrongSecret,
}

impl Invite {
    pub fn new(fingerprint: [u8; 32]) -> Result<Self> {
        let mut secret = [0; 32];
        rand::fill(&mut secret).context("random numbers")?;
        Ok(Self::with_secret(secret, fingerprint))
    }

    /// The invitation of a contact, from what was stored.
    pub fn stored(secret: [u8; 32], fingerprint: [u8; 32]) -> Self {
        Self::with_secret(secret, fingerprint)
    }

    /// To be stored for a contact.
    pub fn secret(&self) -> &[u8; 32] {
        &self.secret
    }

    fn with_secret(secret: [u8; 32], fingerprint: [u8; 32]) -> Self {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &fingerprint).extract(&secret);
        let derive = |info: &[u8]| {
            let mut out = [0u8; 32];
            // 32 bytes are always a valid length for HKDF-SHA256.
            prk.expand(&[info], hkdf::HKDF_SHA256).and_then(|okm| okm.fill(&mut out)).expect("HKDF length");
            out
        };
        let password = ICE.encode(&derive(b"amsel 4 ice")[..18]);
        let key = hmac::Key::new(hmac::HMAC_SHA256, &derive(b"amsel 4 guest"));
        Invite {
            secret,
            fingerprint,
            password,
            key,
            cover: derive(b"amsel 4 cover"),
            near: hmac::Key::new(hmac::HMAC_SHA256, &derive(b"amsel 4 near")),
            near_cover: derive(b"amsel 4 near cover"),
            meet: hmac::Key::new(hmac::HMAC_SHA256, &derive(b"amsel 4 meet")),
            meet_cover: derive(b"amsel 4 meet cover"),
            topic: derive(b"amsel 4 meet place")[..16].iter().map(|b| format!("{b:02x}")).collect(),
            psk: derive(b"amsel 4 keys"),
        }
    }

    /// Of the certificate of the side which made the link.
    pub fn fingerprint(&self) -> &[u8] {
        &self.fingerprint
    }

    /// The ICE password of the native side.
    pub fn password(&self) -> &str {
        &self.password
    }

    /// The pre-shared key of the key agreement, see `keys.rs`.
    pub fn psk(&self) -> &[u8] {
        &self.psk
    }

    /// The part of the link after `#`. `seat` is an address of this side on a TURN server, with the
    /// access to it for the guest, which holds for a day at most.
    pub fn fragment(&self, addresses: &[SocketAddr], seat: Option<(SocketAddr, &Access)>) -> String {
        let mut b = vec![VERSION];
        b.extend(self.secret);
        b.extend(self.fingerprint);
        for address in addresses {
            put(&mut b, *address);
        }
        if let Some((address, access)) = seat {
            let texts = [&access.server, &access.user, &access.password];
            // Longer ones are nothing a server gives out, and the length has one byte.
            if texts.iter().all(|t| t.len() < 256) {
                b.push(TURN);
                for text in texts {
                    b.push(text.len() as u8);
                    b.extend(text.as_bytes());
                }
                put(&mut b, address);
            }
        }
        URL.encode(b)
    }

    /// The same if the caller waits at the meeting place.
    pub fn fragment_to_meet(&self, addresses: &[SocketAddr], seat: Option<(SocketAddr, &Access)>) -> String {
        let mut b = URL.decode(self.fragment(addresses, seat)).expect("just written");
        b.push(MEET);
        URL.encode(b)
    }

    /// What a guest does, in the page as here: the counterpart of `read`, as the name the guest
    /// sends to.
    pub fn pack(&self, guest: &Guest) -> String {
        let mut data = guest.fingerprint.clone();
        data.extend([guest.opus, guest.h264, guest.rtx.unwrap_or(0), guest.mid_ext << 4 | guest.twcc_ext]);
        for ssrc in [guest.audio_ssrc, guest.video_ssrc, guest.rtx_ssrc.unwrap_or(0)] {
            data.extend(ssrc.to_be_bytes());
        }
        data.extend(guest.local.map_or([0; 4], |a| a.ip().octets()));
        data.extend(guest.local.map_or(0, |a| a.port()).to_be_bytes());
        data.extend(raw_password(&guest.password).expect("a password as browsers make it"));
        let seal = self.seal(&data, &guest.ufrag);
        // In this mode both directions are the same.
        self.uncover(&seal, &mut data);
        format!("{PREFIX}{}", ICE.encode([&seal[..], &data].concat()))
    }

    /// The seal is worked out from everything the guest tells, and is the start of the key stream
    /// as well: the same name twice shows only that it is the same.
    fn seal(&self, data: &[u8], ufrag: &str) -> [u8; SEAL] {
        let text = [&[data.len() as u8][..], data, ufrag.as_bytes()].concat();
        *hmac::sign(&self.key, &text).as_ref().first_chunk().expect("HMAC-SHA256 has 32 bytes")
    }

    fn uncover(&self, seal: &[u8; SEAL], data: &mut [u8]) {
        Self::stream(&self.cover, seal, data);
    }

    fn stream(key: &[u8; 32], seal: &[u8; SEAL], data: &mut [u8]) {
        let mut iv = [0; 16];
        iv[..SEAL].copy_from_slice(seal);
        let key = UnboundCipherKey::new(&AES_256, key).expect("32 bytes");
        let context = DecryptionContext::Iv128(FixedLength::from(iv));
        DecryptingKey::ctr(key).and_then(|k| k.decrypt(data, context).map(|_| ())).expect("AES-CTR");
    }

    /// How a guest tells its own network where it is, see `near.rs`. Only who has the link can make
    /// or read it; everybody else sees random bytes.
    pub fn announce(&self, at: SocketAddr) -> [u8; ANNOUNCED] {
        let mut out = [0; ANNOUNCED];
        out[SEAL..].copy_from_slice(&place(at));
        let (seal, data) = out.split_first_chunk_mut::<SEAL>().expect("longer than the seal");
        seal.copy_from_slice(&hmac::sign(&self.near, data).as_ref()[..SEAL]);
        Self::stream(&self.near_cover, seal, data);
        out
    }

    /// Where the guest of this link says it is.
    pub fn announced(&self, said: &[u8; ANNOUNCED]) -> Option<SocketAddr> {
        let mut data = *said;
        let (seal, data) = data.split_first_chunk_mut::<SEAL>()?;
        Self::stream(&self.near_cover, seal, data);
        verify_slices_are_equal(&hmac::sign(&self.near, data).as_ref()[..SEAL], &seal[..]).ok()?;
        placed(data)
    }

    /// Under which name both sides meet. It is new for each link and tells nothing about it.
    pub fn topic(&self) -> &str {
        &self.topic
    }

    /// How a guest says at the meeting place where the internet sees it, see `meet.rs`.
    pub fn meet(&self, places: &[SocketAddr]) -> [u8; SAID] {
        let mut out = [0; SAID];
        for (room, at) in out[SEAL..].chunks_mut(18).zip(places) {
            room.copy_from_slice(&place(*at));
        }
        let (seal, data) = out.split_first_chunk_mut::<SEAL>().expect("longer than the seal");
        seal.copy_from_slice(&hmac::sign(&self.meet, data).as_ref()[..SEAL]);
        Self::stream(&self.meet_cover, seal, data);
        out
    }

    /// Where the guest of this link says it is; nothing if this is from somebody else.
    pub fn met(&self, said: &[u8; SAID]) -> Vec<SocketAddr> {
        let mut data = *said;
        let (seal, data) = data.split_first_chunk_mut::<SEAL>().expect("longer than the seal");
        Self::stream(&self.meet_cover, seal, data);
        if verify_slices_are_equal(&hmac::sign(&self.meet, data).as_ref()[..SEAL], &seal[..]).is_err() {
            return Vec::new();
        }
        data.chunks(18).filter_map(placed).collect()
    }

    /// Checks the first packet of a guest.
    pub fn check(&self, packet: &[u8]) -> Result<Guest, Refusal> {
        let message = StunMessage::parse(packet).map_err(|_| Refusal::Noise)?;
        if !message.is_binding_request() {
            return Err(Refusal::Noise);
        }
        let (local, remote) = message.split_username().ok_or(Refusal::Noise)?;
        if !local.starts_with(PREFIX) || !fits(local, remote) {
            return Err(Refusal::Noise);
        }
        if !message.verify(self.password.as_bytes(), sha1_hmac) {
            return Err(Refusal::WrongSecret);
        }
        self.read(local, remote).ok_or(Refusal::WrongSecret)
    }

    fn read(&self, local: &str, remote: &str) -> Option<Guest> {
        let b = ICE.decode(local.strip_prefix(PREFIX)?).ok()?;
        let (seal, covered) = b.split_first_chunk()?;
        let mut data = covered.to_vec();
        self.uncover(seal, &mut data);
        verify_slices_are_equal(&self.seal(&data, remote), seal).ok()?;
        let password = text_password(data.get(DATA..)?)?;
        let number = |at: usize| u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let some = |n: u32| (n != 0).then_some(n);
        // Extension ids above 14 need another header form, and no browser uses them here.
        let valid = |id: u8| (1..=14).contains(&id);
        let payload = |pt: u8| (35..=127).contains(&pt);
        let (mid_ext, twcc_ext) = (data[35] >> 4, data[35] & 15);
        if !valid(mid_ext) || !valid(twcc_ext) || !payload(data[32]) || !payload(data[33]) {
            return None;
        }
        Some(Guest {
            local_ufrag: local.into(),
            ufrag: remote.into(),
            password,
            fingerprint: data[..32].into(),
            opus: data[32],
            h264: data[33],
            rtx: Some(data[34]).filter(|pt| payload(*pt)),
            mid_ext,
            twcc_ext,
            audio_ssrc: some(number(36))?,
            video_ssrc: some(number(40))?,
            rtx_ssrc: some(number(44)),
            local: Some(u16::from_be_bytes([data[52], data[53]]))
                .filter(|port| *port != 0)
                .map(|port| SocketAddrV4::new([data[48], data[49], data[50], data[51]].into(), port)),
        })
    }
}

/// An address as a guest seals it: 16 bytes, in which IPv4 has its place too, and the port.
fn place(at: SocketAddr) -> [u8; 18] {
    let ip = match at.ip() {
        IpAddr::V4(ip) => ip.to_ipv6_mapped(),
        IpAddr::V6(ip) => ip,
    };
    let mut out = [0; 18];
    out[..16].copy_from_slice(&ip.octets());
    out[16..].copy_from_slice(&at.port().to_be_bytes());
    out
}

fn placed(data: &[u8]) -> Option<SocketAddr> {
    let (ip, port) = data.split_first_chunk::<16>()?;
    let ip = IpAddr::from(*ip).to_canonical();
    Some(SocketAddr::new(ip, u16::from_be_bytes(port.try_into().ok()?))).filter(|at| at.port() != 0)
}

/// Random bytes as a name or password for ICE.
pub fn name(random: &[u8]) -> String {
    ICE.encode(random)
}

/// Reads what `put` has written, and goes on behind it.
fn take(b: &mut &[u8]) -> Option<SocketAddr> {
    let (family, rest) = b.split_first()?;
    let (ip, rest): (IpAddr, _) = match family {
        4 => rest.split_first_chunk::<4>().map(|(a, rest)| ((*a).into(), rest))?,
        6 => rest.split_first_chunk::<16>().map(|(a, rest)| ((*a).into(), rest))?,
        _ => return None,
    };
    let (port, rest) = rest.split_first_chunk::<2>()?;
    *b = rest;
    Some(u16::from_be_bytes(*port)).filter(|port| *port != 0).map(|port| SocketAddr::new(ip, port))
}

/// A text with its length before it.
fn text(b: &mut &[u8]) -> Option<String> {
    let (&length, rest) = b.split_first()?;
    let (text, rest) = rest.split_at_checked(length.into())?;
    *b = rest;
    String::from_utf8(text.into()).ok()
}

/// An address in the link: 4 or 6, the address and the port.
fn put(b: &mut Vec<u8>, address: SocketAddr) {
    match address.ip() {
        IpAddr::V4(a) => {
            b.push(4);
            b.extend(a.octets());
        }
        IpAddr::V6(a) => {
            b.push(6);
            b.extend(a.octets());
        }
    }
    b.extend(address.port().to_be_bytes());
}

/// The password of the guest's browser without the letters it is written in, since the name has no
/// room for them: Chromium and WebKit write 18 bytes in Base64, Firefox 16 in hexadecimal.
fn raw_password(text: &str) -> Option<Vec<u8>> {
    if text.len() == 24 {
        return ICE.decode(text).ok();
    }
    let byte = |at: usize| u8::from_str_radix(text.get(at..at + 2)?, 16).ok();
    (text.len() == 32).then(|| (0..16).map(|i| byte(2 * i)).collect())?
}

fn text_password(raw: &[u8]) -> Option<String> {
    match raw.len() {
        18 => Some(ICE.encode(raw)),
        16 => Some(raw.iter().map(|b| format!("{b:02x}")).collect()),
        _ => None,
    }
}

/// Whether the native side can send its own checks to this guest: "remote:local" is as long.
fn fits(local: &str, remote: &str) -> bool {
    local.len() + 1 + remote.len() <= USERNAME_MAX
}

fn sha1_hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let mut context = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key));
    for part in parts {
        context.update(part);
    }
    context.sign().as_ref().try_into().expect("SHA-1 has 20 bytes")
}

/// A guest's request as a browser would send it.
#[cfg(any(test, fuzzing))]
pub fn request(username: &str, password: &str) -> Vec<u8> {
    let message = StunMessage::binding_request(username, str0m::ice::TransId::new(), true, 1, 1, true);
    let mut buf = vec![0; 1000];
    let n = message.to_bytes(Some(password.as_bytes()), &mut buf, sha1_hmac).expect("fits into 1000 bytes");
    buf.truncate(n);
    buf
}

/// The guest page a link points at as long as its maker names no other one.
pub const PAGE: &str = "https://amsel-app.github.io/";

/// Whether `page` may stand in front of the “#” of a link for good: an https address with a host
/// and without “#”, spaces or control characters. Browsers give camera and microphone to no other.
pub fn page_ok(page: &str) -> bool {
    let Some(rest) = page.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    !host.is_empty() && !page.contains(|c: char| c == '#' || c.is_whitespace() || c.is_control())
}

#[cfg(test)]
pub mod tests {
    use super::*;

    // The same values are in tests/test_page.py: both sides have to agree byte for byte.
    const TOPIC: &str = "b0ea8590bba88e0911499f513eecc673";
    const MET: &str =
        "5ZmHg8EFn7WyaNFt7zYqBEhT_HnFafShKs2U87Mfp_Gw9QNFzt5p-XomYPXZsKKfte5Lkw2dO2bN7z54HsB-hfsE";
    const FRAGMENT: &str = "BAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fEREREREREREREREREREREREREREREREREREREREREREEwAACAZxABiABDbgAAAAAAAAAAAAAAAGcQQ";
    const WITH_TURN: &str = "BAABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fEREREREREREREREREREREREREREREREREREREREREREEwAACAZxABiABDbgAAAAAAAAAAAAAAAGcQQcVdHVybi5leGFtcGxlLm9yZzozNDc4CjE3MDAwODY0MDAFc2hvcnQEwAACAsNQ";
    const PASSWORD: &str = "bu4PdA0J2Pk9jFpdigLbpFaJ";
    const UFRAG: &str = "amsel4rjL7VNHVpkp3j6XzbbDC3F47syw4GZiPJrTSKOj/4VfHKb+CBKW0gYIrLFSVJCO8kjMjtP6Qyzz0MI73OxBOZEw6wjoKb7UOfNnducJM85iXG3GA";

    fn invite() -> Invite {
        Invite::with_secret(std::array::from_fn(|i| i as u8), [0x11; 32])
    }

    #[test]
    fn only_a_whole_https_address_can_be_the_page() {
        for good in [PAGE, "https://example.org", "https://example.org:8443/amsel/?lang=de"] {
            assert!(page_ok(good), "{good}");
        }
        for bad in [
            "",
            "https://",
            "https:///amsel/",
            "http://example.org/",
            "example.org",
            "https://example.org/#",
            "https://example.org/a b",
            "https://example.org/\u{7}",
        ] {
            assert!(!page_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_link_is_read_as_it_was_written() {
        let link = Link::read(&format!(" https://example.org/amsel/#{FRAGMENT}\n")).unwrap();
        assert_eq!(link.addresses, ["192.0.2.1:40000", "[2001:db8::1]:40001"].map(|a| a.parse().unwrap()));
        assert_eq!(link.invite.password(), PASSWORD);
        assert_eq!(link.invite.fingerprint(), [0x11; 32]);
        assert_eq!(Link::read(FRAGMENT).unwrap().addresses, link.addresses);
        // Cut off anywhere, also between two addresses, it is refused or names what is whole.
        for end in 0..FRAGMENT.len() {
            let read = Link::read(&FRAGMENT[..end]);
            assert!(read.is_err() || read.unwrap().addresses == link.addresses[..1], "{end}");
        }
        for text in ["", "#", "https://example.org/", "Hello", "ä#ö"] {
            assert!(Link::read(text).is_err(), "{text}");
        }
        assert_eq!(Link::read(&format!("Ag{}", &FRAGMENT[2..])).unwrap_err(), Unreadable::OtherVersion);
        assert_eq!(format!("{link:?}"), "Link");

        let link = Link::read(WITH_TURN).unwrap();
        assert_eq!(link.addresses.len(), 2);
        let (seat, access) = link.seat.unwrap();
        assert_eq!(seat, "192.0.2.2:50000".parse().unwrap());
        assert_eq!((&access.server[..], &access.user[..]), ("turn.example.org:3478", "1700086400"));
        for end in FRAGMENT.len() + 1..WITH_TURN.len() {
            assert!(Link::read(&WITH_TURN[..end]).is_err(), "{end}");
        }
    }

    #[test]
    fn link_and_password_match_the_page() {
        let addresses = ["192.0.2.1:40000".parse().unwrap(), "[2001:db8::1]:40001".parse().unwrap()];
        assert_eq!(invite().fragment(&addresses, None), FRAGMENT);
        let access = |user: &str| Access {
            server: "turn.example.org:3478".into(),
            user: user.into(),
            password: "short".into(),
        };
        let seat = "192.0.2.2:50000".parse().unwrap();
        assert_eq!(invite().fragment(&addresses, Some((seat, &access("1700086400")))), WITH_TURN);
        // What does not fit is left out, and the rest of the link works.
        assert_eq!(invite().fragment(&addresses, Some((seat, &access(&"x".repeat(256))))), FRAGMENT);
        assert_eq!(invite().password(), PASSWORD);
    }

    /// The marker of the meeting place, its name and what a guest leaves there, as in tests/test_page.py.
    #[test]
    fn the_meeting_place_matches_the_page() {
        let addresses = ["192.0.2.1:40000".parse().unwrap(), "[2001:db8::1]:40001".parse().unwrap()];
        let fragment = invite().fragment_to_meet(&addresses, None);
        let link = Link::read(&fragment).unwrap();
        assert!(link.meets && link.addresses == addresses && !Link::read(FRAGMENT).unwrap().meets);
        let places = ["198.51.100.7:50001".parse().unwrap(), "[2001:db8:2::7]:50002".parse().unwrap()];
        let said = invite().meet(&places);
        assert_eq!((invite().topic(), crate::meet::write(&said).as_str()), (TOPIC, MET));
        assert_eq!(link.invite.met(&said), places);
        for at in [0, 20, SAID - 1] {
            let mut forged = said;
            forged[at] ^= 1;
            assert!(link.invite.met(&forged).is_empty(), "{at}");
        }
        assert!(Invite::new([0; 32]).unwrap().met(&said).is_empty(), "another link");
    }

    #[test]
    fn an_invited_guest_is_read() {
        let guest = invite().check(&request(&format!("{UFRAG}:abcd"), PASSWORD)).unwrap();
        assert_eq!(guest.fingerprint, [0x22; 32]);
        assert_eq!((guest.ufrag.as_str(), guest.password.as_str()), ("abcd", "abcdefghijklmnopqrstuvwx"));
        assert_eq!((guest.opus, guest.h264, guest.rtx), (111, 108, Some(109)));
        assert_eq!((guest.mid_ext, guest.twcc_ext), (4, 3));
        assert_eq!((guest.audio_ssrc, guest.video_ssrc, guest.rtx_ssrc), (1001, 1002, Some(1003)));
        assert_eq!(guest.local, Some("192.0.2.7:50000".parse().unwrap()));
    }

    #[test]
    fn both_kinds_of_passwords_fit() {
        let i = invite();
        let mut guest = i.check(&request(&format!("{UFRAG}:abcd"), PASSWORD)).unwrap();
        for (ufrag, password) in
            [("abcd", "ab+/efghijklmnopqrstuvwx"), ("12345678", "00112233445566778899aabbccddeeff")]
        {
            (guest.ufrag, guest.password, guest.local) = (ufrag.into(), password.into(), None);
            guest.local_ufrag = i.pack(&guest);
            let name = format!("{}:{ufrag}", guest.local_ufrag);
            assert!(name.len() <= USERNAME_MAX, "{} characters", name.len());
            assert_eq!(i.check(&request(&name, PASSWORD)), Ok(guest.clone()));
        }
    }

    #[test]
    fn the_name_shows_nothing_of_the_guest() {
        let name = ICE.decode(&UFRAG[6..]).unwrap();
        assert!(!name.windows(4).any(|w| w == [0x22; 4]), "the fingerprint can be read");
        assert!(!UFRAG.contains("abcdefgh"), "the password can be read");
    }

    #[test]
    fn everything_else_is_refused() {
        let i = invite();
        let good = format!("{UFRAG}:abcd");
        assert_eq!(i.check(b"hello"), Err(Refusal::Noise));
        assert_eq!(i.check(&request("other:abcd", PASSWORD)), Err(Refusal::Noise));
        assert_eq!(i.check(&request(&good, "another password of 24 c")), Err(Refusal::WrongSecret));
        // The right ICE password, but someone else's fingerprint, name or password.
        let changed = {
            let last = good.len() - 6;
            let other = if &good[last..=last] == "A" { "B" } else { "A" };
            format!("{}{other}{}", &good[..last], &good[last + 1..])
        };
        assert_eq!(i.check(&request(&changed, PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request(&format!("{UFRAG}:abce"), PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request(&format!("{UFRAG}y:abcd"), PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request("amsel4:abcd", PASSWORD)), Err(Refusal::WrongSecret));
        assert!(fits(&"x".repeat(119), "12345678"));
        assert!(!fits(&"x".repeat(120), "12345678"));
    }

    #[test]
    fn what_is_packed_is_read_again() {
        let i = invite();
        let guest = i.check(&request(&format!("{UFRAG}:abcd"), PASSWORD)).unwrap();
        let name = i.pack(&guest);
        assert_eq!(name, UFRAG);
        let again = i.check(&request(&format!("{name}:abcd"), PASSWORD)).unwrap();
        assert_eq!(again, guest);
    }

    #[test]
    fn only_who_has_the_link_reads_an_announcement() {
        let (invite, other) = (invite(), Invite::new([9; 32]).unwrap());
        for at in ["192.0.2.7:40000", "[2001:db8::7]:1"] {
            let at: SocketAddr = at.parse().unwrap();
            let said = invite.announce(at);
            assert_eq!(invite.announced(&said), Some(at));
            assert_eq!(other.announced(&said), None);
            for bit in 0..ANNOUNCED * 8 {
                let mut forged = said;
                forged[bit / 8] ^= 1 << (bit % 8);
                assert_eq!(invite.announced(&forged), None, "bit {bit}");
            }
            // Neither the address nor the port can be seen in it.
            let IpAddr::V4(ip) = at.ip() else { continue };
            assert!(!said.windows(4).any(|w| w == ip.octets()));
        }
    }

    #[test]
    fn random_packets_are_refused() {
        let i = invite();
        let good = request(&format!("{UFRAG}:abcd"), PASSWORD);
        let expected = i.check(&good).unwrap();
        // A fixed seed, so that a failure can be repeated.
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize
        };
        for n in 0..200_000 {
            let data: Vec<u8> = if n % 2 == 0 {
                (0..random() % 600).map(|_| random() as u8).collect()
            } else {
                let mut data = good.clone();
                for _ in 0..1 + random() % 8 {
                    let at = random() % data.len();
                    data[at] ^= random() as u8;
                }
                data.truncate(data.len() - random() % 4);
                data
            };
            // Bytes behind the message integrity are not signed; a change there is no other guest.
            if let Ok(guest) = i.check(&data) {
                assert_eq!(guest, expected, "input {n}");
                assert_eq!(n % 2, 1, "random bytes made a guest");
            }
        }
    }

    #[test]
    fn the_secret_differs_in_every_call() {
        let (a, b) = (Invite::new([1; 32]).unwrap(), Invite::new([1; 32]).unwrap());
        assert_ne!(a.password(), b.password());
    }
}
