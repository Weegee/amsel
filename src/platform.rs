// SPDX-License-Identifier: GPL-3.0-or-later
//! What the call gets from a computer with Linux, and what its errors are called here.

use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

use amsel_core::Trouble;
use amsel_core::call::{self, Commands, Front, Mail, Outcome, Settings};
use amsel_core::media::{Audio, Deliver, Hear, Platform, Source, Voice};
use anyhow::{Result, anyhow};
use gettextrs::gettext;

use crate::media::{MissingElement, Outputs, Receiver, Sender, ShowOwn};
use crate::{fill, sandbox, without_secret};

/// Without any of the parts, test signals are sent and what comes is only counted.
#[derive(Default)]
pub struct Desktop {
    pub software: bool,
    /// A sink element for pictures, for the window.
    pub picture: Option<gstreamer::Element>,
    pub own: Option<ShowOwn>,
    pub audio: Option<Arc<dyn Audio + Send + Sync>>,
    /// What `sandbox::files` has restricted before.
    pub restricted: &'static str,
}

impl Platform for Desktop {
    type Sender = Sender;
    type Receiver = Receiver;

    fn receiver(&mut self, hear: Option<Hear>) -> Result<Receiver> {
        Receiver::new(self.software, Outputs { picture: self.picture.take(), sound: hear })
    }

    fn sender(&mut self, source: &Source, voice: Voice, height: i32, deliver: Deliver) -> Result<Sender> {
        Sender::new(source, voice, height, self.software, self.own.clone(), deliver)
    }

    fn audio(&self) -> Option<&dyn Audio> {
        self.audio.as_deref().map(|audio| audio as &dyn Audio)
    }

    fn restrict(&mut self) -> &'static str {
        // Without the second part there is a way around the first one.
        if sandbox::calls().is_err() { "none" } else { self.restricted }
    }
}

/// Runs one call on this computer. Errors come back in the user's words.
pub fn run(
    settings: &Settings,
    mut desktop: Desktop,
    mail: (Commands, Mail),
    signal: &AtomicUsize,
    front: &mut dyn Front,
) -> Result<Outcome> {
    call::run(settings, &mut desktop, mail, signal, front).map_err(|error| in_words(in_log(error)))
}

/// Notes why a call failed, before the words for the user, which may name their camera.
pub fn in_log(error: anyhow::Error) -> anyhow::Error {
    let said = format!("{error:#}");
    tracing::error!(target: "amsel::call", error = said.as_str(), "call.failed");
    error
}

pub fn camera_failed(device: &str) -> String {
    format!(
        "{}\n{}",
        fill(gettext("The camera {} cannot be opened."), &[&without_secret(device)]),
        gettext("Check that no other program uses it, or name another one with --camera.")
    )
}

fn in_words(error: anyhow::Error) -> anyhow::Error {
    if let Some(MissingElement(name, package)) = error.downcast_ref() {
        return anyhow!(
            "{}\n{}",
            fill(gettext("GStreamer cannot find “{}”."), &[name]),
            fill(gettext("Check that the package {} is installed."), &[package])
        );
    }
    let Some(trouble) = error.downcast_ref::<Trouble>() else { return error };
    anyhow!(match trouble {
        Trouble::PortInUse => gettext(
            "Another program already uses this UDP port. Start Amsel with another --port, or without it.",
        ),
        Trouble::Port => format!("{}: {}", gettext("The UDP port cannot be opened"), error.root_cause()),
        Trouble::NoAddress =>
            gettext("This computer has no address a guest could reach. Name one with --address."),
        Trouble::Camera(device) => camera_failed(device),
        Trouble::Expired => format!(
            "{}\n{}",
            gettext("Nobody joined within 60 minutes, so the link has expired."),
            gettext(
                "Start the call again to get a new link. If your guest saw “No connection”, set up a server which helps: amsel relay window"
            )
        ),
        Trouble::LeftEarly => gettext("The guest left before the connection was complete."),
        // Only a guest meets these, and this program always is the one who made the link.
        Trouble::NoAnswer | Trouble::NoAnswerVpn | Trouble::Unconfirmed => return error,
        Trouble::Decoder(said) => format!(
            "{} {}\n{said}",
            gettext("The picture of the guest cannot be decoded."),
            gettext("Try again with --software.")
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn every_trouble_is_told_in_words() {
        for (error, part) in [
            (Trouble::PortInUse.into(), "--port"),
            (Trouble::NoAddress.into(), "--address"),
            (Trouble::Camera("/dev/video9".into()).into(), "/dev/video9"),
            (Trouble::Expired.into(), "60 minutes"),
            (Trouble::LeftEarly.into(), "guest left"),
            (Trouble::Decoder("bad data".into()).into(), "bad data"),
            (MissingElement("jpegdec", "gst-plugins-good").into(), "gst-plugins-good"),
        ] {
            let said = format!("{:#}", in_words(error));
            assert!(said.contains(part), "{said}");
        }
        let denied: Result<()> = Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        let said = format!("{:#}", in_words(denied.context(Trouble::Port).unwrap_err()));
        assert!(said.starts_with("The UDP port cannot be opened: permission denied"), "{said}");
        assert_eq!(in_words(anyhow!("something else")).to_string(), "something else");
    }

    #[test]
    fn a_camera_named_like_a_link_keeps_the_secret() {
        const LINK: &str = "https://example.org/#SECRETSECRET";
        let said = format!("{:#}", in_words(Trouble::Camera(LINK.into()).into()));
        assert!(!said.contains("SECRETSECRET") && !camera_failed(LINK).contains("SECRETSECRET"), "{said}");
    }
}
