// SPDX-License-Identifier: GPL-3.0-or-later
//! The meeting place: how the caller learns from where its guest calls, without a server of its own.
//!
//! The link names the addresses of the caller. A usual router still keeps the guest out, since it
//! lets in only answers, and the caller does not know where to send first. So the guest leaves its
//! addresses at public Nostr relays, sealed with keys of the link (`Invite::meet`), under a name
//! which only this link leads to. The caller waits there, sends one byte to each address
//! (`near::OPENER`), and what the guest sends from then on is an answer. Nothing else goes over the
//! relays, and nothing at all once the guest is connected.
//!
//! What a relay sees is in docs/development/relays.md, with the source which allows this use for
//! each of them.
//!
//! A relay takes only signed events (NIP-01, BIP 340). The signature proves nothing here, the seal
//! does. So every event has a key of its own, thrown away at once, and the arithmetic below need not
//! hide how long it takes.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, ensure};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::encoding::{AsBigEndian, EcPrivateKeyBin};
use aws_lc_rs::rand;
use aws_lc_rs::signature::{ECDSA_P256K1_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair};
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD as URL};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde_json::{Value, json};

use crate::link::SAID;
use crate::net::{Inbox, Post, mailbox};

/// All are asked at once, so one which is away holds nothing up. Each needs a source which allows it
/// in docs/development/relays.md. The guest page has the same list, also in its content policy.
pub const RELAYS: &[&str] = &["offchain.pub", "relay.hivescope.xyz"];
pub const PORT: u16 = 443;
/// Relays hand on events of the kinds 20000 to 29999 and do not store them.
const KIND: u32 = 27843;

/// For the connection to a relay and for each of its answers while it is set up.
const PATIENCE: Duration = Duration::from_secs(5);
/// A quiet connection is asked for a sign of life after this time, and is dead after twice that.
const QUIET: Duration = Duration::from_secs(40);
/// A relay which is away or refuses is asked again after this time, then after twice as long.
const RETRY: Duration = Duration::from_secs(2);
const RETRY_MAX: Duration = Duration::from_secs(120);
/// The guest says where it is so often and for so long: the caller may just be connecting anew.
const REPEAT: Duration = Duration::from_secs(3);
const REPEATS: u32 = 8;
/// More than any answer to these questions.
const MESSAGE_MAX: usize = 64 * 1024;

pub type Said = [u8; SAID];

/// What the call wants from the meeting place.
pub enum Order {
    /// The caller waits under this name.
    Listen(String),
    /// The guest says something there, in place of what it has said before.
    Tell(String, Said),
}

/// The way of a call to the meeting place. It ends when this is dropped.
pub struct Line {
    order: Box<dyn FnMut(Order) + Send>,
    pub(crate) heard: Inbox<Said>,
}

impl Line {
    /// For a device on which something else speaks to the relays.
    pub fn new(order: Box<dyn FnMut(Order) + Send>, heard: Inbox<Said>) -> Line {
        Line { order, heard }
    }

    /// For a device on which the call itself may use TCP. Nothing is asked before the first order.
    pub fn threads() -> Result<Line> {
        let (post, heard) = mailbox()?;
        let mut group: Option<Group> = None;
        let order = move |order| {
            // What was said before is over.
            drop(group.take());
            let new = Group::default();
            match order {
                Order::Listen(topic) => new.listen(roots(), &topic, &post),
                Order::Tell(topic, said) => new.tell(roots(), &topic, said),
            }
            group.replace(new);
        };
        Ok(Line::new(Box::new(order), heard))
    }

    pub(crate) fn give(&mut self, order: Order) {
        (self.order)(order);
    }
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Line")
    }
}

/// What a guest has left as a text, and back.
pub fn write(said: &Said) -> String {
    URL.encode(said)
}

pub fn read(text: &str) -> Option<Said> {
    URL.decode(text).ok()?.try_into().ok()
}

/// Whom this device believes. On Android the folder of the system, since `load_native_certs` knows
/// only that of other systems.
pub fn roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    let found = if cfg!(target_os = "android") {
        let folders = ["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"];
        let folder = folders.iter().map(std::path::Path::new).find(|f| f.is_dir());
        rustls_native_certs::load_certs_from_paths(None, folder)
    } else {
        rustls_native_certs::load_native_certs()
    };
    roots.add_parsable_certificates(found.certs);
    roots
}

/// The connections of one order. They end when this is dropped.
#[derive(Default)]
pub struct Group(Arc<Open>);

