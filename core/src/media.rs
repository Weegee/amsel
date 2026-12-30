// SPDX-License-Identifier: GPL-3.0-or-later
//! What a platform has to bring: camera and encoder, decoder and screen, microphone and speaker.
//! The core never sees a raw picture; it only passes on what an encoder made.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

/// One encoded picture (H.264 access unit, Annex B) or one Opus packet.
#[derive(Clone)]
pub struct Frame {
    pub data: Arc<[u8]>,
    /// Nanoseconds since the start of the stream.
    pub pts: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Audio,
    Video,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    /// A moving test picture.
    Test,
    Camera(String),
    /// The camera is off: a black picture, seldom.
    Black,
}

/// Where the sound to send comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Voice {
    /// A test tone, ticking.
    Tone,
    /// Pushed in through `Sending::microphone`.
    Fed,
}

/// The camera could not be opened.
#[derive(Debug)]
pub struct NoCamera;

impl std::fmt::Display for NoCamera {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the camera cannot be opened")
    }
}

impl std::error::Error for NoCamera {}

/// What has arrived and was decoded so far.
pub struct Received {
    pub pictures: u64,
    pub width: i32,
    pub height: i32,
    /// Audio samples per channel.
    pub samples: u64,
    /// Loudest sample, 0 to 32768.
    pub peak: u16,
}

/// Takes decoded sound, 48 kHz mono, and the time of its first sample in the guest's stream.
pub type Hear = Arc<dyn Fn(&[i16], u64) + Send + Sync>;

/// Takes each encoded picture and packet of sound, from any thread.
pub type Deliver = Box<dyn Fn(Kind, Frame) + Send + Sync>;
/// Takes the sound of the microphone to its encoder: 48 kHz mono.
pub type Feed = Box<dyn Fn(&[i16]) + Send>;
/// Takes the sound of the microphone, fills the sound of the speaker: 48 kHz mono.
pub type Record = Box<dyn FnMut(&[i16]) + Send>;
pub type Play = Box<dyn FnMut(&mut [i16]) + Send>;

/// Everything the call needs from the device it runs on.
pub trait Platform {
    type Sender: Sending;
    type Receiver: Receiving;

    /// The decoders. Without `hear` the sound is only counted.
    fn receiver(&mut self, hear: Option<Hear>) -> Result<Self::Receiver>;
    /// Prepares camera and encoders for pictures up to `height`, but lets nothing out before
    /// `Sending::start`. A camera which cannot be opened is the error `NoCamera`.
    fn sender(
        &mut self,
        source: &Source,
        voice: Voice,
        height: i32,
        deliver: Deliver,
    ) -> Result<Self::Sender>;
    /// Microphone and speaker. None sends a test tone and plays nothing.
    fn audio(&self) -> Option<&dyn Audio>;
    /// Gives up every right a running call does not need. Called once, when all is open and
    /// before a guest can reach this device. Names what is restricted, for `Event::Link`.
    fn restrict(&mut self) -> &'static str;
}

/// Camera, microphone and their encoders. Bitrate and size follow `crate::rate`.
pub trait Sending {
    /// Where the sound of the microphone goes; None with the test tone.
    fn microphone(&self) -> Option<Feed>;
    /// Runs the camera for the own picture only; nothing is sent yet.
    fn preview(&mut self) -> Result<()>;
    /// Pictures and sound leave from now on.
    fn start(&mut self) -> Result<()>;
    /// Changes the source of the picture: another camera, or black with the camera off and closed.
    fn switch(&mut self, source: Source) -> Result<()>;
    /// Makes a full picture now.
    fn keyframe(&self);
    /// Answers a request for a full picture, at once or a little later.
    fn ask_keyframe(&mut self);
    /// Makes the full picture which is due, and says how long the next one still has to wait.
    /// Called often.
    fn answer_keyframes(&mut self) -> Option<Duration>;
    /// Fits bitrate and picture size to the network: `estimate` in kbit/s, when there is a new one,
    /// how long the oldest unsent packet has been waiting, and the share of the packets the guest
    /// lost last, 0 to 1. Called often.
    fn adapt(&mut self, estimate: Option<u32>, backlog: Duration, loss: Option<f32>);
    /// Height of the pictures now sent.
    fn height(&self) -> i32;
    /// Whether the network allows less than the chosen picture size at its full bitrate.
    fn narrowed(&self) -> bool;
    /// Pictures the source has delivered in `seconds` since the call began.
    fn delivered(&self, seconds: f64) -> u64;
    /// What the own picture shows, if it can be told and is not fine: "black" or "dark".
    fn sight(&self) -> Option<&'static str> {
        None
    }
    /// The name of the video encoder, for the report.
    fn encoder(&self) -> &'static str;
    fn error(&self) -> Option<anyhow::Error>;
}

/// The decoders and where their pictures and sound go.
pub trait Receiving {
    /// `contiguous` says that no packet of this kind is missing before this one.
    fn push(&self, kind: Kind, frame: Frame, contiguous: bool);
    fn received(&self) -> Received;
    /// Starts anew after an error; the counters carry on.
    fn restart(&mut self) -> Result<()>;
    /// The kind of memory the pictures reach the screen in: "dmabuf" means without a copy.
    fn picture_memory(&self) -> Option<&'static str>;
    /// The name of the video decoder, for the report.
    fn decoder(&self) -> &'static str;
    fn error(&self) -> Option<String>;
}

/// The microphone and speaker of this device.
pub trait Audio {
    fn start(&self, record: Record, play: Play, microphone: Option<String>, speaker: Option<String>);
    fn choose_microphone(&self, node: Option<String>);
    fn choose_speaker(&self, node: Option<String>);
    fn stop(&self);
    /// Whether the sound system went away for good, so that nothing can be opened any more.
    fn lost(&self) -> bool {
        false
    }
    /// Whether this chosen device is not there, so that another one is in use.
    fn gone(&self, _node: &str, _microphone: bool) -> bool {
        false
    }
}

/// The length of the sound in an Opus packet, from its first bytes (RFC 6716, section 3.1).
pub fn sound_nanoseconds(packet: &[u8]) -> u64 {
    let Some(&toc) = packet.first() else { return 0 };
    let config = usize::from(toc >> 3);
    let microseconds = match config {
        0..=11 => [10_000, 20_000, 40_000, 60_000][config % 4],
        12..=15 => [10_000, 20_000][config % 2],
        _ => [2_500, 5_000, 10_000, 20_000][config % 4],
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(packet.get(1).map_or(0, |b| b & 63)),
    };
    frames * microseconds * 1000
}
