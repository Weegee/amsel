// SPDX-License-Identifier: GPL-3.0-or-later
//! DTLS around what the program says to a TURN server (RFC 7350): without it the network between
//! reads the name of the user, the kind of every question and the addresses in it.
//!
//! It keeps out who listens, not who sits in between and answers as the server: dimpl hands over
//! the certificate of the server without the ones above it, so nobody can tell who issued it.
//! Picture, sound and keys do not depend on this, they are encrypted from end to end below it.
//! dimpl knows no RSA: a server with such a certificate refuses, see `Cover::receive`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use dimpl::{Config, Dtls, DtlsCertificate, Output};

/// The first question is repeated after this time, then after twice as long and so on.
const REPEAT: Duration = Duration::from_millis(250);
/// A server which stays silent for so long does not speak DTLS, and one which began to answer
/// has this time in all. The link waits for both, see `ways::PATIENCE`.
const SILENCE: Duration = Duration::from_secs(1);
const HANDSHAKE: Duration = Duration::from_millis(2500);
/// Room for a packet of the call with what TURN adds; the handshake stays below it as well.
const MTU: usize = 1400;

pub struct Cover {
    dtls: Dtls,
    began: Instant,
    /// Whether the server has said anything.
    heard: bool,
    open: bool,
    next: Instant,
    /// Packets which wait to be sent to the server.
    out: Vec<Vec<u8>>,
}

impl Cover {
    pub fn new(now: Instant) -> Result<Cover> {
        let config = Config::builder()
            .with_crypto_provider(dimpl::crypto::aws_lc_rs::default_provider())
            .srtp_profiles(&[])
            .flight_start_rto(REPEAT)
            .mtu(MTU)
            .build()
            .context("DTLS")?;
        // The library wants one; a TURN server does not ask for it.
        let own = str0m::crypto::from_feature_flags().dtls_provider.generate_certificate();
        let own = own.context("certificate")?;
        let own = DtlsCertificate { certificate: own.certificate, private_key: own.private_key };
        let mut dtls = Dtls::new_auto(Arc::new(config), own, now);
        dtls.set_active(true);
        let mut cover = Cover { dtls, began: now, heard: false, open: false, next: now, out: Vec::new() };
        cover.step(now)?;
        Ok(cover)
    }

    /// Whether questions can go through it.
    pub fn open(&self) -> bool {
        self.open
    }

    /// When `step` has something to do again: at once while packets wait.
    pub fn next(&self) -> Instant {
        if !self.out.is_empty() {
            self.began
        } else if self.open {
            self.next
        } else {
            self.next.min(self.end())
        }
    }

    fn end(&self) -> Instant {
        self.began + if self.heard { HANDSHAKE } else { SILENCE }
    }

    /// Repeats what got lost. An error means that this server has no cover to offer, or that an
    /// open one is gone.
    pub fn step(&mut self, now: Instant) -> Result<()> {
        if !self.open && now >= self.end() {
            bail!("no DTLS");
        }
        self.dtls.handle_timeout(now)?;
        self.poll().map(|_| ())
    }

    /// Unwraps a packet of the server. Errors are as in `step`.
    pub fn receive(&mut self, data: &[u8], now: Instant) -> Result<Vec<Vec<u8>>> {
        self.heard = true;
        self.dtls.handle_timeout(now)?;
        self.dtls.handle_packet(data)?;
        self.poll()
    }

    /// Wraps a message for the server; `packets` hands it out.
    pub fn send(&mut self, data: &[u8]) -> Result<()> {
        self.dtls.send_application_data(data)?;
        self.poll().map(|_| ())
    }

    pub fn packets(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.out)
    }

    /// Takes everything the library has to say, and returns the messages of the server.
    fn poll(&mut self) -> Result<Vec<Vec<u8>>> {
        let (mut told, mut buf) = (Vec::new(), vec![0; 2048]);
        loop {
            match self.dtls.poll_output(&mut buf) {
                Output::Packet(packet) => self.out.push(packet.to_vec()),
                Output::ApplicationData(data) => told.push(data.to_vec()),
                Output::Connected => self.open = true,
                Output::BufferTooSmall { needed } => buf.resize(needed, 0),
                Output::CloseNotify => bail!("closed"),
                Output::Timeout(at) => {
                    self.next = at;
                    return Ok(told);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The side of the server, for one client.
    pub struct Server(Dtls);

    impl Server {
        pub fn new() -> Server {
            let own = str0m::crypto::from_feature_flags().dtls_provider.generate_certificate().unwrap();
            let own = DtlsCertificate { certificate: own.certificate, private_key: own.private_key };
            let config = Config::builder()
                .with_crypto_provider(dimpl::crypto::aws_lc_rs::default_provider())
                .require_client_certificate(false)
                .srtp_profiles(&[])
                .mtu(MTU);
            Server(Dtls::new_auto(Arc::new(config.build().unwrap()), own, Instant::now()))
        }

        /// What the client says in this packet, and what goes back to it.
        pub fn receive(&mut self, data: &[u8]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
            self.0.handle_timeout(Instant::now()).unwrap();
            self.0.handle_packet(data).unwrap();
            self.poll()
        }

        pub fn send(&mut self, data: &[u8]) -> Vec<Vec<u8>> {
            self.0.send_application_data(data).unwrap();
            self.poll().1
        }

        fn poll(&mut self) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
            let (mut told, mut out, mut buf) = (Vec::new(), Vec::new(), [0; 2048]);
            loop {
                match self.0.poll_output(&mut buf) {
                    Output::Packet(packet) => out.push(packet.to_vec()),
                    Output::ApplicationData(data) => told.push(data.to_vec()),
                    Output::Timeout(_) => return (told, out),
                    _ => {}
                }
            }
        }
    }

    #[test]
    fn nothing_of_a_message_is_readable_outside() {
        let (now, mut server) = (Instant::now(), Server::new());
        let mut cover = Cover::new(now).unwrap();
        for _ in 0..6 {
            for packet in cover.packets() {
                assert!(packet.len() <= MTU);
                for answer in server.receive(&packet).1 {
                    cover.receive(&answer, now).unwrap();
                }
            }
        }
        assert!(cover.open());
        let message = [b"1700086400".as_slice(), &[7; 1240]].concat();
        cover.send(&message).unwrap();
        let sent = cover.packets();
        // One packet stays one packet, or a lost one would cost two.
        assert_eq!(sent.len(), 1);
        assert!(!sent[0].windows(10).any(|part| part == b"1700086400"));
        assert_eq!(server.receive(&sent[0]).0, std::slice::from_ref(&message));
        let back = server.send(&message);
        assert_eq!(cover.receive(&back[0], now).unwrap(), [message]);
    }

    #[test]
    fn a_silent_server_is_given_up_after_a_second() {
        let now = Instant::now();
        let mut cover = Cover::new(now).unwrap();
        assert_eq!(cover.next(), now);
        let first = cover.packets();
        assert!(cover.next() > now && cover.next() <= now + SILENCE);
        cover.step(now + REPEAT * 2).unwrap();
        assert_eq!((first.len(), cover.packets()), (1, first));
        assert!(cover.step(now + SILENCE).is_err());
    }
}
