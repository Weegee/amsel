// SPDX-License-Identifier: GPL-3.0-or-later
//! A notification for the guest page on somebody's home screen, sent without a server of our own:
//! Web Push (RFC 8030) with its encryption (RFC 8291) and the signature of the sender (VAPID,
//! RFC 8292). This module only builds the request; what sends it is up to the device.
//!
//! A web app has one subscription, which is bound to one sender key. So the phone makes that key
//! itself and gives it to each of its contacts, together with its address. The signature therefore
//! tells the push service nothing about who calls, and the page trusts only what `ring.rs` sealed.

use anyhow::{Context, Result, bail, ensure};
use aws_lc_rs::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{ECDH_P256, PrivateKey, UnparsedPublicKey, agree};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use aws_lc_rs::{hkdf, rand};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL;
use serde_json::json;

/// The push services of the browsers. Whoever becomes a contact names an address this device sends
/// to, so it must not be able to name any other.
const SERVICES: [&str; 3] = ["web.push.apple.com", "fcm.googleapis.com", "updates.push.services.mozilla.com"];
/// What every push service has to accept (RFC 8030, section 7.2).
const BODY_MAX: usize = 4096;
/// Salt, record size, length of the key, key.
const HEADER: usize = 16 + 4 + 1 + 65;
/// End mark and tag.
const TRAILER: usize = 1 + 16;
/// How long a signature is valid; more than a day is refused.
const SIGNED_FOR: u64 = 3600;

/// Where the notifications of one contact go. Everything in it is private.
pub struct Address {
    host: &'static str,
    path: String,
    /// Public key and secret of the subscription.
    key: [u8; 65],
    auth: [u8; 16],
    sender: EcdsaKeyPair,
    sender_public: [u8; 65],
}

/// A POST over HTTPS to port 443.
pub struct Request {
    pub host: &'static str,
    pub path: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Address {
    /// `endpoint`, `key` (p256dh) and `auth` are those of the subscription; `sender` is the
    /// private and the public key it was made for.
    pub fn new(endpoint: &str, key: [u8; 65], auth: [u8; 16], sender: (&[u8; 32], [u8; 65])) -> Result<Self> {
        let rest = endpoint.strip_prefix("https://").context("the push address needs https")?;
        let (name, path) = rest.split_once('/').context("the push address has no path")?;
        let Some(host) = SERVICES.into_iter().find(|service| *service == name) else {
            bail!("the push address belongs to no known push service");
        };
        // It becomes part of the first line of the request.
        ensure!(
            path.len() <= 1024 && path.bytes().all(|b| b.is_ascii_graphic() && b != b'#'),
            "push address"
        );
        let (private, sender_public) = sender;
        let sender = EcdsaKeyPair::from_private_key_and_public_key(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            private,
            &sender_public,
        )?;
        Ok(Address { host, path: format!("/{path}"), key, auth, sender, sender_public })
    }

    /// What a phone tells about itself when it becomes a contact, see `pair.rs`.
    pub fn read(card: &str) -> Result<Self> {
        let card: serde_json::Value = serde_json::from_str(card).context("card")?;
        let text = |name: &str| card[name].as_str().context("card");
        let sender = bytes(text("sender")?)?;
        Address::new(
            text("endpoint")?,
            bytes(text("key")?)?,
            bytes(text("auth")?)?,
            (&sender, bytes(text("public")?)?),
        )
    }

    /// The request for one message. `site` is the origin of the guest page, which names the sender
    /// to the push service; `now` is in seconds since 1970. After `lifetime` seconds the message is
    /// of no use and is dropped.
    pub fn request(&self, message: &[u8], site: &str, now: u64, lifetime: u32) -> Result<Request> {
        let mut salt = [0; 16];
        rand::fill(&mut salt).context("random numbers")?;
        let body = self.encrypt(message, PrivateKey::generate(&ECDH_P256)?, salt)?;
        Ok(Request {
            host: self.host,
            path: self.path.clone(),
            headers: vec![
                ("Authorization", self.sign(site, now)?),
                ("Content-Encoding", "aes128gcm".into()),
                ("Content-Type", "application/octet-stream".into()),
                ("TTL", lifetime.to_string()),
                ("Urgency", "high".into()),
            ],
            body,
        })
    }

    fn sign(&self, site: &str, now: u64) -> Result<String> {
        let head = json!({ "typ": "JWT", "alg": "ES256" });
        let claims = json!({ "aud": format!("https://{}", self.host), "exp": now + SIGNED_FOR, "sub": site });
        let text = format!("{}.{}", URL.encode(head.to_string()), URL.encode(claims.to_string()));
        let signature = self.sender.sign(&rand::SystemRandom::new(), text.as_bytes())?;
        Ok(format!("vapid t={text}.{}, k={}", URL.encode(signature), URL.encode(self.sender_public)))
    }

    /// RFC 8291, section 3.4, in one record of RFC 8188.
    fn encrypt(&self, message: &[u8], ours: PrivateKey, salt: [u8; 16]) -> Result<Vec<u8>> {
        ensure!(message.len() <= BODY_MAX - HEADER - TRAILER, "too long for a notification");
        let public = ours.compute_public_key()?;
        let theirs = UnparsedPublicKey::new(&ECDH_P256, &self.key);
        let input: [u8; 32] = agree(&ours, theirs, anyhow::anyhow!("push key"), |shared| {
            Ok(derive(&self.auth, shared, &[b"WebPush: info\0", &self.key, public.as_ref()]))
        })?;
        let key: [u8; 16] = derive(&salt, &input, &[b"Content-Encoding: aes128gcm\0"]);
        let nonce: [u8; 12] = derive(&salt, &input, &[b"Content-Encoding: nonce\0"]);
        let mut sealed = [message, &[2]].concat();
        LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &key)?).seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::empty(),
            &mut sealed,
        )?;
        Ok([&salt[..], &(BODY_MAX as u32).to_be_bytes(), &[65], public.as_ref(), &sealed].concat())
    }
}

