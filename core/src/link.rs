// SPDX-License-Identifier: GPL-3.0-or-later
//! What the link carries, and the check of a guest's first packet.
//!
//! The guest cannot answer over a second channel. It packs what the native side has to know (its
//! certificate fingerprint, payload types, SSRCs) into the ICE username of its first STUN packet
//! and signs it with a key from the link.

use std::net::{IpAddr, SocketAddr};

use anyhow::{Context, Result};
use aws_lc_rs::{constant_time::verify_slices_are_equal, hkdf, hmac, rand};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD as ICE, URL_SAFE_NO_PAD as URL};
use str0m::ice::StunMessage;

pub const VERSION: u8 = 3;
/// Every username fragment of a guest starts with this.
const PREFIX: &str = "amsel3";
/// Length of the signed part in Base64: 48 bytes of data, 12 bytes of signature.
const SIGNED: usize = 80;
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
        let (port, mut b) = b.split_first_chunk::<2>()?;
        let port = Some(u16::from_be_bytes(*port)).filter(|port| *port != 0)?;
        let mut addresses = Vec::new();
        while let Some((family, rest)) = b.split_first() {
            let ip: IpAddr = match family {
                4 => rest.first_chunk::<4>().map(|a| (*a).into())?,
                6 => rest.first_chunk::<16>().map(|a| (*a).into())?,
                _ => return None,
            };
            b = &rest[if ip.is_ipv4() { 4 } else { 16 }..];
            addresses.push(SocketAddr::new(ip, port));
        }
        let invite = Invite::with_secret(*secret, *fingerprint);
        (!addresses.is_empty()).then_some(Link { invite, addresses })
    }
}

/// One call: a fresh secret and the fingerprint of a fresh certificate.
#[derive(Clone)]
pub struct Invite {
    secret: [u8; 32],
    fingerprint: [u8; 32],
    password: String,
    key: hmac::Key,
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

    fn with_secret(secret: [u8; 32], fingerprint: [u8; 32]) -> Self {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &fingerprint).extract(&secret);
        let derive = |info: &[u8]| {
            let mut out = [0u8; 32];
            // 32 bytes are always a valid length for HKDF-SHA256.
            prk.expand(&[info], hkdf::HKDF_SHA256).and_then(|okm| okm.fill(&mut out)).expect("HKDF length");
            out
        };
        let password = ICE.encode(&derive(b"amsel 3 ice")[..18]);
        let key = hmac::Key::new(hmac::HMAC_SHA256, &derive(b"amsel 3 guest"));
        Invite { secret, fingerprint, password, key, psk: derive(b"amsel 3 keys") }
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

    /// The part of the link after `#`.
    pub fn fragment(&self, port: u16, addresses: &[IpAddr]) -> String {
        let mut b = vec![VERSION];
        b.extend(self.secret);
        b.extend(self.fingerprint);
        b.extend(port.to_be_bytes());
        for address in addresses {
            match address {
                IpAddr::V4(a) => {
                    b.push(4);
                    b.extend(a.octets());
                }
                IpAddr::V6(a) => {
                    b.push(6);
                    b.extend(a.octets());
                }
            }
        }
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
        let text = [&data[..], guest.ufrag.as_bytes(), b":", guest.password.as_bytes()].concat();
        data.extend(&hmac::sign(&self.key, &text).as_ref()[..12]);
        format!("{PREFIX}{}{}", ICE.encode(data), guest.password)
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
        let (signed, password) = local.strip_prefix(PREFIX)?.split_at_checked(SIGNED)?;
        let b = ICE.decode(signed).ok()?;
        let (data, signature) = b.split_at_checked(48)?;
        let text = [data, remote.as_bytes(), b":", password.as_bytes()].concat();
        let expected = hmac::sign(&self.key, &text);
        verify_slices_are_equal(&expected.as_ref()[..12], signature).ok()?;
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
            password: password.into(),
            fingerprint: data[..32].into(),
            opus: data[32],
            h264: data[33],
            rtx: Some(data[34]).filter(|pt| payload(*pt)),
            mid_ext,
            twcc_ext,
            audio_ssrc: some(number(36))?,
            video_ssrc: some(number(40))?,
            rtx_ssrc: some(number(44)),
        })
    }
}

