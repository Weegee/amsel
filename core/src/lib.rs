// SPDX-License-Identifier: GPL-3.0-or-later
//! The core of Amsel, the same on every device: link, connection, encryption, playout, rate control
//! and the course of a call. It knows no camera, codec, window or language. What a device has to
//! bring is in `media::Platform`; what the person is told in words is up to the program, from
//! `call::Event` and `Trouble`.

pub mod call;
pub mod contact;
mod cover;
pub mod dtls;
mod keys;
pub mod link;
pub mod measure;
pub mod media;
pub mod meet;
mod near;
pub mod net;
pub mod pair;
mod place;
mod playout;
pub mod push;
pub mod rate;
pub mod records;
pub mod ring;
pub mod servers;
mod sframe;
pub mod speech;
pub mod trouble;
pub mod turn;
mod upnp;
pub mod ways;

pub use place::Place;

/// Why a call could not begin or go on, for the program to say in the user's words.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Another program has the UDP port.
    PortInUse,
    /// The UDP port cannot be opened; the cause is the next error in the chain.
    Port,
    /// This device has no address a guest could reach.
    NoAddress,
    /// This camera cannot be opened.
    Camera(String),
    /// Nobody joined in time.
    Expired,
    /// The guest left before the connection was complete.
    LeftEarly,
    /// As a guest: nobody answered at the addresses of the link.
    NoAnswer,
    /// The same, and a VPN on this device carries what goes to the internet.
    NoAnswerVpn,
    /// As a guest: the key agreement failed, so nothing was sent.
    Unconfirmed,
    /// The pictures of the guest cannot be decoded, with what the decoder said.
    Decoder(String),
}

/// Plain English for a log. It does not name the camera, whose text is the user's.
impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Trouble::PortInUse => "the UDP port is in use",
            Trouble::Port => "the UDP port cannot be opened",
            Trouble::NoAddress => "no address a guest could reach",
            Trouble::Camera(_) => "the camera cannot be opened",
            Trouble::Expired => "the link has expired",
            Trouble::LeftEarly => "the guest left before the connection was complete",
            Trouble::NoAnswer => "nobody answers at the addresses of the link",
            Trouble::NoAnswerVpn => "nobody answers at the addresses of the link, and a VPN is on",
            Trouble::Unconfirmed => "the encryption could not be confirmed",
            Trouble::Decoder(_) => "the pictures of the guest cannot be decoded",
        })
    }
}

impl std::error::Error for Trouble {}
