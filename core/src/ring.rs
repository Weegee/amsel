// SPDX-License-Identifier: GPL-3.0-or-later
//! The call inside a notification: the link of the call, encrypted for one contact.
//!
//! Web Push encrypts a notification only with P-256, which a quantum computer breaks. So the link
//! is encrypted once more with keys which only the two contacts hold. They come from a root of 32
//! bytes which both agreed on when they became contacts, over a connection with the key agreement
//! of `keys.rs`. From there on only symmetric cryptography is used, which is safe against quantum
//! computers. The guest page opens the message in `web/sw.js`; both sides have to agree on every
//! byte, see `tests/vectors/ring.json`.
//!
//! ```text
//! message   version (1), contact (8), number (4), nonce (12), sealed: time (4), link; tag (16)
//! ```
//!
//! Every message has a key of its own: a chain gives the key and then the next chain, and the old
//! one is forgotten. No message is accepted twice. Keys stolen from the sender open no message it
//! has sent. The phone moves its chain on only when a message is opened: keys stolen there open
//! none up to the last one opened, but every one after it, also those nobody tapped.

use anyhow::{Context, Result, ensure};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::{hkdf, rand};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL;

const VERSION: u8 = 1;
/// In front of the message in the address of the guest page; a link of a call has no “=” there.
const PREFIX: &str = "ring=";

/// The sending side of one contact. Its state has to be stored before a message leaves.
pub struct Ring {
    contact: [u8; 8],
    chain: [u8; 32],
    number: u32,
}

/// The key of one message. The ring has moved on already, so its new state can be stored while the
/// link is not known yet.
pub struct Once {
    head: Vec<u8>,
    key: [u8; 32],
}

fn derive<const N: usize>(secret: &[u8; 32], label: &str) -> [u8; N] {
    struct Len(usize);
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut out = [0; N];
    let info = [label.as_bytes()];
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(secret);
    prk.expand(&info, Len(N)).and_then(|okm| okm.fill(&mut out)).expect("HKDF length");
    out
}

impl Ring {
    /// A new contact, from the root both sides agreed on.
    pub fn new(root: &[u8; 32]) -> Self {
        Ring {
            contact: derive(root, "amsel ring 1 contact"),
            chain: derive(root, "amsel ring 1 chain"),
            number: 0,
        }
    }

    /// A stored contact, from what `state` gave.
    pub fn resume(contact: [u8; 8], chain: [u8; 32], number: u32) -> Self {
        Ring { contact, chain, number }
    }

    /// Contact, chain and number, to be stored. The chain is a secret.
    pub fn state(&self) -> ([u8; 8], [u8; 32], u32) {
        (self.contact, self.chain, self.number)
    }

    /// Takes the key of the next message. Store `state` before that message is sent.
    pub fn once(&mut self) -> Result<Once> {
        ensure!(self.number < u32::MAX, "this contact has to be added again");
        let once = Once {
            head: [&[VERSION], &self.contact[..], &self.number.to_be_bytes()].concat(),
            key: derive(&self.chain, "amsel ring 1 message"),
        };
        self.chain = derive(&self.chain, "amsel ring 1 next");
        self.number += 1;
        Ok(once)
    }
}

impl Once {
    /// Encrypts the part of a link after `#`, for the address of the guest page. `now` is in
    /// seconds since 1970.
    pub fn seal(self, fragment: &str, now: u32) -> Result<String> {
        let mut nonce = [0; 12];
        rand::fill(&mut nonce).context("random numbers")?;
        self.seal_with(fragment, now, nonce)
    }

    fn seal_with(self, fragment: &str, now: u32, nonce: [u8; 12]) -> Result<String> {
        let link = URL.decode(fragment).context("link")?;
        let mut message = self.head;
        let mut sealed = [&now.to_be_bytes(), &link[..]].concat();
        // The nonce is random although the key is used once: a restored backup repeats a key.
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &self.key)?).seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(&message),
            &mut sealed,
        )?;
        message.extend(nonce);
        message.extend(sealed);
        Ok(format!("{PREFIX}{}", URL.encode(message)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex<const N: usize>(value: &serde_json::Value) -> [u8; N] {
        let text = value.as_str().unwrap();
        std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    /// The page opens the same messages in tests/test_page.py.
    #[test]
    fn messages_fit_the_vector_shared_with_the_page() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/vectors/ring.json")).unwrap();
        let mut ring = Ring::new(&hex(&file["root"]));
        assert_eq!(ring.contact, hex(&file["contact"]));
        assert_eq!(ring.chain, hex(&file["chain"]));
        let link = file["link"].as_str().unwrap();
        for (n, message) in file["messages"].as_array().unwrap().iter().enumerate() {
            let at = message["time"].as_u64().unwrap() as u32;
            assert_eq!(
                ring.once().unwrap().seal_with(link, at, hex(&message["nonce"])).unwrap(),
                message["sealed"],
                "message {n}"
            );
            // Stored and read again after every message, as a program does.
            let (contact, chain, number) = ring.state();
            ring = Ring::resume(contact, chain, number);
        }
    }

    #[test]
    fn no_two_messages_are_alike() {
        let mut ring = Ring::new(&[7; 32]);
        let chain = ring.chain;
        let first = ring.once().unwrap().seal("AwAB", 1).unwrap();
        assert_ne!(chain, ring.chain);
        assert_ne!(first, ring.once().unwrap().seal("AwAB", 1).unwrap());
        // Even with the same state, as after a restored backup.
        assert_ne!(first, Ring::new(&[7; 32]).once().unwrap().seal("AwAB", 1).unwrap());
    }

    #[test]
    fn a_used_up_chain_and_a_broken_link_are_refused() {
        assert!(Ring::resume([0; 8], [0; 32], u32::MAX).once().is_err());
        assert!(Ring::new(&[7; 32]).once().unwrap().seal("no link!", 1).is_err());
    }
}
