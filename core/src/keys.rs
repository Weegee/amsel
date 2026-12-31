// SPDX-License-Identifier: GPL-3.0-or-later
//! The key agreement of a call, inside a data channel, before any picture or sound.
//!
//! This is the key schedule of TLS 1.3 (RFC 8446, section 7.1) in its mode with a pre-shared key and
//! a key exchange (`psk_dhe_ke`), with the hybrid group X25519MLKEM768 (RFC 10024, built as
//! RFC 9954 describes) and SHA-384. The pre-shared key comes from the secret of the link. Both sides
//! prove with a `Finished` that they hold the same keys. The guest page does the same in
//! `web/index.html`; both sides have to agree on every byte.
//!
//! ```text
//! guest hello   1, version, ML-KEM key (1184), X25519 key (32), commitment (48)
//! host hello    2, version, ML-KEM ciphertext (1088), X25519 key (32), nonce (32), Finished (48)
//! guest done    3, version, nonce (32), Finished (48)
//! ```

use anyhow::{Context, Result, ensure};
use aws_lc_rs::agreement::{PrivateKey, UnparsedPublicKey, X25519, agree};
use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::kem::{EncapsulationKey, ML_KEM_768};
use aws_lc_rs::{digest, hkdf, hmac, rand};

use crate::link::VERSION;

/// Size of SHA-384.
const HASH: usize = 48;
const KEM_KEY: usize = 1184;
const NONCE: usize = 32;
const GUEST_HELLO: usize = 2 + KEM_KEY + 32 + HASH;
const GUEST_DONE: usize = 2 + NONCE + HASH;

/// One secret of the key schedule.
type Bytes = Vec<u8>;

/// The functions of TLS 1.3 over one hash function.
#[derive(Clone, Copy)]
struct Schedule {
    hmac: hmac::Algorithm,
    hkdf: hkdf::Algorithm,
    hashing: &'static digest::Algorithm,
}

const SCHEDULE: Schedule =
    Schedule { hmac: hmac::HMAC_SHA384, hkdf: hkdf::HKDF_SHA384, hashing: &digest::SHA384 };

impl Schedule {
    fn hash(self, data: &[u8]) -> Bytes {
        digest::digest(self.hashing, data).as_ref().into()
    }

    fn mac(self, key: &[u8], data: &[u8]) -> Bytes {
        hmac::sign(&hmac::Key::new(self.hmac, key), data).as_ref().into()
    }

    /// HKDF-Extract is HMAC with the salt as the key (RFC 5869, section 2.2).
    fn extract(self, salt: &[u8], input: &[u8]) -> Bytes {
        self.mac(salt, input)
    }

    /// HKDF-Expand-Label (RFC 8446, section 7.1).
    fn expand(self, secret: &[u8], label: &str, context: &[u8], len: usize) -> Bytes {
        struct Len(usize);
        impl hkdf::KeyType for Len {
            fn len(&self) -> usize {
                self.0
            }
        }
        let info: [&[u8]; 6] = [
            &(len as u16).to_be_bytes(),
            &[6 + label.len() as u8],
            b"tls13 ",
            label.as_bytes(),
            &[context.len() as u8],
            context,
        ];
        let mut out = vec![0; len];
        let prk = hkdf::Prk::new_less_safe(self.hkdf, secret);
        // At most 48 bytes are asked for, which is one block.
        prk.expand(&info, Len(len)).and_then(|okm| okm.fill(&mut out)).expect("HKDF length");
        out
    }

    fn derive(self, secret: &[u8], label: &str, transcript: &[u8]) -> Bytes {
        self.expand(secret, label, &self.hash(transcript), self.hashing.output_len())
    }

    fn finished(self, traffic: &[u8], transcript: &[u8]) -> Bytes {
        let key = self.expand(traffic, "finished", b"", self.hashing.output_len());
        self.mac(&key, &self.hash(transcript))
    }

    /// Handshake secret and master secret, from the pre-shared key and the shared secret.
    fn secrets(self, psk: &[u8], shared: &[u8]) -> (Bytes, Bytes) {
        let zero = vec![0; self.hashing.output_len()];
        let early = self.extract(&zero, psk);
        let handshake = self.extract(&self.derive(&early, "derived", b""), shared);
        let master = self.extract(&self.derive(&handshake, "derived", b""), &zero);
        (handshake, master)
    }

