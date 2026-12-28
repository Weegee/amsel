// SPDX-License-Identifier: GPL-3.0-or-later
//! What both trial windows share: the call in its thread, and what it tells the window.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use anyhow::Result;
use gstreamer as gst;

use crate::call::{self, Command, Commands, Event, Front, Message};
use crate::media::{Outputs, Own, Source};
use crate::net::mailbox;
use crate::sound::Sound;
use crate::{Options, Printer, locale_dir, sandbox};

pub const APP: &str = "io.github.Weegee.Amsel";
/// The buttons stay this long after the last movement.
pub const HIDE_AFTER: Duration = Duration::from_secs(4);
/// The own picture with its border, in the corner at the bottom right.
pub const OWN: (i32, i32) = (324, 184);
pub const OWN_MARGIN: i32 = 20;

pub enum Notice {
    Accepted,
    FirstFrame,
    Own(Own),
    /// A small copy of the guest's picture, BGRA.
    Small(Vec<u8>, i32, i32),
    Finished(bool),
}

struct Relay<T>(Printer, T);

impl<T: Fn(Notice)> Front for Relay<T> {
    fn event(&mut self, event: Event<'_>) {
        match &event {
            Event::Accepted => (self.1)(Notice::Accepted),
            Event::FirstFrame { .. } => (self.1)(Notice::FirstFrame),
            _ => {}
        }
        self.0.event(event);
    }
}

/// The same limits as the program sets before its window.
pub fn restrict() -> &'static str {
    sandbox::files(&sandbox::Needs {
        cameras: Vec::<PathBuf>::new(),
        translations: locale_dir(),
        window: true,
    })
}

pub fn start_call(
    options: &Options,
    signal: Arc<AtomicUsize>,
    restricted: &'static str,
    sink: gst::Element,
    tell: impl Fn(Notice) + Clone + Send + Sync + 'static,
) -> Result<Commands> {
    let (post, inbox) = mailbox::<Message>()?;
    let settings = options.settings(Source::Test, true);
    let mut relay = Relay(options.printer(), tell.clone());
    let own = tell.clone();
    let sound = Arc::new(Sound::connect(|| {})?);
    let devices = call::Devices {
        outputs: Outputs { picture: Some(sink), sound: None },
        own: Some(Arc::new(move |picture| own(Notice::Own(picture)))),
        audio: Some(Box::new(sound)),
    };
    let commands = post.clone();
    std::thread::Builder::new().name("call".into()).spawn(move || {
        let result = call::run(&settings, devices, (post, inbox), &signal, restricted, &mut relay);
        match &result {
            Ok(outcome) => relay.0.ended(outcome),
            Err(e) => relay.0.failed(e),
        }
        tell(Notice::Finished(result.is_ok()));
    })?;
    Ok(commands)
}

pub fn send(commands: &Commands, command: Command) {
    commands.send(Message::Command(command));
}
