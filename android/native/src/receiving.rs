// SPDX-License-Identifier: GPL-3.0-or-later
//! What arrives: pictures into the surface of the app, sound to the buffer of the core.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU16, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver as Inlet, RecvTimeoutError, Sender as Outlet, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use amsel_core::media::{Frame, Hear, Kind, Received, Receiving};
use anyhow::{Result, ensure};
use ndk::media::image_reader::{ImageFormat, ImageReader};
use ndk::media::media_codec::{DequeuedInputBufferResult, DequeuedOutputBufferInfoResult};
use ndk::native_window::NativeWindow;

use crate::codec::{self, Codec, held};
use crate::opus;

const LOOK: Duration = Duration::from_millis(100);
/// A decoder which takes nothing for so long is stuck.
const STUCK: Duration = Duration::from_secs(2);

/// Where the picture of the other side is shown. The app takes the surface away and gives another
/// one whenever it likes, for example when it goes to the background.
pub struct Screen {
    now: Mutex<(Option<NativeWindow>, Option<Arc<Codec>>)>,
    /// A decoder needs some surface; this one stands in and never gets a picture.
    nowhere: NativeWindow,
    _reader: Keep,
}

/// Only keeps the surface alive.
struct Keep(#[expect(dead_code)] ImageReader);

// SAFETY: nothing is ever called on it but its end.
unsafe impl Send for Keep {}
unsafe impl Sync for Keep {}

impl Screen {
    pub fn new() -> Result<Self> {
        let reader = ImageReader::new(16, 16, ImageFormat::PRIVATE, 1)?;
        let nowhere = reader.window()?;
        Ok(Screen { now: Mutex::default(), nowhere, _reader: Keep(reader) })
    }

    /// Shows the picture there from now on. When this returns, the old surface is free.
    pub fn show(&self, window: Option<NativeWindow>) {
        let mut now = held(&self.now);
        if let Some(codec) = &now.1 {
            let _ = codec.set_output_surface(window.as_ref().unwrap_or(&self.nowhere));
        }
        now.0 = window;
    }

    fn open(&self, software: bool) -> Result<Arc<Codec>> {
        let mut now = held(&self.now);
        let codec = Arc::new(codec::decoder(now.0.as_ref().unwrap_or(&self.nowhere), software)?);
        now.1 = Some(codec.clone());
        Ok(codec)
    }

    fn close(&self) {
        held(&self.now).1 = None;
    }

    /// Gives a decoded picture back, to the screen if there is one.
    fn release(&self, codec: &Codec, index: ndk::media::media_codec::OutputBuffer<'_>) -> Result<()> {
        // Held, so that the surface does not go away in between.
        let now = held(&self.now);
        Ok(codec.release_output_buffer(index, now.0.is_some())?)
    }
}

#[derive(Default)]
struct Counted {
    pictures: AtomicU64,
    width: AtomicI32,
    height: AtomicI32,
    samples: AtomicU64,
    peak: AtomicU16,
    stop: AtomicBool,
    failed: Mutex<Option<String>>,
}

impl Counted {
    fn failed(&self, error: &anyhow::Error) {
        if !self.stop.load(Relaxed) {
            held(&self.failed).get_or_insert_with(|| format!("{error:#}"));
        }
    }
}

/// Told the size of the pictures whenever it changes.
pub type Sized = Arc<dyn Fn(i32, i32) + Send + Sync>;

pub struct Receiver {
    screen: Arc<Screen>,
    sized: Sized,
    hear: Option<Hear>,
    sound: Mutex<opus::Decoder>,
    pictures: Option<Outlet<Frame>>,
    counted: Arc<Counted>,
    /// The decoder of the device has failed without a single picture.
    software: bool,
    /// Pictures before the decoder of now.
    before: u64,
    codec: Option<Arc<Codec>>,
    threads: Vec<JoinHandle<()>>,
}

/// What one of the two threads of the decoder does until it is told to stop.
type Work = Box<dyn FnOnce(&Codec, &Counted) -> Result<()> + Send>;

impl Receiver {
    pub fn new(screen: Arc<Screen>, hear: Option<Hear>, sized: Sized) -> Result<Self> {
        let mut receiver = Receiver {
            screen,
            sized,
            hear,
            sound: Mutex::new(opus::Decoder::new()?),
            pictures: None,
            counted: Arc::default(),
            software: false,
            before: 0,
            codec: None,
            threads: Vec::new(),
        };
        receiver.open()?;
        Ok(receiver)
    }

    fn open(&mut self) -> Result<()> {
        let codec = self.screen.open(self.software)?;
        let (outlet, inlet) = channel();
        let mut start = |name: &str, work: Work| {
            let (codec, counted) = (codec.clone(), self.counted.clone());
            let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
                if let Err(e) = work(&codec, &counted) {
                    counted.failed(&e);
                }
            });
            thread.map(|t| self.threads.push(t))
        };
        start("to-decoder", Box::new(move |codec, counted| feed(codec, counted, &inlet)))?;
        let (screen, sized) = (self.screen.clone(), self.sized.clone());
        start("decoded", Box::new(move |codec, counted| show(codec, counted, &screen, &sized)))?;
        self.pictures = Some(outlet);
        self.codec = Some(codec);
        Ok(())
    }

    fn close(&mut self) {
        self.counted.stop.store(true, Relaxed);
        self.pictures = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
        self.screen.close();
        if let Some(codec) = self.codec.take() {
            let _ = codec.stop();
        }
        self.counted.stop.store(false, Relaxed);
    }
}

