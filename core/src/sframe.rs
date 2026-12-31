// SPDX-License-Identifier: GPL-3.0-or-later
//! Encrypts every picture and every sound packet from end to end, as SFrame (RFC 9605) with the
//! cipher suite AES_256_GCM_SHA512_128. The guest page does the same in its worker.
//!
//! Sound is one SFrame ciphertext. A picture has to look like H.264 to the parts of a browser which
//! cut it into packets, so its ciphertext travels inside one NAL unit:
//!
//! ```text
//! start code, SPS, start code, PPS     copies, only with a full picture; nobody trusts them
//! start code, header, 2 bytes          of the first slice; authenticated as SFrame metadata
//! SFrame ciphertext, 0x80              of the whole picture, with emulation prevention
//! ```

use anyhow::{Context, Result, ensure};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::hkdf;

const START: [u8; 4] = [0, 0, 0, 1];
/// Numbers of the keys, one for each direction and kind.
pub const GUEST_AUDIO: u8 = 0;
pub const GUEST_VIDEO: u8 = 1;
pub const HOST_AUDIO: u8 = 2;
pub const HOST_VIDEO: u8 = 3;
/// The report a guest may send during the call.
pub const GUEST_REPORT: u8 = 4;
/// Which devices are off, told by each side.
pub const GUEST_STATE: u8 = 5;
pub const HOST_STATE: u8 = 6;
/// The report of the host, which only a guest reads.
pub const HOST_REPORT: u8 = 7;
/// Clear bytes of the first slice: its header, the kind of slice and the parameter set it uses.
const CLEAR: usize = 3;

struct Key {
    key: LessSafeKey,
    salt: [u8; 12],
}

impl Key {
    /// RFC 9605, section 4.4.2.
    fn new(base: &[u8], kid: u64) -> Self {
        struct Len(usize);
        impl hkdf::KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let secret = hkdf::Salt::new(hkdf::HKDF_SHA512, &[]).extract(base);
        let derive = |label: &[u8], out: &mut [u8]| {
            let info = [label, &kid.to_be_bytes(), &5u16.to_be_bytes()];
            // Both lengths are below one block of SHA-512.
            secret.expand(&info, Len(out.len())).and_then(|okm| okm.fill(out)).expect("HKDF length");
        };
        let (mut key, mut salt) = ([0; 32], [0; 12]);
        derive(b"SFrame 1.0 Secret key ", &mut key);
        derive(b"SFrame 1.0 Secret salt ", &mut salt);
        Key { key: LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).expect("32 bytes")), salt }
    }

    fn nonce(&self, counter: u64) -> Nonce {
        let mut nonce = self.salt;
        for (a, b) in nonce[4..].iter_mut().zip(counter.to_be_bytes()) {
            *a ^= b;
        }
        Nonce::assume_unique_for_key(nonce)
    }
}

/// The SFrame header (RFC 9605, section 4.3).
fn header(kid: u64, counter: u64) -> Vec<u8> {
    let short = |n: u64| n.to_be_bytes()[n.leading_zeros() as usize / 8..].to_vec();
    let mut out = vec![0];
    for (n, shift) in [(kid, 4), (counter, 0)] {
        if n < 8 {
            out[0] |= (n as u8) << shift;
        } else {
            let bytes = short(n);
            out[0] |= (8 | (bytes.len() as u8 - 1)) << shift;
            out.extend(bytes);
        }
    }
    out
}

/// Reads a header: key number, counter and its length.
fn read_header(data: &[u8]) -> Option<(u64, u64, usize)> {
    let first = *data.first()?;
    let mut at = 1;
    let mut number = |bits: u8| {
        if bits < 8 {
            return Some(u64::from(bits));
        }
        let bytes = data.get(at..at + usize::from(bits & 7) + 1)?;
        at += bytes.len();
        Some(bytes.iter().fold(0, |n, b| n << 8 | u64::from(*b)))
    };
    let (kid, counter) = (number(first >> 4)?, number(first & 15)?);
    Some((kid, counter, at))
}

/// Encrypts one direction of one kind. The counter lives here and only goes up, so that no nonce is
/// used twice with one key.
pub struct Sealer {
    key: Key,
    kid: u64,
    next: u64,
}

impl Sealer {
    pub fn new(base: &[u8], kid: u8) -> Self {
        Sealer { key: Key::new(base, kid.into()), kid: kid.into(), next: 0 }
    }

    fn seal(&mut self, metadata: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
        let counter = self.next;
        self.next = counter.checked_add(1).context("counter")?;
        let mut out = header(self.kid, counter);
        let aad = Aad::from([&out, metadata].concat());
        let mut body = plain.to_vec();
        self.key.key.seal_in_place_append_tag(self.key.nonce(counter), aad, &mut body)?;
        out.extend(body);
        Ok(out)
    }

    pub fn sound(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        self.seal(&[], packet)
    }