/// Random bytes as a name or password for ICE.
pub fn name(random: &[u8]) -> String {
    ICE.encode(random)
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

#[cfg(test)]
pub mod tests {
    use super::*;

    // The same values are in tests/test_page.py: both sides have to agree byte for byte.
    const FRAGMENT: &str = "AwABAgMEBQYHCAkKCwwNDg8QERITFBUWFxgZGhscHR4fERERERERERERERERERERERERERERERERERERERERERGcQATAAAIBBiABDbgAAAAAAAAAAAAAAAE";
    const PASSWORD: &str = "aZ7JVHXZLAvDH6Q1M2vcZf3D";
    const UFRAG: &str = "amsel3IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiJvbG1DAAAD6QAAA+oAAAPrMullPXM+EHeIosDkabcdefghijklmnopqrstuvwx";

    fn invite() -> Invite {
        Invite::with_secret(std::array::from_fn(|i| i as u8), [0x11; 32])
    }

    #[test]
    fn a_link_is_read_as_it_was_written() {
        let link = Link::read(&format!(" https://example.org/amsel/#{FRAGMENT}\n")).unwrap();
        assert_eq!(link.addresses, ["192.0.2.1:40000", "[2001:db8::1]:40000"].map(|a| a.parse().unwrap()));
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
    }

    #[test]
    fn link_and_password_match_the_page() {
        let addresses = ["192.0.2.1".parse().unwrap(), "2001:db8::1".parse().unwrap()];
        assert_eq!(invite().fragment(40000, &addresses), FRAGMENT);
        assert_eq!(invite().password(), PASSWORD);
    }

    #[test]
    fn an_invited_guest_is_read() {
        let guest = invite().check(&request(&format!("{UFRAG}:abcd"), PASSWORD)).unwrap();
        assert_eq!(guest.fingerprint, [0x22; 32]);
        assert_eq!((guest.ufrag.as_str(), guest.password.as_str()), ("abcd", "abcdefghijklmnopqrstuvwx"));
        assert_eq!((guest.opus, guest.h264, guest.rtx), (111, 108, Some(109)));
        assert_eq!((guest.mid_ext, guest.twcc_ext), (4, 3));
        assert_eq!((guest.audio_ssrc, guest.video_ssrc, guest.rtx_ssrc), (1001, 1002, Some(1003)));
    }

    #[test]
    fn everything_else_is_refused() {
        let i = invite();
        let good = format!("{UFRAG}:abcd");
        assert_eq!(i.check(b"hello"), Err(Refusal::Noise));
        assert_eq!(i.check(&request("other:abcd", PASSWORD)), Err(Refusal::Noise));
        assert_eq!(i.check(&request(&good, "another password of 24 c")), Err(Refusal::WrongSecret));
        // The right ICE password, but someone else's fingerprint, name or password.
        let changed = good.replacen("IiIi", "IiIj", 1);
        assert_eq!(i.check(&request(&changed, PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request(&format!("{UFRAG}:abce"), PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request(&format!("{UFRAG}y:abcd"), PASSWORD)), Err(Refusal::WrongSecret));
        assert_eq!(i.check(&request("amsel3:abcd", PASSWORD)), Err(Refusal::WrongSecret));
        // Chromium and WebKit use 24 characters for the password and 4 for the name, Firefox 32 and 8.
        assert!(fits(&"x".repeat(6 + SIGNED + 32), "12345678"));
        assert!(!fits(&"x".repeat(6 + SIGNED + 34), "12345678"));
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
