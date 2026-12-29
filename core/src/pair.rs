// SPDX-License-Identifier: GPL-3.0-or-later
//! How two people become contacts: a phone with the guest page and a program.
//!
//! The program shows a link like that of a call with `pair=` before it, and the page connects as a
//! guest. After the key agreement of `keys.rs`, which a quantum computer does not break, both tell
//! each other over its channel how they are reached from then on. The page does the same in
//! `web/index.html`; both sides have to agree on every byte.
//!
//! ```text
//! phone     { endpoint, key, auth, sender, public }   where its notifications go, see push.rs
//! program   { name, link }                            who it is, and a link which stays
//! phone     kept                                      it has stored the contact
//! ```
//!
//! Then the program stores the contact too and closes the connection, which tells the phone that
//! both have it. Each message is sealed with AES-256-GCM, with one key for each direction, and its
//! number is the nonce. The root of the notifications (`ring.rs`) comes from the same agreement and
//! is never sent.
//!
//! The link which stays has a secret and a certificate made for this contact alone: whoever is
//! removed reaches nobody, and two contacts cannot see that they call the same device.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::digest;
use str0m::config::DtlsCert;

use crate::Trouble;
use crate::keys::Contact;
use crate::link::Invite;
use crate::net::{Happening, Host, mailbox};
use crate::push::Address;

/// In front of the link; a link of a call has no “=” there.
pub const PREFIX: &str = "pair=";
/// The last message of the phone.
const KEPT: &[u8] = b"kept";

/// The sealed messages of one side.
pub struct Talk {
    out: Lane,
    into: Lane,
    pub root: [u8; 32],
}

struct Lane {
    key: LessSafeKey,
    number: u8,
}

impl Lane {
    fn new(key: &[u8]) -> Result<Self> {
        Ok(Lane { key: LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key)?), number: 0 })
    }

    fn nonce(&mut self) -> Result<Nonce> {
        let mut nonce = [0; 12];
        nonce[11] = self.number;
        self.number = self.number.checked_add(1).context("too many messages")?;
        Ok(Nonce::assume_unique_for_key(nonce))
    }
}

impl Talk {
    pub fn of_host(keys: &Contact) -> Result<Self> {
        Self::new(&keys.host, &keys.guest, &keys.root)
    }

    /// The same from the other end.
    pub fn of_guest(keys: &Contact) -> Result<Self> {
        Self::new(&keys.guest, &keys.host, &keys.root)
    }

    fn new(out: &[u8], into: &[u8], root: &[u8]) -> Result<Self> {
        Ok(Talk { out: Lane::new(out)?, into: Lane::new(into)?, root: root.try_into()? })
    }

    pub fn seal(&mut self, text: &[u8]) -> Result<Vec<u8>> {
        let mut sealed = text.to_vec();
        let nonce = self.out.nonce()?;
        self.out.key.seal_in_place_append_tag(nonce, Aad::empty(), &mut sealed)?;
        Ok(sealed)
    }

    pub fn open(&mut self, sealed: &[u8]) -> Result<Vec<u8>> {
        let mut text = sealed.to_vec();
        let nonce = self.into.nonce()?;
        let length = self.into.key.open_in_place(nonce, Aad::empty(), &mut text)?.len();
        text.truncate(length);
        Ok(text)
    }
}

/// The invitation which one contact keeps, and the certificate it names.
pub struct Standing {
    /// None is the link of the call itself.
    pub name: Option<String>,
    pub invite: Invite,
    pub certificate: DtlsCert,
}

/// It holds secrets, so it never says what is in it.
impl std::fmt::Debug for Standing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Standing")
    }
}

impl Standing {
    pub fn new(name: &str) -> Result<Self> {
        let provider = crate::dtls::provider();
        let certificate = provider.dtls_provider.generate_certificate().context("certificate")?;
        let invite = Invite::new(fingerprint(&certificate)?)?;
        Ok(Standing { name: Some(name.into()), invite, certificate })
    }

    /// From what `secrets` gave.
    pub fn stored(name: &str, secret: [u8; 32], certificate: Vec<u8>, private_key: Vec<u8>) -> Result<Self> {
        let certificate = DtlsCert { certificate, private_key };
        let invite = Invite::stored(secret, fingerprint(&certificate)?);
        Ok(Standing { name: Some(name.into()), invite, certificate })
    }

    /// The secret of the link, the certificate and its private key, to be stored.
    pub fn secrets(&self) -> (&[u8; 32], &[u8], &[u8]) {
        (self.invite.secret(), &self.certificate.certificate, &self.certificate.private_key)
    }
}

fn fingerprint(certificate: &DtlsCert) -> Result<[u8; 32]> {
    Ok(digest::digest(&digest::SHA256, &certificate.certificate).as_ref().try_into()?)
}