/// Puts what arrived into the decoder.
fn feed(codec: &Codec, counted: &Counted, inlet: &Inlet<Frame>) -> Result<()> {
    loop {
        let frame = match inlet.recv_timeout(Duration::from_secs(1)) {
            Ok(frame) => frame,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let since = Instant::now();
        let mut buffer = loop {
            if counted.stop.load(Relaxed) {
                return Ok(());
            }
            ensure!(since.elapsed() < STUCK, "the decoder takes no more pictures");
            if let DequeuedInputBufferResult::Buffer(buffer) = codec.dequeue_input_buffer(LOOK)? {
                break buffer;
            }
        };
        let room = buffer.buffer_mut();
        ensure!(frame.data.len() <= room.len(), "a picture larger than the decoder takes");
        for (to, from) in room.iter_mut().zip(frame.data.iter()) {
            to.write(*from);
        }
        codec.queue_input_buffer(buffer, 0, frame.data.len(), frame.pts / 1000, 0)?;
    }
}

/// Brings what the decoder made to the screen.
fn show(codec: &Codec, counted: &Counted, screen: &Screen, sized: &Sized) -> Result<()> {
    while !counted.stop.load(Relaxed) {
        match codec.dequeue_output_buffer(LOOK)? {
            DequeuedOutputBufferInfoResult::Buffer(buffer) => {
                screen.release(codec, buffer)?;
                counted.pictures.fetch_add(1, Relaxed);
            }
            DequeuedOutputBufferInfoResult::OutputFormatChanged => {
                let format = codec.output_format();
                let side = |key: &str| format.i32(key).unwrap_or(0);
                // The part to show; without it the whole picture.
                let part = format.rect("crop").map(|(l, t, r, b)| (r - l + 1, b - t + 1));
                let (width, height) = part.unwrap_or_else(|| (side("width"), side("height")));
                counted.width.store(width, Relaxed);
                counted.height.store(height, Relaxed);
                sized(width, height);
            }
            _ => {}
        }
    }
    Ok(())
}

impl Receiving for Receiver {
    fn push(&self, kind: Kind, frame: Frame, contiguous: bool) {
        match kind {
            Kind::Video => {
                if let Some(pictures) = &self.pictures {
                    let _ = pictures.send(frame);
                }
            }
            Kind::Audio => held(&self.sound).decode(&frame.data, frame.pts, contiguous, |sound, at| {
                self.counted.samples.fetch_add(sound.len() as u64, Relaxed);
                let peak = sound.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
                self.counted.peak.fetch_max(peak, Relaxed);
                if let Some(hear) = &self.hear {
                    hear(sound, at);
                }
            }),
        }
    }

    fn received(&self) -> Received {
        Received {
            pictures: self.counted.pictures.load(Relaxed),
            width: self.counted.width.load(Relaxed),
            height: self.counted.height.load(Relaxed),
            samples: self.counted.samples.load(Relaxed),
            peak: self.counted.peak.load(Relaxed),
        }
    }

    fn restart(&mut self) -> Result<()> {
        self.close();
        held(&self.counted.failed).take();
        // One which has worked was upset by what arrived. One which never did will not begin to.
        let pictures = self.counted.pictures.load(Relaxed);
        self.software |= pictures == self.before;
        self.before = pictures;
        self.open()
    }

    fn picture_memory(&self) -> Option<&'static str> {
        Some("surface")
    }

    fn decoder(&self) -> &'static str {
        if self.software { "mediacodec-software" } else { "mediacodec" }
    }

    fn error(&self) -> Option<String> {
        held(&self.counted.failed).clone()
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.close();
    }
}