#[derive(Default)]
struct Open {
    over: AtomicBool,
    streams: Mutex<Vec<TcpStream>>,
}

impl Drop for Group {
    fn drop(&mut self) {
        self.0.over.store(true, Relaxed);
        for stream in self.0.streams.lock().unwrap_or_else(PoisonError::into_inner).drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl Group {
    /// Hands on what guests leave under this name, from every relay.
    pub fn listen(&self, roots: RootCertStore, topic: &str, post: &Post<Said>) {
        let question = json!(["REQ", "amsel", { "kinds": [KIND], "#x": [topic] }]).to_string();
        self.each(roots, move |open, relay, config| {
            let post = post.clone();
            let question = question.clone();
            move || {
                let mut wait = RETRY;
                while !open.over.load(Relaxed) {
                    let begun = Instant::now();
                    let _ = connect(relay, &config, &open).and_then(|mut s| attend(&mut s, &question, &post));
                    // One which has held for a while was fine.
                    wait = if begun.elapsed() > RETRY_MAX { RETRY } else { wait };
                    pause(&open, wait);
                    wait = (wait * 2).min(RETRY_MAX);
                }
            }
        });
    }

    /// Leaves this under the name at every relay, some times.
    pub fn tell(&self, roots: RootCertStore, topic: &str, said: Said) {
        self.each(roots, move |open, relay, config| {
            let topic = topic.to_string();
            move || {
                let mut socket = None;
                for _ in 0..REPEATS {
                    if socket.is_none() {
                        socket = connect(relay, &config, &open).ok();
                    }
                    let sent = socket.as_mut().map(|s| {
                        s.text(&event(&topic, &said).map_err(io::Error::other)?)?;
                        // Its answers change nothing, but it wants them to be read.
                        s.drain(REPEAT)
                    });
                    match sent {
                        Some(Ok(())) => {}
                        _ => {
                            socket = None;
                            pause(&open, REPEAT);
                        }
                    }
                    if open.over.load(Relaxed) {
                        return;
                    }
                }
            }
        });
    }

    fn each<F: FnOnce() + Send + 'static>(
        &self,
        roots: RootCertStore,
        work: impl Fn(Arc<Open>, &'static str, Arc<ClientConfig>) -> F,
    ) {
        let Ok(config) = config(roots) else { return };
        for relay in RELAYS {
            std::thread::spawn(work(self.0.clone(), relay, config.clone()));
        }
    }
}

/// Sleeps, but not past the end.
fn pause(open: &Open, time: Duration) {
    let end = Instant::now() + time;
    while !open.over.load(Relaxed) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(500).min(time));
    }
}

fn config(roots: RootCertStore) -> Result<Arc<ClientConfig>, rustls::Error> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

type Secure = StreamOwned<ClientConnection, TcpStream>;

fn connect(relay: &'static str, config: &Arc<ClientConfig>, open: &Open) -> io::Result<Socket<Secure>> {
    let mut last = io::Error::from(ErrorKind::NotFound);
    for address in (relay, PORT).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(stream) => {
                stream.set_read_timeout(Some(PATIENCE))?;
                stream.set_write_timeout(Some(PATIENCE))?;
                open.streams.lock().unwrap_or_else(PoisonError::into_inner).push(stream.try_clone()?);
                // Over in the meantime: whoever ended it did not see this one.
                if open.over.load(Relaxed) {
                    return Err(ErrorKind::Interrupted.into());
                }
                let name = ServerName::try_from(relay).map_err(io::Error::other)?;
                let tls = ClientConnection::new(config.clone(), name).map_err(io::Error::other)?;
                return Socket::open(StreamOwned::new(tls, stream), relay);
            }
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Waits for guests until the connection ends.
fn attend(socket: &mut Socket<Secure>, question: &str, post: &Post<Said>) -> io::Result<()> {
    socket.text(question)?;
    socket.stream.sock.set_read_timeout(Some(QUIET))?;
    let mut quiet = false;
    loop {
        match socket.next()? {
            Some(message) => {
                quiet = false;
                if let Some(said) = said(&message)?
                    && !post.send(said)
                {
                    return Ok(());
                }
            }
            None if quiet => return Err(ErrorKind::TimedOut.into()),
            None => {
                quiet = true;
                socket.frame(PING, &[])?;
            }
        }
    }
}

/// What a guest has left, if this is an event. The relay may also end the question.
fn said(message: &str) -> io::Result<Option<Said>> {
    let told: Value = serde_json::from_str(message).unwrap_or_default();
    match told[0].as_str() {
        Some("EVENT") => Ok(told[2]["content"].as_str().and_then(read)),
        Some("CLOSED") => Err(ErrorKind::ConnectionRefused.into()),
        _ => Ok(None),
    }
}

/// A WebSocket (RFC 6455) as far as it is needed here.
struct Socket<S> {
    stream: S,
    /// Read, but not taken yet.
    buffer: Vec<u8>,
    /// The parts of a message which goes on.
    parts: Vec<u8>,
}

const TEXT: u8 = 1;
const CLOSE: u8 = 8;
const PING: u8 = 9;
const PONG: u8 = 10;

fn quiet(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut)
}