/// What a new contact has told.
pub struct Agreed {
    /// For `Address::read`.
    pub card: String,
    /// For `Ring::new`.
    pub root: [u8; 32],
}

/// Waits for the phone which opens the link of `host` and exchanges everything with it. `me` is the
/// name it shows, `contact` the invitation it keeps. `hold` puts the keys away before the phone gets an
/// answer, beside the connection, since it may wait for a person who opens the keyring. `keep` counts the
/// contact as added once the phone has it, and has to be quick: the phone waits 10 seconds and then forgets
/// it. Gives false if a signal came first; without true, whatever `hold` stored is of no use.
pub fn meet(
    host: &mut Host,
    me: &str,
    contact: &Standing,
    signal: &AtomicUsize,
    hold: impl FnOnce(Agreed) -> Result<()> + Send,
    keep: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    host.pair();
    let (_post, inbox) = mailbox::<()>()?;
    std::thread::scope(|scope| {
        let (mut hold, mut holding, mut told) = (Some(hold), None, false);
        while signal.load(Relaxed) == 0 {
            for happening in host.drive()? {
                match happening {
                    Happening::Contact(text) => {
                        if let Some(hold) = hold.take() {
                            let card = String::from_utf8(text)?;
                            Address::read(&card)?;
                            let root = host.contact_root().context("root")?;
                            holding = Some(scope.spawn(move || hold(Agreed { card, root })));
                        } else {
                            ensure!(told && text == KEPT, "last message");
                            keep()?;
                            host.hang_up();
                            return Ok(true);
                        }
                    }
                    Happening::Closed(_) => return Err(Trouble::LeftEarly.into()),
                    Happening::Expired => return Err(Trouble::Expired.into()),
                    _ => {}
                }
            }
            if let Some(held) = holding.take_if(|held| held.is_finished()) {
                held.join().map_err(|_| anyhow!("keyring"))??;
                let link = host.standing_fragment(contact);
                host.tell_contact(serde_json::json!({ "name": me, "link": link }).to_string().as_bytes())?;
                told = true;
            }
            let pause = if holding.is_some() { 20 } else { 250 };
            host.wait(&inbox, Duration::from_millis(pause))?;
        }
        Ok(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::Link;
    use std::net::IpAddr;
    use std::time::Instant;

    const LOCAL: [IpAddr; 1] = [IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)];

    /// Keys made up for the test; the page tells real ones.
    fn card(host: &str) -> String {
        use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
        use base64::Engine;
        let url = |b: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b);
        let pair = aws_lc_rs::agreement::PrivateKey::generate(&aws_lc_rs::agreement::ECDH_P256).unwrap();
        let private: EcPrivateKeyBin<'_> = pair.as_be_bytes().unwrap();
        let public = url(pair.compute_public_key().unwrap().as_ref());
        serde_json::json!({ "endpoint": format!("https://{host}/a"), "key": public, "auth": url(&[1; 16]),
            "sender": url(private.as_ref()), "public": public })
        .to_string()
    }

    /// A guest which says `told` one after the other, each after an answer. Gives the answers and
    /// its root.
    fn phone(fragment: &str, told: Vec<String>) -> std::thread::JoinHandle<(Vec<String>, Option<[u8; 32]>)> {
        let link = Link::read(fragment).unwrap();
        std::thread::spawn(move || {
            let mut guest = Host::join(&link, &LOCAL).unwrap();
            guest.pair();
            guest.connect().unwrap();
            let (_post, inbox) = mailbox::<()>().unwrap();
            let (mut told, mut heard, mut root) = (told.into_iter(), Vec::new(), None);
            let end = Instant::now() + Duration::from_secs(10);
            while Instant::now() < end {
                for happening in guest.drive().unwrap() {
                    match happening {
                        Happening::Connected => root = guest.contact_root(),
                        Happening::Contact(text) => heard.push(String::from_utf8(text).unwrap()),
                        Happening::Closed(_) | Happening::Failed(_) => return (heard, root),
                        _ => continue,
                    }
                    if let Some(text) = told.next() {
                        guest.tell_contact(text.as_bytes()).unwrap();
                    }
                }
                guest.wait(&inbox, Duration::from_millis(20)).unwrap();
            }
            panic!("the program did not close the connection");
        })
    }

    #[test]
    fn both_sides_keep_the_same_contact_and_it_can_call() {
        let mut host = Host::new(&LOCAL, 0).unwrap();
        let contact = Standing::new("Anna").unwrap();
        let theirs = card("web.push.apple.com");
        let phone = phone(&host.fragment(), vec![theirs.clone(), "kept".into()]);
        let (mut kept, mut counted) = (None, false);
        let done = meet(
            &mut host,
            "Ben",
            &contact,
            &AtomicUsize::new(0),
            |agreed| {
                // As long as somebody needs to open the keyring.
                std::thread::sleep(Duration::from_secs(1));
                kept = Some(agreed);
                Ok(())
            },
            || {
                counted = true;
                Ok(())
            },
        );
        assert!(done.unwrap() && counted);
        let (heard, root) = phone.join().unwrap();
        let kept = kept.unwrap();
        assert_eq!((kept.card, Some(kept.root)), (theirs, root));
        let told: serde_json::Value = serde_json::from_str(&heard[0]).unwrap();
        assert_eq!(told["name"], "Ben");

        // Later the contact calls with the link it has kept, while Amsel waits for somebody else.
        let (secret, certificate, private) = contact.secrets();
        let stored = Standing::stored("Anna", *secret, certificate.into(), private.into()).unwrap();
        let mut link = Link::read(told["link"].as_str().unwrap()).unwrap();
        drop(host);
        let mut host = Host::new(&LOCAL, 0).unwrap();
        host.admit(vec![Standing::new("Carla").unwrap(), stored]);
        link.addresses[0].set_port(host.port());
        let mut guest = Host::join(&link, &LOCAL).unwrap();
        guest.connect().unwrap();
        let (_post, inbox) = mailbox::<()>().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let (mut here, mut there) = (false, false);
        while !(here && there) {
            assert!(Instant::now() < end, "the contact does not get through");
            here |= host.drive().unwrap().iter().any(|h| matches!(h, Happening::Connected));
            there |= guest.drive().unwrap().iter().any(|h| matches!(h, Happening::Connected));
            host.wait(&inbox, Duration::from_millis(2)).unwrap();
        }
        assert_eq!((host.caller(), host.code()), (Some("Anna"), guest.code()));
    }

    #[test]
    fn an_address_of_no_push_service_adds_nobody() {
        let mut host = Host::new(&LOCAL, 0).unwrap();
        let contact = Standing::new("Anna").unwrap();
        let phone = phone(&host.fragment(), vec![card("example.org"), "kept".into()]);
        let met =
            meet(&mut host, "Ben", &contact, &AtomicUsize::new(0), |_| panic!("held"), || panic!("kept"));
        assert!(met.is_err());
        host.hang_up();
        assert!(phone.join().unwrap().0.is_empty());
    }

    #[test]
    fn a_phone_which_leaves_or_hurries_adds_nobody() {
        let theirs = card("web.push.apple.com");
        // The second message comes before the answer; the other phone only waits until the end.
        for told in [vec![theirs.clone(), "kept".into()], vec![theirs]] {
            let mut host = Host::new(&LOCAL, 0).unwrap();
            let (contact, hurries) = (Standing::new("Anna").unwrap(), told.len() == 2);
            let mut guest = Host::join(&Link::read(&host.fragment()).unwrap(), &LOCAL).unwrap();
            let phone = std::thread::spawn(move || {
                guest.pair();
                guest.connect().unwrap();
                let (_post, inbox) = mailbox::<()>().unwrap();
                let end = Instant::now() + Duration::from_secs(10);
                while Instant::now() < end {
                    for happening in guest.drive().unwrap() {
                        match happening {
                            Happening::Connected => {
                                told.iter().for_each(|text| guest.tell_contact(text.as_bytes()).unwrap());
                            }
                            Happening::Contact(_) => {
                                guest.hang_up();
                                return;
                            }
                            Happening::Closed(_) | Happening::Failed(_) => return,
                            _ => {}
                        }
                    }
                    guest.wait(&inbox, Duration::from_millis(20)).unwrap();
                }
            });
            let hold = |_| {
                std::thread::sleep(Duration::from_millis(300));
                Ok(())
            };
            let met = meet(&mut host, "Ben", &contact, &AtomicUsize::new(0), hold, || panic!("kept"));
            let left = met.unwrap_err();
            assert_eq!(matches!(left.downcast_ref(), Some(Trouble::LeftEarly)), !hurries, "{left}");
            host.hang_up();
            phone.join().unwrap();
        }
    }

    #[test]
    fn a_message_counts_once_and_in_its_direction() {
        let keys = Contact { guest: vec![1; 32], host: vec![2; 32], root: vec![3; 32] };
        let (mut phone, mut program) = (Talk::of_guest(&keys).unwrap(), Talk::of_host(&keys).unwrap());
        let sealed = phone.seal(b"kept").unwrap();
        assert_eq!(program.open(&sealed).unwrap(), b"kept");
        assert!(program.open(&sealed).is_err());
        assert!(Talk::of_guest(&keys).unwrap().open(&sealed).is_err());
    }
}
