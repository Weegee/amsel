// SPDX-License-Identifier: GPL-3.0-or-later
//! DTLS 1.3 with the hybrid key exchange X25519MLKEM768, and DTLS 1.2 for browsers without 1.3.
//!
//! str0m 0.26 brings dimpl 0.9, which has no ML-KEM. This hands str0m the newer dimpl 0.10 through
//! the interface str0m has for other libraries; there is no cryptography in here, only the
//! translation between two versions of the same types. It goes away as soon as str0m uses dimpl
//! 0.10 or newer itself, except for `watched`, which tells what was agreed on.

use std::cell::Cell;
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use dimpl::crypto::{ActiveKeyExchange, Buf, CryptoProvider as Library, SupportedKxGroup};
use dimpl::{Config, Dtls, NamedGroup, Output};
use str0m::crypto::dtls::{
    DtlsCert, DtlsImplError, DtlsInstance, DtlsOutput, DtlsProvider, DtlsVersion, KeyingMaterial,
    ProtocolVersion, SrtpProfile,
};
use str0m::crypto::{CryptoError, CryptoProvider};

/// What both sides agreed on for the packets, in the names of their registries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Transport {
    pub version: &'static str,
    /// The key exchange. Only "X25519MLKEM768" is safe against a quantum computer.
    pub group: &'static str,
    /// How the packets of picture and sound are encrypted below the encryption from end to end.
    pub cipher: &'static str,
}

thread_local! {
    /// The key exchange which has just been completed on this thread.
    static GROUP: Cell<Option<NamedGroup>> = const { Cell::new(None) };
    /// The handshake which has just been completed on this thread.
    static AGREED: Cell<Option<Transport>> = const { Cell::new(None) };
}

/// Runs a step of a session and tells what its handshake agreed on, if it was completed in this
/// step. str0m tells the version alone, and the sessions of one thread take turns.
pub fn watched<T>(step: impl FnOnce() -> T) -> (T, Option<Transport>) {
    AGREED.take();
    let result = step();
    (result, AGREED.take())
}

/// The ciphers for the packets, best first, for both versions of the library and with their name.
/// Safari before 17.4 has only the last one.
const CIPHERS: [(dimpl::SrtpProfile, SrtpProfile, &str); 3] = [
    (dimpl::SrtpProfile::AEAD_AES_256_GCM, SrtpProfile::AEAD_AES_256_GCM, "SRTP_AEAD_AES_256_GCM"),
    (dimpl::SrtpProfile::AEAD_AES_128_GCM, SrtpProfile::AEAD_AES_128_GCM, "SRTP_AEAD_AES_128_GCM"),
    (dimpl::SrtpProfile::AES128_CM_SHA1_80, SrtpProfile::AES128_CM_SHA1_80, "SRTP_AES128_CM_SHA1_80"),
];

/// str0m's own provider with the newer DTLS.
pub fn provider() -> CryptoProvider {
    let mut provider = str0m::crypto::from_feature_flags();
    provider.dtls_provider = &Newer;
    provider
}

/// The cryptography of aws-lc-rs, with key exchanges which note their use.
static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    let mut library = dimpl::crypto::aws_lc_rs::default_provider();
    let noted = library.kx_groups.iter().map(|group| &*Box::leak(Box::new(Noted(*group))) as _);
    library.kx_groups = Vec::leak(noted.collect());
    library
});

#[derive(Debug)]
struct Noted(&'static dyn SupportedKxGroup);

impl SupportedKxGroup for Noted {
    fn name(&self) -> NamedGroup {
        self.0.name()
    }

    fn start_exchange(&self, buf: Buf) -> Result<Box<dyn ActiveKeyExchange>, dimpl::CryptoError> {
        Ok(Box::new(NotedExchange(self.0.start_exchange(buf)?)))
    }

    /// The hybrid exchange on the side which is called.
    fn complete_exchange(
        &self,
        theirs: &[u8],
        ours: &mut Buf,
        secret: &mut Buf,
    ) -> Result<(), dimpl::CryptoError> {
        self.0.complete_exchange(theirs, ours, secret)?;
        GROUP.set(Some(self.name()));
        Ok(())
    }
}

#[derive(Debug)]
struct NotedExchange(Box<dyn ActiveKeyExchange>);

impl ActiveKeyExchange for NotedExchange {
    fn pub_key(&self) -> &[u8] {
        self.0.pub_key()
    }

    fn complete(self: Box<Self>, theirs: &[u8], secret: &mut Buf) -> Result<(), dimpl::CryptoError> {
        let group = self.0.group();
        self.0.complete(theirs, secret)?;
        GROUP.set(Some(group));
        Ok(())
    }

    fn group(&self) -> NamedGroup {
        self.0.group()
    }
}

#[derive(Debug)]
struct Newer;

impl DtlsProvider for Newer {
    fn generate_certificate(&self) -> Option<DtlsCert> {
        str0m::crypto::from_feature_flags().dtls_provider.generate_certificate()
    }

    fn new_dtls(
        &self,
        certificate: &DtlsCert,
        now: Instant,
        version: DtlsVersion,
        mtu: Option<usize>,
    ) -> Result<Box<dyn DtlsInstance>, CryptoError> {
        // The first STUN packet has already shown that the guest is where it says, as in str0m.
        let mut config = Config::builder()
            .with_crypto_provider(LIBRARY.clone())
            .srtp_profiles(&CIPHERS.map(|(newer, ..)| newer))
            .use_server_cookie(false);
        if let Some(mtu) = mtu {
            config = config.mtu(mtu);
        }
        let config = Arc::new(config.build().map_err(|e| CryptoError::Other(e.to_string()))?);
        let certificate = dimpl::DtlsCertificate {
            certificate: certificate.certificate.clone(),
            private_key: certificate.private_key.clone(),
        };
        let dtls = match version {
            DtlsVersion::Dtls12 => Dtls::new_12(config, certificate, now),
            DtlsVersion::Dtls13 => Dtls::new_13(config, certificate, now),
            DtlsVersion::Auto => Dtls::new_auto(config, certificate, now),
            other => return Err(CryptoError::Other(format!("unknown version {other}"))),
        };
        Ok(Box::new(Instance { dtls, group: None }))
    }
}

struct Instance {
    dtls: Dtls,
    group: Option<NamedGroup>,
}

impl fmt::Debug for Instance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Instance").finish_non_exhaustive()
    }
}