    /// A message on the data channel: a part of a report, or which devices are off.
    pub fn part(&mut self, plain: &[u8]) -> Result<Vec<u8>> {
        self.seal(&[], plain)
    }

    pub fn picture(&mut self, picture: &[u8]) -> Result<Vec<u8>> {
        let units = units(picture);
        let first = units.iter().position(is_slice).context("a picture without a slice")?;
        let mut out = Vec::with_capacity(picture.len() + picture.len() / 64 + 100);
        for unit in units[..first].iter().filter(|u| matches!(u[0] & 31, 7 | 8)) {
            out.extend(START);
            out.extend(*unit);
        }
        let clear = units[first].get(..CLEAR).context("a slice without a header")?;
        let sealed = self.seal(clear, picture)?;
        out.extend(START);
        out.push(clear[0]);
        escape(&[&clear[1..], &sealed].concat(), &mut out);
        out.push(0x80);
        Ok(out)
    }
}

/// How far behind the newest one a counter may arrive.
const WINDOW: u64 = 128;

/// Decrypts one direction of one kind and refuses everything changed, repeated or from elsewhere.
pub struct Opener {
    key: Key,
    kid: u64,
    /// The counter after the newest one, and which of the last `WINDOW` have arrived.
    next: u64,
    seen: u128,
}

impl Opener {
    pub fn new(base: &[u8], kid: u8) -> Self {
        Opener { key: Key::new(base, kid.into()), kid: kid.into(), next: 0, seen: 0 }
    }

    fn open(&mut self, metadata: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        let (kid, counter, len) = read_header(sealed).context("header")?;
        ensure!(kid == self.kid, "another key");
        let age = self.next.checked_sub(1).and_then(|newest| newest.checked_sub(counter));
        ensure!(age.is_none_or(|a| a < WINDOW), "too old");
        ensure!(age.is_none_or(|a| self.seen >> a & 1 == 0), "repeated");
        let (told, body) = sealed.split_at(len);
        let mut body = body.to_vec();
        let aad = Aad::from([told, metadata].concat());
        let len = self.key.key.open_in_place(self.key.nonce(counter), aad, &mut body)?.len();
        body.truncate(len);
        // Only a genuine frame moves the window.
        match age {
            Some(age) => self.seen |= 1 << age,
            None => {
                let ahead = counter - self.next.saturating_sub(1);
                self.seen = u32::try_from(ahead).ok().and_then(|n| self.seen.checked_shl(n)).unwrap_or(0) | 1;
                self.next = counter.checked_add(1).context("counter")?;
            }
        }
        Ok(body)
    }

    pub fn sound(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        self.open(&[], packet)
    }

    /// A message on the data channel.
    pub fn part(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        self.open(&[], sealed)
    }

    pub fn picture(&mut self, picture: &[u8]) -> Result<Vec<u8>> {
        let units = units(picture);
        let unit = units.iter().find(|u| is_slice(u)).context("a picture without a slice")?;
        let (end, body) = unit[1..].split_last().context("empty")?;
        ensure!(*end == 0x80, "end");
        let body = unescape(body);
        let (clear, sealed) = body.split_at_checked(CLEAR - 1).context("length")?;
        self.open(&[&unit[..1], clear].concat(), sealed)
    }
}

/// Which check a frame has failed, in words which hold nothing of the frame.
pub fn step(error: &anyhow::Error) -> &'static str {
    // The cipher does not say more than that the frame is not what the other side has sealed.
    error.downcast_ref::<&'static str>().copied().unwrap_or("changed")
}

fn is_slice(unit: &&[u8]) -> bool {
    matches!(unit[0] & 31, 1 | 5)
}