    /// The exporter of RFC 8446, section 7.5.
    fn export(self, exporter: &[u8], label: &str, context: &[u8]) -> Bytes {
        let secret = self.derive(exporter, label, b"");
        self.expand(&secret, "exporter", &self.hash(context), 32)
    }
}

/// What both sides hold once each has proved the same keys to the other.
pub struct Keys {
    pub guest_audio: Bytes,
    pub guest_video: Bytes,
    pub host_audio: Bytes,
    pub host_video: Bytes,
    pub guest_report: Bytes,
    /// Under these each side says which of its devices are off, one key for each direction.
    pub guest_state: Bytes,
    pub host_state: Bytes,
    pub host_report: Bytes,
    /// For two people who become contacts, see `pair.rs`.
    pub contact: Contact,
    /// Six digits both sides can read to each other.
    pub code: String,
    /// A random name of this connection, the same on both sides, so that their reports can be put
    /// together. It tells nothing about the keys or the code.
    pub name: String,
}

/// What each side seals with, and the root of the notifications of `ring.rs`.
pub struct Contact {
    pub guest: Bytes,
    pub host: Bytes,
    pub root: Bytes,
}

impl Contact {
    fn new(exporter: &[u8]) -> Self {
        let key = |label: &str| SCHEDULE.export(exporter, label, b"");
        Contact {
            guest: key("EXPORTER-amsel guest contact"),
            host: key("EXPORTER-amsel host contact"),
            root: key("EXPORTER-amsel contact root"),
        }
    }
}

/// The side of the program, between its answer and the last message of the guest.
pub struct Exchange {
    keys: Keys,
    /// Of the nonce which the last message has to show.
    commitment: Bytes,
    exporter: Bytes,
    traffic: Bytes,
    transcript: Vec<u8>,
    nonce: [u8; NONCE],
}

/// Everything random in the answer of the program, given only by tests.
struct Fresh {
    x25519: PrivateKey,
    nonce: [u8; NONCE],
    ciphertext: Vec<u8>,
    kem_shared: Vec<u8>,
}

impl Exchange {
    /// Answers the first message of the guest. `prints` are the certificate fingerprints of the
    /// program and of the guest.
    pub fn answer(psk: &[u8], prints: [&[u8]; 2], hello: &[u8]) -> Result<(Self, Vec<u8>)> {
        let kem = hello.get(2..2 + KEM_KEY).context("length")?;
        // The library checks the key as FIPS 203, section 7.2, asks for.
        let kem = EncapsulationKey::new(&ML_KEM_768, kem)?;
        let (ciphertext, kem_shared) = kem.encapsulate()?;
        let mut nonce = [0; NONCE];
        rand::fill(&mut nonce)?;
        let fresh = Fresh {
            x25519: PrivateKey::generate(&X25519)?,
            nonce,
            ciphertext: ciphertext.as_ref().into(),
            kem_shared: kem_shared.as_ref().into(),
        };
        Self::answer_with(psk, prints, hello, fresh)
    }

    fn answer_with(psk: &[u8], prints: [&[u8]; 2], hello: &[u8], fresh: Fresh) -> Result<(Self, Vec<u8>)> {
        ensure!(hello.len() == GUEST_HELLO && hello[..2] == [1, VERSION], "first message");
        let (x25519, commitment) = hello[2 + KEM_KEY..].split_at(32);
        let peer = UnparsedPublicKey::new(&X25519, x25519);
        // ML-KEM first, as the group X25519MLKEM768 has it.
        let shared = agree(&fresh.x25519, peer, anyhow::anyhow!("X25519"), |x| {
            Ok([&fresh.kem_shared[..], x].concat())
        })?;
        let public = fresh.x25519.compute_public_key()?;

        let s = SCHEDULE;
        let mut transcript = [b"amsel key agreement", prints[0], prints[1], hello].concat();
        let mut answer = [&[2, VERSION], &fresh.ciphertext[..], public.as_ref(), &fresh.nonce].concat();
        transcript.extend(&answer);
        let (handshake, master) = s.secrets(psk, &shared);
        let traffic = s.derive(&handshake, "c hs traffic", &transcript);
        let finished = s.finished(&s.derive(&handshake, "s hs traffic", &transcript), &transcript);
        answer.extend(&finished);
        transcript.extend(&finished);
        let exporter = s.derive(&master, "exp master", &transcript);
        let key = |label: &str| s.export(&exporter, label, b"");
        let keys = Keys {
            guest_audio: key("EXPORTER-amsel guest audio"),
            guest_video: key("EXPORTER-amsel guest video"),
            host_audio: key("EXPORTER-amsel host audio"),
            host_video: key("EXPORTER-amsel host video"),
            guest_report: key("EXPORTER-amsel guest report"),
            guest_state: key("EXPORTER-amsel guest state"),
            host_state: key("EXPORTER-amsel host state"),
            host_report: key("EXPORTER-amsel host report"),
            contact: Contact::new(&exporter),
            code: String::new(),
            name: name(&s.export(&exporter, "EXPORTER-amsel report", b"")),
        };
        let commitment = commitment.into();
        Ok((Exchange { keys, commitment, exporter, traffic, transcript, nonce: fresh.nonce }, answer))
    }