impl<S: Read + Write> Socket<S> {
    fn open(mut stream: S, host: &str) -> io::Result<Socket<S>> {
        let mut key = [0; 16];
        rand::fill(&mut key).map_err(io::Error::other)?;
        write!(
            stream,
            "GET / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Amsel\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: {}\r\n\r\n",
            STANDARD.encode(key)
        )?;
        stream.flush()?;
        let mut socket = Socket { stream, buffer: Vec::new(), parts: Vec::new() };
        let end = loop {
            if let Some(at) = socket.buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            socket.fill()?;
        };
        // TLS has shown who answers, so the proof in the answer adds nothing.
        let status = socket.buffer.split(|b| *b == b' ').nth(1);
        if status != Some(b"101") {
            return Err(ErrorKind::ConnectionRefused.into());
        }
        socket.buffer.drain(..end);
        Ok(socket)
    }

    /// Reads once.
    fn fill(&mut self) -> io::Result<()> {
        let mut some = [0; 4096];
        match self.stream.read(&mut some)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            _ if self.buffer.len() > MESSAGE_MAX => Err(ErrorKind::InvalidData.into()),
            n => {
                self.buffer.extend(&some[..n]);
                Ok(())
            }
        }
    }

    fn text(&mut self, text: &str) -> io::Result<()> {
        self.frame(TEXT, text.as_bytes())
    }

    fn frame(&mut self, kind: u8, data: &[u8]) -> io::Result<()> {
        let mut mask = [0; 4];
        rand::fill(&mut mask).map_err(io::Error::other)?;
        let mut out = vec![0x80 | kind];
        match data.len() {
            n if n < 126 => out.push(0x80 | n as u8),
            n => {
                out.push(0x80 | 126);
                out.extend(u16::try_from(n).map_err(io::Error::other)?.to_be_bytes());
            }
        }
        out.extend(mask);
        out.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        self.stream.write_all(&out)?;
        self.stream.flush()
    }

    /// The first whole frame in the buffer.
    fn cut(&mut self) -> io::Result<Option<(u8, Vec<u8>)>> {
        let b = &self.buffer;
        let (Some(&kind), Some(&length)) = (b.first(), b.get(1)) else { return Ok(None) };
        let (start, length) = match length {
            // Of a server nothing is masked, and nothing it has to say here is longer than 64 KiB.
            127.. => return Err(ErrorKind::InvalidData.into()),
            126 => match b.get(2..4) {
                Some(n) => (4, usize::from(u16::from_be_bytes([n[0], n[1]]))),
                None => return Ok(None),
            },
            n => (2, usize::from(n)),
        };
        let Some(data) = b.get(start..start + length) else { return Ok(None) };
        let data = data.to_vec();
        self.buffer.drain(..start + length);
        Ok(Some((kind, data)))
    }

    /// The next message, None if nothing came in the time a read may take, or only a sign of life.
    fn next(&mut self) -> io::Result<Option<String>> {
        loop {
            while let Some((kind, data)) = self.cut()? {
                match kind & 15 {
                    0 | TEXT => {
                        self.parts.extend(data);
                        if self.parts.len() > MESSAGE_MAX {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        if kind & 0x80 != 0 {
                            let whole = std::mem::take(&mut self.parts);
                            return String::from_utf8(whole).map(Some).map_err(io::Error::other);
                        }
                    }
                    PING => self.frame(PONG, &data[..data.len().min(125)])?,
                    PONG => return Ok(Some(String::new())),
                    CLOSE => return Err(ErrorKind::ConnectionAborted.into()),
                    _ => {}
                }
            }
            match self.fill() {
                Err(e) if quiet(&e) => return Ok(None),
                done => done?,
            }
        }
    }
}