impl Instance {
    /// Every step that can complete a key exchange goes through here.
    fn step<T>(
        &mut self,
        step: impl FnOnce(&mut Dtls) -> Result<T, dimpl::Error>,
    ) -> Result<T, DtlsImplError> {
        GROUP.take();
        let result = step(&mut self.dtls);
        self.group = GROUP.take().or(self.group);
        result.map_err(older)
    }

    fn transport(&self, cipher: &'static str) -> Transport {
        Transport {
            version: match self.dtls.protocol_version() {
                Some(dimpl::ProtocolVersion::DTLS1_3) => "DTLS 1.3",
                Some(dimpl::ProtocolVersion::DTLS1_2) => "DTLS 1.2",
                _ => "unknown",
            },
            group: match self.group {
                Some(NamedGroup::X25519MLKEM768) => "X25519MLKEM768",
                Some(NamedGroup::X25519) => "X25519",
                Some(NamedGroup::Secp256r1) => "secp256r1",
                Some(NamedGroup::Secp384r1) => "secp384r1",
                _ => "unknown",
            },
            cipher,
        }
    }
}

/// str0m only turns the error into text and ends the session, whatever the kind.
fn older(error: dimpl::Error) -> DtlsImplError {
    match error {
        dimpl::Error::ConnectionClosed => DtlsImplError::ConnectionClosed,
        dimpl::Error::TransmitQueueFull => DtlsImplError::TransmitQueueFull,
        dimpl::Error::RenegotiationAttempt => DtlsImplError::RenegotiationAttempt,
        _ => DtlsImplError::IncompleteServerHello,
    }
}

impl DtlsInstance for Instance {
    fn set_active(&mut self, active: bool) {
        self.dtls.set_active(active);
    }

    fn handle_packet(&mut self, packet: &[u8]) -> Result<(), DtlsImplError> {
        self.step(|dtls| dtls.handle_packet(packet))
    }

    fn poll_output<'a>(&mut self, buf: &'a mut [u8]) -> DtlsOutput<'a> {
        match self.dtls.poll_output(buf) {
            Output::Packet(packet) => DtlsOutput::Packet(packet),
            Output::BufferTooSmall { needed } => DtlsOutput::BufferTooSmall { needed },
            Output::Timeout(at) => DtlsOutput::Timeout(at),
            Output::Connected => DtlsOutput::Connected,
            Output::PeerCert(certificate) => DtlsOutput::PeerCert(certificate),
            Output::KeyingMaterial(keys, profile) => {
                let offered = CIPHERS.into_iter().find(|(newer, ..)| *newer == profile);
                let (_, profile, name) = offered.expect("only these are offered");
                AGREED.set(Some(self.transport(name)));
                DtlsOutput::KeyingMaterial(KeyingMaterial::new(&keys), profile)
            }
            Output::ApplicationData(data) => DtlsOutput::ApplicationData(data),
            Output::CloseNotify => DtlsOutput::CloseNotify,
            // The library may learn to say more; what it is, no version of str0m would know.
            _ => DtlsOutput::Timeout(Instant::now()),
        }
    }

    fn handle_timeout(&mut self, now: Instant) -> Result<(), DtlsImplError> {
        self.step(|dtls| dtls.handle_timeout(now))
    }

    fn send_application_data(&mut self, data: &[u8]) -> Result<usize, DtlsImplError> {
        self.dtls.send_application_data(data).map_err(older)
    }

    fn is_active(&self) -> bool {
        self.dtls.is_active()
    }

    fn protocol_version(&self) -> Option<ProtocolVersion> {
        match self.dtls.protocol_version()? {
            dimpl::ProtocolVersion::DTLS1_3 => Some(ProtocolVersion::DTLS1_3),
            dimpl::ProtocolVersion::DTLS1_2 => Some(ProtocolVersion::DTLS1_2),
            _ => None,
        }
    }

    fn is_closing(&self) -> bool {
        self.dtls.is_closing()
    }

    fn is_closed(&self) -> bool {
        self.dtls.is_closed()
    }

    fn close(&mut self) -> Result<(), DtlsImplError> {
        self.dtls.close().map_err(older)
    }
}
