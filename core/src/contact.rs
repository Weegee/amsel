// SPDX-License-Identifier: GPL-3.0-or-later
//! A stored contact, the same on the desktop and on Android, and the request which makes their
//! phone ring. Where the text of a contact is kept is up to the device; it holds keys.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::pair::Standing;
use crate::push::{self, Address, Request};
use crate::ring::{Once, Ring};

const NAME_MAX: usize = 60;
/// How long the push service keeps a notification, in seconds.
const LIFETIME: u32 = 3600;

/// Whether this can be the name of a contact.
pub fn name_fits(name: &str) -> bool {
    let length = name.chars().count();
    (1..=NAME_MAX).contains(&length) && name.trim() == name && !name.chars().any(char::is_control)
}

/// What is kept for one contact.
pub struct Saved {
    pub ring: Ring,
    /// Where the notifications go, for `Address::read`.
    pub card: String,
    /// The guest page the contact has.
    pub page: String,
    pub standing: Standing,
}

impl Saved {
    /// One line without tabs, to be stored. It holds secrets.
    pub fn text(&self) -> String {
        let (contact, chain, number) = self.ring.state();
        let (secret, certificate, private) = self.standing.secrets();
        json!({ "contact": hex(&contact), "chain": hex(&chain), "number": number, "card": self.card,
            "page": self.page, "secret": hex(secret), "certificate": hex(certificate),
            "private": hex(private) })
        .to_string()
    }

    /// From what `text` gave.
    pub fn read(name: &str, text: &str) -> Result<Saved> {
        let value: Value = serde_json::from_str(text).ok().context("entry")?;
        let text = |key: &str| value[key].as_str().context("entry");
        let bytes = |key: &str| unhex(text(key)?).context("entry");
        let array = |key: &str| <[u8; 32]>::try_from(bytes(key)?).ok().context("entry");
        let contact = bytes("contact")?.try_into().ok().context("entry")?;
        let number = value["number"].as_u64().and_then(|n| n.try_into().ok()).context("entry")?;
        Ok(Saved {
            ring: Ring::resume(contact, array("chain")?, number),
            card: text("card")?.into(),
            page: text("page")?.into(),
            standing: Standing::stored(name, array("secret")?, bytes("certificate")?, bytes("private")?)?,
        })
    }
}

/// The notification which carries the link `url` of a call. `body` is what the phone shows, `now`
/// is in seconds since 1970. The ring of the contact has to be stored before this is sent.
pub fn request(once: Once, address: &Address, url: &str, body: &str, now: u64) -> Result<Request> {
    let (page, fragment) = url.split_once('#').context("link")?;
    let ring = once.seal(fragment, now.try_into()?)?;
    let message = push::call(page, &ring, "Amsel", body);
    address.request(&message, origin(page), now, LIFETIME)
}

fn origin(page: &str) -> &str {
    let host = page.find("://").map_or(0, |at| at + 3);
    page[host..].find('/').map_or(page, |end| &page[..host + end])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_contact_reads_back_and_the_ring_goes_on() {
        let standing = Standing::new("Anna").unwrap();
        let ring = Ring::new(&[7; 32]);
        let page = "https://example.org/".into();
        let mut saved = Saved { ring, card: "{}".into(), page, standing };
        saved.ring.once().unwrap();
        // A key which was used once must not come back after the contact was stored.
        let state = saved.ring.state();
        assert_eq!(state.2, 1);
        let text = saved.text();
        assert_eq!(Saved::read("Anna", &text).unwrap().ring.state(), state);
        assert!(!text.contains(['\t', '\n']));
        assert_eq!(Saved::read("Anna", &text).unwrap().text(), text);
        assert!(Saved::read("Anna", "-").is_err());
    }

    #[test]
    fn names_and_origins() {
        assert!(name_fits("Anna B"));
        for name in ["", " Anna", "a\tb", &"x".repeat(61)] {
            assert!(!name_fits(name), "{name:?}");
        }
        assert_eq!(origin("https://example.org/page/"), "https://example.org");
        assert_eq!(origin("https://example.org"), "https://example.org");
        assert_eq!(origin("http://127.0.0.1:8000"), "http://127.0.0.1:8000");
    }
}