/// The NAL units of a picture, without their start codes. Never an empty one.
fn units(picture: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at + 3 <= picture.len() {
        if picture[at..at + 3] == [0, 0, 1] {
            starts.push(at);
            at += 3;
        } else {
            at += 1;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([picture.len()]);
    let units = starts.iter().zip(ends).map(|(&start, end)| {
        let mut unit = &picture[start + 3..end];
        // The zeros in front of the next start code belong to it.
        while end < picture.len() && unit.last() == Some(&0) {
            unit = &unit[..unit.len() - 1];
        }
        unit
    });
    units.filter(|u| !u.is_empty()).collect()
}

/// Emulation prevention (H.264, 7.4.1): no start code can appear inside.
fn escape(data: &[u8], out: &mut Vec<u8>) {
    let mut zeros = 0;
    for &b in data {
        if zeros == 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
}

fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut zeros = 0;
    for &b in data {
        if zeros == 2 && b == 3 {
            zeros = 0;
            continue;
        }
        out.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits.chunks(2).map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap()).collect()
    }

    #[test]
    fn the_vector_of_rfc_9605_fits() {
        let base = hex("000102030405060708090a0b0c0d0e0f");
        let key = Key::new(&base, 0x123);
        assert_eq!(key.salt, hex("84991c167b8cd23c93708ec7")[..]);
        let mut sealer = Sealer { key, kid: 0x123, next: 0x4567 };
        let metadata = hex("4945544620534672616d65205747");
        let plain = hex("64726166742d696574662d736672616d652d656e63");
        let sealed = sealer.seal(&metadata, &plain).unwrap();
        let expected = "990123456794f509d36e9beacb0e261d99c7d1e972f1fed787d4049f17ca21353c1cc24d56ceabced279";
        assert_eq!(sealed, hex(expected));
        let mut opener = Opener { key: Key::new(&base, 0x123), kid: 0x123, next: 0, seen: 0 };
        assert_eq!(opener.open(&metadata, &sealed).unwrap(), plain);
    }

    #[test]
    fn headers_are_read_again() {
        for (kid, counter, text) in [
            (0, 0, "00"),
            (0, 7, "07"),
            (0, 8, "0808"),
            (0, 255, "08ff"),
            (0, 256, "090100"),
            (3, 65536, "3a010000"),
            (0x123, 0x4567, "9901234567"),
            (0, u64::MAX, "0fffffffffffffffff"),
        ] {
            assert_eq!(header(kid, counter), hex(text), "{text}");
            assert_eq!(read_header(&hex(text)), Some((kid, counter, text.len() / 2)));
        }
        assert_eq!(read_header(&[]), None);
        assert_eq!(read_header(&[0x0f, 1, 2]), None);
    }

    fn pair(kid: u8) -> (Sealer, Opener) {
        (Sealer::new(&[7; 32], kid), Opener::new(&[7; 32], kid))
    }

    /// Two slices, a start code of three bytes and zeros which need emulation prevention.
    fn picture() -> Vec<u8> {
        let mut p = hex("0000000167420015 0000000168ce3c80 000001 6588840000030001 00000001 6540");
        p.extend([0; 3000]);
        p.extend([1, 2, 3, 0, 0, 3]);
        p
    }

    #[test]
    fn a_picture_comes_back_byte_for_byte() {
        let (mut sealer, mut opener) = pair(3);
        for len in 0..600 {
            let mut plain = picture();
            plain.extend((0..len).map(|i| (i * 7 % 5) as u8));
            let sealed = sealer.picture(&plain).unwrap();
            let kinds: Vec<u8> = units(&sealed).iter().map(|u| u[0] & 31).collect();
            assert_eq!(kinds, [7, 8, 5], "nothing in it looks like another unit");
            assert_eq!(opener.picture(&sealed).unwrap(), plain);
        }
        assert!(sealer.picture(&hex("0000000167420015")).is_err());
        let long: Vec<u8> = [&START[..], &[0x41, 0x9a, 2], &[0x5a; 400]].concat();
        let sealed = sealer.picture(&long).unwrap();
        assert!(!sealed.windows(8).any(|w| w == [0x5a; 8]), "the picture is still readable");
    }

    #[test]
    fn a_changed_frame_is_refused() {
        let (mut sealer, _) = pair(1);
        let sealed = sealer.picture(&picture()).unwrap();
        let start = units(&sealed)[2].as_ptr() as usize - sealed.as_ptr() as usize;
        for at in start..sealed.len() {
            let mut changed = sealed.clone();
            changed[at] ^= 0x40;
            assert!(pair(1).1.picture(&changed).is_err(), "byte {at}");
        }
        let packet = sealer.sound(&[1, 2, 3]).unwrap();
        for at in 0..packet.len() {
            let mut changed = packet.clone();
            changed[at] ^= 1;
            assert!(pair(1).1.sound(&changed).is_err(), "byte {at}");
        }
        assert!(pair(1).1.sound(&packet[..packet.len() - 1]).is_err());
        assert!(pair(1).1.sound(&[]).is_err());
    }

    #[test]
    fn a_repeated_frame_is_refused() {
        let (mut sealer, mut opener) = pair(0);
        let packets: Vec<_> = (0..400u32).map(|n| sealer.sound(&n.to_be_bytes()).unwrap()).collect();
        assert!(opener.sound(&packets[2]).is_ok(), "the first ones may be lost");
        assert!(opener.sound(&packets[0]).is_ok(), "a late one still counts");
        assert!(opener.sound(&packets[0]).is_err() && opener.sound(&packets[2]).is_err());
        assert!(opener.sound(&packets[200]).is_ok());
        assert!(opener.sound(&packets[72]).is_err(), "too old");
        assert!(opener.sound(&packets[73]).is_ok() && opener.sound(&packets[73]).is_err());
        assert!(opener.sound(&packets[399]).is_ok() && opener.sound(&packets[200]).is_err());
    }

    #[test]
    fn a_mirrored_frame_is_refused() {
        // Another direction has another key; even with the same one the number has to fit.
        let packet = pair(0).0.sound(&[1, 2, 3]).unwrap();
        assert!(Opener::new(&[8; 32], 0).sound(&packet).is_err());
        assert!(pair(2).1.sound(&packet).is_err());
    }
}
