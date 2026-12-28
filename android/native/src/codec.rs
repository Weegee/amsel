// SPDX-License-Identifier: GPL-3.0-or-later
//! H.264 through MediaCodec: pictures go in and out through surfaces, never through memory of the
//! app.

use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use amsel_core::rate::KBIT_MIN;
use anyhow::{Context, Result, anyhow};
use ndk::media::media_codec::{DequeuedOutputBufferInfoResult, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk::native_window::NativeWindow;

const AVC: &str = "video/avc";
pub const FPS: i32 = 30;
/// Flags of a buffer of MediaCodec.
const KEY_FRAME: u32 = 1;
const CODEC_CONFIG: u32 = 2;
/// How often a thread which waits for a codec looks whether it is to stop.
const LOOK: Duration = Duration::from_millis(100);

pub fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A codec several threads use.
pub struct Codec(MediaCodec);

// SAFETY: the functions of AMediaCodec may be called from any thread, also at the same time, and
// each buffer is used by the thread which took it.
unsafe impl Send for Codec {}
unsafe impl Sync for Codec {}

impl Deref for Codec {
    type Target = MediaCodec;

    fn deref(&self) -> &MediaCodec {
        &self.0
    }
}

/// An encoded picture with its time in nanoseconds; true for a full one.
pub type Encoded = Arc<dyn Fn(Vec<u8>, u64, bool) + Send + Sync>;

/// An encoder for one picture size. Another size takes another encoder.
pub struct Encoder {
    codec: Arc<Codec>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Encoder {
    /// Starts it and gives the window it takes its pictures from.
    pub fn new(
        (width, height): (i32, i32),
        kbit: u32,
        out: Encoded,
        failed: impl Fn(anyhow::Error) + Send + 'static,
    ) -> Result<(Self, NativeWindow)> {
        // The profile every browser takes, first with its level; some encoders want no level.
        let (codec, window) = [Some((0x10000, 0x200)), Some((1, 0x200)), None]
            .into_iter()
            .find_map(|profile| Self::open((width, height), kbit, profile).ok())
            .context("no encoder for H.264")?;
        let codec = Arc::new(Codec(codec));
        let stop = Arc::new(AtomicBool::new(false));
        let (theirs, end) = (codec.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("encoded".into()).spawn(move || {
            if let Err(e) = collect(&theirs, &end, &out)
                && !end.load(Relaxed)
            {
                failed(e);
            }
        })?;
        Ok((Encoder { codec, stop, thread: Some(thread) }, window))
    }

    fn open(
        (width, height): (i32, i32),
        kbit: u32,
        profile: Option<(i32, i32)>,
    ) -> Result<(MediaCodec, NativeWindow)> {
        let codec = MediaCodec::from_encoder_type(AVC).context("no encoder")?;
        let mut format = MediaFormat::new();
        format.set_str("mime", AVC);
        for (key, value) in [
            ("width", width),
            ("height", height),
            // From a surface.
            ("color-format", 0x7F00_0789),
            ("bitrate", bits(kbit)),
            // A constant rate: the network has no room for more.
            ("bitrate-mode", 2),
            ("frame-rate", FPS),
            // A full picture only when somebody asks for one.
            ("i-frame-interval", -1),
            ("max-bframes", 0),
            ("latency", 1),
            ("priority", 0),
        ] {
            format.set_i32(key, value);
        }
        if let Some((profile, level)) = profile {
            format.set_i32("profile", profile);
            format.set_i32("level", level);
        }
        codec.configure(&format, None, MediaCodecDirection::Encoder)?;
        let window = codec.create_input_surface()?;
        codec.start()?;
        Ok((codec, window))
    }

    /// Makes the next picture a full one.
    pub fn keyframe(&self) {
        let mut ask = MediaFormat::new();
        ask.set_i32("request-sync", 0);
        let _ = self.codec.set_parameters(ask);
    }

    pub fn bitrate(&self, kbit: u32) {
        let mut ask = MediaFormat::new();
        ask.set_i32("video-bitrate", bits(kbit));
        let _ = self.codec.set_parameters(ask);
    }
}

fn bits(kbit: u32) -> i32 {
    (kbit.max(KBIT_MIN) * 1000) as i32
}

/// Hands out what the encoder makes. The parameters it tells once go in front of each full picture
/// which comes without them: the encoder of Android itself cannot do it, and refuses to be asked.
fn collect(codec: &Codec, stop: &AtomicBool, out: &Encoded) -> Result<()> {
    let mut parameters = Vec::new();
    while !stop.load(Relaxed) {
        let DequeuedOutputBufferInfoResult::Buffer(buffer) = codec.dequeue_output_buffer(LOOK)? else {
            continue;
        };
        let info = *buffer.info();
        let whole = buffer.buffer();
        let start = info.offset().max(0) as usize;
        let data = whole.get(start..start + info.size().max(0) as usize).unwrap_or_default();
        if info.flags() & CODEC_CONFIG != 0 {
            parameters = data.to_vec();
        } else if !data.is_empty() {
            let full = info.flags() & KEY_FRAME != 0;
            let bare = full && !has_parameters(data);
            let picture = if bare { [&parameters[..], data].concat() } else { data.to_vec() };
            out(picture, info.presentation_time_us().max(0) as u64 * 1000, full);
        }
        codec.release_output_buffer(buffer, false)?;
    }
    Ok(())
}

/// Whether the picture begins with a sequence parameter set, maybe after a delimiter.
fn has_parameters(data: &[u8]) -> bool {
    let mut units = data.windows(4).take(64).filter(|w| w.starts_with(&[0, 0, 1])).map(|w| w[3] & 31);
    units.find(|kind| *kind != 9) == Some(7)
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = self.codec.stop();
    }
}

/// The decoder every Android has, on the processor.
const SOFTWARE: &str = "c2.android.avc.decoder";

/// A started decoder which draws into `window`: the one the device prefers, or the one in software.
pub fn decoder(window: &NativeWindow, software: bool) -> Result<Codec> {
    let codec =
        if software { MediaCodec::from_codec_name(SOFTWARE) } else { MediaCodec::from_decoder_type(AVC) };
    let codec = codec.ok_or_else(|| anyhow!("no decoder for H.264"))?;
    let mut format = MediaFormat::new();
    format.set_str("mime", AVC);
    // The size comes with the pictures and may change; these only say how large it may get.
    for (key, value) in [
        ("width", 1280),
        ("height", 720),
        ("max-width", 1280),
        ("max-height", 1280),
        ("low-latency", 1),
        ("priority", 0),
    ] {
        format.set_i32(key, value);
    }
    codec.configure(&format, Some(window), MediaCodecDirection::Decoder)?;
    codec.start()?;
    Ok(Codec(codec))
}