impl Socket<Secure> {
    /// Reads and forgets for so long.
    fn drain(&mut self, time: Duration) -> io::Result<()> {
        let end = Instant::now() + time;
        while let Some(left) = end.checked_duration_since(Instant::now()).filter(|t| !t.is_zero()) {
            self.stream.sock.set_read_timeout(Some(left))?;
            self.next()?;
        }
        Ok(())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    digest(&SHA256, &parts.concat()).as_ref().try_into().expect("SHA-256 has 32 bytes")
}

/// The event as NIP-01 has it, signed with a key which exists only for it.
fn event(topic: &str, said: &Said) -> Result<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let (author, content, tags) = (Pair::new()?, write(said), json!([["x", topic]]));
    let key = hex(&author.public);
    let id = sha256(&[json!([0, key, now, KIND, tags, content]).to_string().as_bytes()]);
    let signature = sign(&author, &Pair::new()?, &id);
    let event = json!({ "id": hex(&id), "pubkey": key, "created_at": now, "kind": KIND, "tags": tags,
        "content": content, "sig": hex(&signature) });
    Ok(json!(["EVENT", event]).to_string())
}

/// A number and its point on secp256k1, of which BIP 340 uses the one of the two with an even y.
struct Pair {
    number: Number,
    public: [u8; 32],
}

impl Pair {
    fn new() -> Result<Pair> {
        let pair = EcdsaKeyPair::generate(&ECDSA_P256K1_SHA256_ASN1_SIGNING).context("key")?;
        let secret: EcPrivateKeyBin = pair.private_key().as_be_bytes().context("key")?;
        let point = pair.public_key().as_ref();
        ensure!(point.len() == 65 && secret.as_ref().len() == 32, "key");
        let number = Number::read(secret.as_ref().try_into()?);
        let number = if point[64] & 1 == 0 { number } else { number.minus() };
        Ok(Pair { number, public: point[1..33].try_into()? })
    }
}

/// BIP 340. `once` is its nonce, which must not be used again.
fn sign(author: &Pair, once: &Pair, message: &[u8; 32]) -> [u8; 64] {
    let tag = sha256(&[b"BIP0340/challenge"]);
    let challenge = Number::read(&sha256(&[&tag, &tag, &once.public, &author.public, message]));
    let proof = challenge.times(author.number).plus(once.number);
    let mut out = [0; 64];
    out[..32].copy_from_slice(&once.public);
    out[32..].copy_from_slice(&proof.bytes());
    out
}

/// A number below the order of secp256k1, its upper half first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Number(u128, u128);

const ORDER: Number =
    Number(0xffff_ffff_ffff_ffff_ffff_ffff_ffff_fffe, 0xbaae_dce6_af48_a03b_bfd2_5e8c_d036_4141);

impl Number {
    fn read(bytes: &[u8; 32]) -> Number {
        let half = |at: usize| u128::from_be_bytes(bytes[at..at + 16].try_into().expect("16 bytes"));
        let number = Number(half(0), half(16));
        if number >= ORDER { number.without(ORDER) } else { number }
    }

    fn bytes(self) -> [u8; 32] {
        let mut out = [0; 32];
        out[..16].copy_from_slice(&self.0.to_be_bytes());
        out[16..].copy_from_slice(&self.1.to_be_bytes());
        out
    }

    /// Modulo 2^256.
    fn without(self, other: Number) -> Number {
        let (low, borrow) = self.1.overflowing_sub(other.1);
        Number(self.0.wrapping_sub(other.0).wrapping_sub(borrow.into()), low)
    }

    fn minus(self) -> Number {
        if self == Number(0, 0) { self } else { ORDER.without(self) }
    }

    fn plus(self, other: Number) -> Number {
        let (low, carry) = self.1.overflowing_add(other.1);
        let (high, over) = self.0.overflowing_add(other.0);
        let (high, more) = high.overflowing_add(carry.into());
        let sum = Number(high, low);
        if over || more || sum >= ORDER { sum.without(ORDER) } else { sum }
    }