fn bytes<const N: usize>(text: &str) -> Result<[u8; N]> {
    URL.decode(text)?.try_into().map_err(|_| anyhow::anyhow!("length"))
}

/// HKDF with SHA-256, extract and expand.
fn derive<const N: usize>(salt: &[u8], input: &[u8], info: &[&[u8]]) -> [u8; N] {
    struct Len(usize);
    impl hkdf::KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let mut out = [0; N];
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(input);
    prk.expand(info, Len(N)).and_then(|okm| okm.fill(&mut out)).expect("HKDF length");
    out
}

/// The notification of a call. `ring` comes from `Ring::seal`, `page` is the address of the guest
/// page. Safari shows it by itself (declarative Web Push); `mutable` lets `web/sw.js` put in the
/// name of the caller first, which stands nowhere in here. `title` and `body` are for the case that
/// it cannot.
pub fn call(page: &str, ring: &str, title: &str, body: &str) -> Vec<u8> {
    json!({
        "web_push": 8030,
        "mutable": true,
        "notification": { "title": title, "body": body, "navigate": format!("{page}#{ring}") },
    })
    .to_string()
    .into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, KeyPair, UnparsedPublicKey as Verifier};

    fn bytes<const N: usize>(text: &str) -> [u8; N] {
        super::bytes(text).unwrap()
    }

    // The example of RFC 8291, section 5 and appendix A.
    const THEIRS: &str =
        "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
    const OURS: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
    const OURS_PUBLIC: &str =
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
    const BODY: &str = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";

    fn address(endpoint: &str) -> Result<Address> {
        // Any key pair will do as the one of the sender.
        Address::new(
            endpoint,
            bytes(THEIRS),
            bytes("BTBZMqHH6r4Tts7J_aSIgg"),
            (&bytes(OURS), bytes(OURS_PUBLIC)),
        )
    }

    #[test]
    fn the_encryption_fits_rfc_8291() {
        let ours = PrivateKey::from_private_key(&ECDH_P256, &bytes::<32>(OURS)).unwrap();
        let body = address("https://web.push.apple.com/a")
            .unwrap()
            .encrypt(b"When I grow up, I want to be a watermelon", ours, bytes("DGv6ra1nlYgDCS1FRnbzlw"))
            .unwrap();
        assert_eq!(URL.encode(body), BODY);
    }

    #[test]
    fn only_push_services_are_addresses() {
        assert!(address("https://web.push.apple.com/QGuQyavXutnMH").is_ok());
        for wrong in [
            "http://web.push.apple.com/a",
            "https://192.0.2.1/a",
            "https://web.push.apple.com.example.org/a",
            "https://web.push.apple.com@example.org/a",
            "https://web.push.apple.com:8443/a",
            "https://web.push.apple.com",
            "https://web.push.apple.com/a b",
            "https://web.push.apple.com/a\r\nX: y",
        ] {
            assert!(address(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_card_of_a_phone_is_read() {
        let card = |host: &str| {
            json!({ "endpoint": format!("https://{host}/a"), "key": THEIRS, "auth": "BTBZMqHH6r4Tts7J_aSIgg",
                "sender": OURS, "public": OURS_PUBLIC })
            .to_string()
        };
        assert_eq!(Address::read(&card("web.push.apple.com")).unwrap().path, "/a");
        for wrong in [card("example.org"), card("web.push.apple.com").replace(OURS, "AAAA"), "[]".into()] {
            assert!(Address::read(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_request_is_signed_for_its_push_service() {
        let address = address("https://web.push.apple.com/a?b=c").unwrap();
        let request = address.request(b"hello", "https://example.org", 1_000_000, 600).unwrap();
        assert_eq!((request.host, &request.path[..]), ("web.push.apple.com", "/a?b=c"));
        let header = |name| &request.headers.iter().find(|(n, _)| *n == name).unwrap().1[..];
        assert_eq!((header("TTL"), header("Urgency")), ("600", "high"));
        let (token, key) =
            header("Authorization").strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(key, OURS_PUBLIC);
        let (text, signature) = token.rsplit_once('.').unwrap();
        Verifier::new(&ECDSA_P256_SHA256_FIXED, address.sender.public_key())
            .verify(text.as_bytes(), &URL.decode(signature).unwrap())
            .unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&URL.decode(text.split_once('.').unwrap().1).unwrap()).unwrap();
        let expected =
            json!({ "aud": "https://web.push.apple.com", "exp": 1_003_600, "sub": "https://example.org" });
        assert_eq!(claims, expected);
    }

    #[test]
    fn a_call_fits_into_a_notification() {
        // A link with sixteen IPv6 addresses is longer than any computer makes one.
        let link = URL.encode([3; 67 + 16 * 17]);
        let ring = crate::ring::Ring::new(&[7; 32]).once().unwrap().seal(&link, 1).unwrap();
        let message = call("https://example.org/amsel/", &ring, "Amsel", "Incoming call");
        let address = address("https://web.push.apple.com/a").unwrap();
        let request = address.request(&message, "https://example.org", 1, 1).unwrap();
        assert_eq!(request.body.len(), message.len() + HEADER + TRAILER);
        assert!(address.request(&[0; BODY_MAX], "https://example.org", 1, 1).is_err());
        let told: serde_json::Value = serde_json::from_slice(&message).unwrap();
        assert_eq!(told["notification"]["navigate"], format!("https://example.org/amsel/#{ring}"));
    }
}