    /// Checks the last message. Only then may anything be sent or accepted.
    pub fn confirm(mut self, done: &[u8]) -> Result<Keys> {
        ensure!(done.len() == GUEST_DONE && done[..2] == [3, VERSION], "last message");
        let (told, finished) = done.split_at(2 + NONCE);
        let nonce = &told[2..];
        self.transcript.extend(told);
        let expected = SCHEDULE.finished(&self.traffic, &self.transcript);
        verify_slices_are_equal(&expected, finished).context("Finished")?;
        verify_slices_are_equal(&commit(nonce), &self.commitment).context("commitment")?;
        self.keys.code = code(&self.exporter, nonce, &self.nonce);
        Ok(self.keys)
    }
}

/// The guest is bound to its nonce before it sees the one of the program. So whoever sits between
/// both cannot search for keys which give the same digits on both sides.
fn commit(nonce: &[u8]) -> Bytes {
    SCHEDULE.hash(&[b"amsel commitment", nonce].concat())
}

fn name(exported: &[u8]) -> String {
    exported[..8].iter().map(|b| format!("{b:02x}")).collect()
}

fn code(exporter: &[u8], guest: &[u8], host: &[u8]) -> String {
    let b = SCHEDULE.export(exporter, "EXPORTER-amsel code", &[guest, host].concat());
    let n = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// The side of a guest which is Amsel itself; the guest page does the same.
pub mod guest {
    use super::*;
    use aws_lc_rs::kem::{Ciphertext, DecapsulationKey};

    pub struct Hello {
        pub kem: DecapsulationKey,
        pub x25519: PrivateKey,
        pub nonce: [u8; NONCE],
        pub message: Vec<u8>,
    }

    pub fn hello() -> Result<Hello> {
        let mut nonce = [0; NONCE];
        rand::fill(&mut nonce)?;
        let (kem, x25519) = (DecapsulationKey::generate(&ML_KEM_768)?, PrivateKey::generate(&X25519)?);
        let public = kem.encapsulation_key()?.key_bytes()?.as_ref().to_vec();
        with(kem, &public, x25519, nonce)
    }

    /// Some libraries cannot tell the public key of an ML-KEM key they were given.
    pub fn with(
        kem: DecapsulationKey,
        public: &[u8],
        x25519: PrivateKey,
        nonce: [u8; NONCE],
    ) -> Result<Hello> {
        let x = x25519.compute_public_key()?;
        let message = [&[1, VERSION], public, x.as_ref(), &commit(&nonce)].concat();
        Ok(Hello { kem, x25519, nonce, message })
    }

    /// Checks the answer of the program and gives the last message.
    pub fn finish(psk: &[u8], prints: [&[u8]; 2], hello: &Hello, answer: &[u8]) -> Result<(Keys, Vec<u8>)> {
        ensure!(answer.len() == 2 + 1088 + 32 + NONCE + HASH && answer[..2] == [2, VERSION], "answer");
        let (told, finished) = answer.split_at(answer.len() - HASH);
        let (ciphertext, rest) = told[2..].split_at(1088);
        let (x, nonce) = rest.split_at(32);
        let kem = hello.kem.decapsulate(Ciphertext::from(ciphertext))?;
        let shared =
            agree(&hello.x25519, UnparsedPublicKey::new(&X25519, x), anyhow::anyhow!("X25519"), |x| {
                Ok([kem.as_ref(), x].concat())
            })?;
        let s = SCHEDULE;
        let mut transcript = [b"amsel key agreement", prints[0], prints[1], &hello.message, told].concat();
        let (handshake, master) = s.secrets(psk, &shared);
        let traffic = s.derive(&handshake, "c hs traffic", &transcript);
        let expected = s.finished(&s.derive(&handshake, "s hs traffic", &transcript), &transcript);
        verify_slices_are_equal(&expected, finished).context("Finished")?;
        transcript.extend(finished);
        let exporter = s.derive(&master, "exp master", &transcript);
        let mut done = [&[3, VERSION], &hello.nonce[..]].concat();
        transcript.extend(&done);
        done.extend(s.finished(&traffic, &transcript));
        let key = |label: &str| s.export(&exporter, label, b"");
        let keys = Keys {
            guest_audio: key("EXPORTER-amsel guest audio"),
            guest_video: key("EXPORTER-amsel guest video"),
            host_audio: key("EXPORTER-amsel host audio"),
            host_video: key("EXPORTER-amsel host video"),
            guest_report: key("EXPORTER-amsel guest report"),
            guest_state: key("EXPORTER-amsel guest state"),
            host_state: key("EXPORTER-amsel host state"),
            host_report: key("EXPORTER-amsel host report"),
            contact: Contact::new(&exporter),
            code: code(&exporter, &hello.nonce, nonce),
            name: super::name(&s.export(&exporter, "EXPORTER-amsel report", b"")),
        };
        Ok((keys, done))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::kem::{Ciphertext, DecapsulationKey};

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
        digits.chunks(2).map(|d| u8::from_str_radix(std::str::from_utf8(d).unwrap(), 16).unwrap()).collect()
    }

    const PSK: [u8; 32] = [5; 32];
    const PRINTS: [&[u8]; 2] = [&[0x11; 32], &[0x22; 32]];

    /// The resumed handshake of RFC 8448, section 4: a pre-shared key and X25519, with SHA-256.
    #[test]
    fn the_schedule_fits_rfc_8448() {
        let s = Schedule { hmac: hmac::HMAC_SHA256, hkdf: hkdf::HKDF_SHA256, hashing: &digest::SHA256 };
        let psk = hex("4ecd0eb6ec3b4d87f5d6028f922ca4c5851a277fd41311c9e62d2c9492e1c4f3");
        let shared = hex("f44194756ff9ec9d25180635d66ea6824c6ab3bf179977be37f723570e7ccb2e");
        let (handshake, master) = s.secrets(&psk, &shared);
        assert_eq!(handshake, hex("005cb112fd8eb4ccc623bb88a07c64b3ede1605363fc7d0df8c7ce4ff0fb4ae6"));
        assert_eq!(master, hex("e2d32d4ed66dd37897a0e80c84107503ce58bf8aad4cb55a5002d77ecb890ece"));
        let transcript = hex("f736cb34fe25e701551bee6fd24c1cc7102a7daf9405cb15d97aafe16f757d03");
        let traffic = s.expand(&handshake, "s hs traffic", &transcript, 32);
        assert_eq!(traffic, hex("fe927ae271312e8bf0275b581c54eef020450dc4ecffaa05a1a35d27518e7803"));
        let finished = s.expand(&traffic, "finished", b"", 32);
        assert_eq!(finished, hex("4bb74cae7a5dc8914604c0bfbe2f0c062396883922bec8a15e2a9b532a5d392c"));
    }

    fn vectors() -> serde_json::Value {
        serde_json::from_str(include_str!("../../tests/vectors/ml-kem-768.json")).unwrap()
    }

    fn text(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// One whole agreement. The page has to get the same from the same file (tests/test_page.py).
    /// After a wanted change of the format, copy the new values from the message of this test.
    #[test]
    fn the_agreement_fits_the_vector_shared_with_the_page() {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/vectors/agreement.json")).unwrap();
        let given = |name: &str| hex(file["given"][name].as_str().unwrap());
        let nonce = |name: &str| <[u8; NONCE]>::try_from(given(name)).unwrap();
        let private = |name: &str| PrivateKey::from_private_key(&X25519, &given(name)).unwrap();
        let (psk, host, guest) = (given("psk"), given("host_print"), given("guest_print"));
        let prints = [&host[..], &guest];

        // The ML-KEM key of the guest is the first one of NIST.
        let theirs = &vectors()["generate"][0];
        let kem = DecapsulationKey::new(&ML_KEM_768, &hex(theirs["dk"].as_str().unwrap())).unwrap();
        let public = hex(theirs["ek"].as_str().unwrap());
        let hello = guest::with(kem, &public, private("guest_x25519"), nonce("guest_nonce")).unwrap();
        let fresh = Fresh {
            x25519: private("host_x25519"),
            nonce: nonce("host_nonce"),
            ciphertext: given("ciphertext"),
            kem_shared: given("kem_shared"),
        };
        let (exchange, answer) = Exchange::answer_with(&psk, prints, &hello.message, fresh).unwrap();
        let (_, done) = guest::finish(&psk, prints, &hello, &answer).unwrap();
        let keys = exchange.confirm(&done).unwrap();
        let mut sound = crate::sframe::Sealer::new(&keys.guest_audio, crate::sframe::GUEST_AUDIO);
        let mut video = crate::sframe::Sealer::new(&keys.host_video, crate::sframe::HOST_VIDEO);
        let mut part = crate::sframe::Sealer::new(&keys.guest_report, crate::sframe::GUEST_REPORT);
        let found = serde_json::json!({
            "hello_sha384": text(&SCHEDULE.hash(&hello.message)),
            "answer_sha384": text(&SCHEDULE.hash(&answer)),
            "answer_finished": text(&answer[answer.len() - HASH..]),
            "done": text(&done),
            "code": keys.code,
            "name": keys.name,
            "guest_audio": text(&keys.guest_audio),
            "guest_video": text(&keys.guest_video),
            "host_audio": text(&keys.host_audio),
            "host_video": text(&keys.host_video),
            "guest_report": text(&keys.guest_report),
            "guest_state": text(&keys.guest_state),
            "host_state": text(&keys.host_state),
            "host_report": text(&keys.host_report),
            "guest_contact": text(&keys.contact.guest),
            "host_contact": text(&keys.contact.host),
            "contact_root": text(&keys.contact.root),
            "sealed_card": text(&crate::pair::Talk::of_guest(&keys.contact).unwrap().seal(&given("sound")).unwrap()),
            "sealed_part": text(&part.part(&given("sound")).unwrap()),
            "sealed_sound": text(&sound.sound(&given("sound")).unwrap()),
            "sealed_picture": text(&video.picture(&given("picture")).unwrap()),
        });
        assert_eq!(found, file["expected"], "{found:#}");
    }

    /// Vectors of NIST for ML-KEM-768; the page runs the same ones in tests/test_page.py.
    #[test]
    fn ml_kem_fits_the_vectors_of_nist() {
        let all = vectors();
        let field = |v: &serde_json::Value, name: &str| hex(v[name].as_str().unwrap());
        for v in all["decapsulate"].as_array().unwrap() {
            let key = DecapsulationKey::new(&ML_KEM_768, &field(v, "dk")).unwrap();
            let secret = key.decapsulate(Ciphertext::from(&field(v, "c")[..])).unwrap();
            assert_eq!(secret.as_ref(), field(v, "k"), "{}", v["tcId"]);
        }
        for v in all["generate"].as_array().unwrap() {
            let (ciphertext, secret) =
                EncapsulationKey::new(&ML_KEM_768, &field(v, "ek")).unwrap().encapsulate().unwrap();
            let key = DecapsulationKey::new(&ML_KEM_768, &field(v, "dk")).unwrap();
            assert_eq!(key.decapsulate(ciphertext).unwrap().as_ref(), secret.as_ref(), "{}", v["tcId"]);
        }
        for v in all["check_key"].as_array().unwrap() {
            let key = EncapsulationKey::new(&ML_KEM_768, &field(v, "ek"));
            let usable = key.is_ok_and(|k| k.encapsulate().is_ok());
            assert_eq!(usable, v["testPassed"].as_bool().unwrap(), "{}", v["tcId"]);
        }
    }

    #[test]
    fn both_sides_get_the_same_keys() {
        let hello = guest::hello().unwrap();
        let (exchange, answer) = Exchange::answer(&PSK, PRINTS, &hello.message).unwrap();
        let (theirs, done) = guest::finish(&PSK, PRINTS, &hello, &answer).unwrap();
        let ours = exchange.confirm(&done).unwrap();
        assert_eq!(ours.code, theirs.code);
        assert_eq!(ours.name, theirs.name);
        let all = |k: &Keys| {
            let c = &k.contact;
            let media = [&k.guest_audio, &k.guest_video, &k.host_audio, &k.host_video];
            [
                &media[..],
                &[&k.guest_report, &k.host_report, &k.guest_state, &k.host_state, &c.guest, &c.host, &c.root],
            ]
            .concat()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
        };
        assert_eq!(all(&ours), all(&theirs));
        let different: std::collections::HashSet<_> = all(&ours).into_iter().collect();
        assert_eq!(different.len(), 11);
    }

    #[test]
    fn anything_else_fails() {
        let other: [&[u8]; 2] = [PRINTS[1], PRINTS[0]];
        // Another secret, or a certificate the other side does not see.
        for (psk, prints) in [([6; 32], PRINTS), (PSK, other), (PSK, [PRINTS[0], &[0x23; 32]])] {
            let hello = guest::hello().unwrap();
            let (exchange, answer) = Exchange::answer(&PSK, PRINTS, &hello.message).unwrap();
            assert!(guest::finish(&psk, prints, &hello, &answer).is_err());
            // What such a guest would have to send cannot be guessed either.
            assert!(exchange.confirm(&[&[3, VERSION][..], &[0; NONCE + HASH]].concat()).is_err());
        }
        for at in [0, 1, 2, 1185, 1186, 1217, 1218, GUEST_HELLO - 1] {
            let mut hello = guest::hello().unwrap();
            hello.message[at] ^= 1;
            let Ok((_, answer)) = Exchange::answer(&PSK, PRINTS, &hello.message) else { continue };
            hello.message[at] ^= 1;
            assert!(guest::finish(&PSK, PRINTS, &hello, &answer).is_err(), "hello, byte {at}");
        }
        for at in [0, 1, 2, 1089, 1090, 1121, 1122, 1153, 1154, 1201] {
            let hello = guest::hello().unwrap();
            let (_, mut answer) = Exchange::answer(&PSK, PRINTS, &hello.message).unwrap();
            answer[at] ^= 1;
            assert!(guest::finish(&PSK, PRINTS, &hello, &answer).is_err(), "answer, byte {at}");
        }
        for at in 0..GUEST_DONE {
            let hello = guest::hello().unwrap();
            let (exchange, answer) = Exchange::answer(&PSK, PRINTS, &hello.message).unwrap();
            let (_, mut done) = guest::finish(&PSK, PRINTS, &hello, &answer).unwrap();
            done[at] ^= 1;
            assert!(exchange.confirm(&done).is_err(), "last message, byte {at}");
        }
        assert!(Exchange::answer(&PSK, PRINTS, &[]).is_err());
        assert!(Exchange::answer(&PSK, PRINTS, &[1, VERSION]).is_err());
    }

    #[test]
    fn a_mirrored_message_fails() {
        let hello = guest::hello().unwrap();
        let (exchange, answer) = Exchange::answer(&PSK, PRINTS, &hello.message).unwrap();
        assert!(Exchange::answer(&PSK, PRINTS, &answer).is_err());
        assert!(guest::finish(&PSK, PRINTS, &hello, &hello.message).is_err());
        assert!(exchange.confirm(&answer).is_err());
    }

    /// Not a check: cargo test --release -p amsel-core -- --ignored --nocapture what_encryption
    /// `OPENSSL_ia32cap=~0x200000200000000:~0x0` takes AES-NI and PCLMUL away, for comparison.
    #[test]
    #[ignore = "measures, see docs/development/measurements.md"]
    fn what_encryption_costs() {
        let each = |rounds: u32, work: &mut dyn FnMut()| {
            let mut runs = [0.0f64; 5].map(|_| {
                let start = std::time::Instant::now();
                (0..rounds).for_each(|_| work());
                start.elapsed().as_secs_f64() * 1e6 / f64::from(rounds)
            });
            runs.sort_by(f64::total_cmp);
            runs
        };
        let tell = |what: &str, r: [f64; 5]| println!("{what}: {:.2} µs ({:.2} to {:.2})", r[2], r[0], r[4]);
        let mut picture = vec![0, 0, 0, 1, 0x65];
        picture.extend((0..6000u32).map(|n| (n * 151 % 251) as u8 | 1));
        let mut sealer = crate::sframe::Sealer::new(&[7; 32], crate::sframe::HOST_VIDEO);
        let mut opener = crate::sframe::Opener::new(&[7; 32], crate::sframe::HOST_VIDEO);
        let both = each(4000, &mut || {
            let sealed = sealer.picture(&picture).unwrap();
            assert_eq!(opener.picture(&sealed).unwrap().len(), picture.len());
        });
        tell("a picture of 6 KB, encrypted and decrypted", both);
        let key = DecapsulationKey::generate(&ML_KEM_768).unwrap();
        let public = key.encapsulation_key().unwrap();
        let kem = each(1000, &mut || {
            let (ciphertext, _) = public.encapsulate().unwrap();
            key.decapsulate(ciphertext).unwrap();
        });
        tell("ML-KEM-768, one key packed and unpacked", kem);
    }
}