    fn times(self, other: Number) -> Number {
        let bits = [self.0, self.1].into_iter().flat_map(|half| (0..128).rev().map(move |i| half >> i & 1));
        bits.fold(Number(0, 0), |sum, bit| {
            let double = sum.plus(sum);
            if bit == 1 { double.plus(other) } else { double }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(text: &str) -> [u8; 32] {
        std::array::from_fn(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
    }

    /// The first test vector of BIP 340, with the nonce worked out as it says.
    #[test]
    fn a_signature_is_the_one_of_bip_340() {
        let tagged = |tag: &str, parts: &[&[u8]]| {
            let tag = sha256(&[tag.as_bytes()]);
            sha256(&[&[&tag[..], &tag].concat(), &parts.concat()])
        };
        let public = bytes("f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9");
        let author = Pair { number: Number(0, 3), public };
        let mask = tagged("BIP0340/aux", &[&[0; 32]]);
        let hidden: Vec<u8> = author.number.bytes().iter().zip(mask).map(|(a, b)| a ^ b).collect();
        let number = Number::read(&tagged("BIP0340/nonce", &[&hidden, &public, &[0; 32]]));
        let point = bytes("e907831f80848d1069a5371b402410364bdf1c5f8307b0084c55f1ce2dca8215");
        let proof = bytes("25f66a4a85ea8b71e482a74f382d2ce5ebeee8fdb2172f477df4900d310536c0");
        // Which of the two points it is, the vector does not say.
        let made =
            [number, number.minus()].map(|number| sign(&author, &Pair { number, public: point }, &[0; 32]));
        assert!(made.iter().any(|m| m[..32] == point && m[32..] == proof));
    }

    #[test]
    fn numbers_stay_below_the_order() {
        let last = ORDER.without(Number(0, 1));
        assert_eq!(last.plus(Number(0, 1)), Number(0, 0));
        assert_eq!(last.plus(last), ORDER.without(Number(0, 2)));
        // (-1) * (-1) and (-1) * 5.
        assert_eq!((last.times(last), last.times(Number(0, 5))), (Number(0, 1), ORDER.without(Number(0, 5))));
        assert_eq!((Number::read(&[0xff; 32]) < ORDER, Number(0, 0).minus()), (true, Number(0, 0)));
    }

    /// What a server says, and what it was told.
    struct Fake(io::Cursor<Vec<u8>>, Vec<u8>);

    impl Read for Fake {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            // In small pieces, as a network may.
            let most = buf.len().min(3);
            match self.0.read(&mut buf[..most])? {
                0 => Err(ErrorKind::WouldBlock.into()),
                n => Ok(n),
            }
        }
    }

    impl Write for Fake {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.1.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn served(answer: &[u8]) -> io::Result<Socket<Fake>> {
        Socket::open(Fake(io::Cursor::new(answer.to_vec()), Vec::new()), "relay.example.org")
    }

    #[test]
    fn a_message_arrives_whole() {
        let said = [7; SAID];
        let event = json!(["EVENT", "amsel", { "content": write(&said) }]).to_string();
        let (first, rest) = event.as_bytes().split_at(20);
        let mut answer = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n".to_vec();
        answer.extend([&[TEXT, 20][..], first, &[0x80 | PING, 2, 1, 2]].concat());
        answer.extend([&[0x80, rest.len() as u8][..], rest].concat());
        let mut socket = served(&answer).unwrap();
        let message = socket.next().unwrap().unwrap();
        assert_eq!(super::said(&message).unwrap(), Some(said));
        assert!(socket.next().unwrap().is_none(), "then nothing more comes");
        // The sign of life was answered, masked as a client has to.
        let told = &socket.stream.1[socket.stream.1.len() - 8..];
        assert_eq!(told[..2], [0x80 | PONG, 0x82]);
        assert_eq!([told[6] ^ told[2], told[7] ^ told[3]], [1, 2]);
    }

    #[test]
    fn a_relay_which_refuses_or_says_nonsense_is_left() {
        assert!(served(b"HTTP/1.1 403 Forbidden\r\n\r\n").is_err());
        assert!(served(b"HTTP/1.1 101 ok\r\n\r\n\x81\x7f").unwrap().next().is_err());
        assert!(said(r#"["CLOSED","amsel","auth-required: "]"#).is_err());
        for other in ["", "[]", r#"["EVENT","amsel",{"content":"AAAA"}]"#, r#"["NOTICE","x"]"#, "{"] {
            assert_eq!(said(other).unwrap(), None);
        }
    }

    #[test]
    fn an_event_shows_only_the_name_and_sealed_bytes() {
        let made: Value = serde_json::from_str(&event("0a1b", &[1; SAID]).unwrap()).unwrap();
        let again: Value = serde_json::from_str(&event("0a1b", &[1; SAID]).unwrap()).unwrap();
        let mut fields: Vec<_> = made[1].as_object().unwrap().keys().map(String::as_str).collect();
        fields.sort_unstable();
        assert_eq!(fields, ["content", "created_at", "id", "kind", "pubkey", "sig", "tags"]);
        assert_eq!(made[1]["tags"], json!([["x", "0a1b"]]));
        assert_ne!(made[1]["pubkey"], again[1]["pubkey"]);
    }
}
