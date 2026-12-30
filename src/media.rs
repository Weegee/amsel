// SPDX-License-Identifier: GPL-3.0-or-later
//! GStreamer pipelines: capture and encode, receive and decode. VA-API where it exists, software
//! otherwise. The window gives the sinks and sources of the desktop.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use amsel_core::media::{
    Feed, Frame, Hear, Kind, NoCamera, Received, Receiving, Sending, Source, Voice, sound_nanoseconds,
};
use amsel_core::rate::{Keyframes, Rate, SPEECH_KBIT, SpeechRate};
use anyhow::{Context, Result, anyhow, bail};
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;

pub const FPS: u64 = 30;
/// Pictures per second of the black picture.
const BLACK_FPS: u64 = 5;

fn size(height: i32) -> (i32, i32) {
    (height * 16 / 9, height)
}

fn exists(name: &str) -> bool {
    gst::ElementFactory::find(name).is_some()
}

fn va_encoder() -> bool {
    exists("vapostproc") && exists("vah264enc")
}

/// Names the first missing GStreamer element and the Arch package it comes from.
pub fn missing() -> Option<(&'static str, &'static str)> {
    let mut needed = vec![
        ("opusenc", "gst-plugins-base"),
        ("opusdec", "gst-plugins-base"),
        ("h264parse", "gst-plugins-bad"),
    ];
    if !va_encoder() {
        needed.push(("x264enc", "gst-plugins-ugly"));
    }
    if !exists("vah264dec") {
        needed.push(("avdec_h264", "gst-libav"));
    }
    needed.into_iter().find(|(name, _)| !exists(name))
}

/// A part of GStreamer which is only needed for some cameras is not there: name and package.
#[derive(Debug)]
pub struct MissingElement(pub &'static str, pub &'static str);

impl std::fmt::Display for MissingElement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is missing", self.0)
    }
}

impl std::error::Error for MissingElement {}

/// Whether this is a camera which can deliver pictures.
pub fn is_camera(device: &str) -> bool {
    camera_caps(device).is_ok_and(|caps| !caps.is_empty())
}

/// What the camera can deliver, without taking a picture.
fn camera_caps(device: &str) -> Result<gst::Caps> {
    let source = gst::ElementFactory::make("v4l2src").property("device", device).build()?;
    let opened = source.set_state(gst::State::Ready).is_ok();
    let caps = opened.then(|| source.static_pad("src").map(|pad| pad.query_caps(None))).flatten();
    let _ = source.set_state(gst::State::Null);
    caps.ok_or_else(|| NoCamera.into())
}

/// The mode of one entry of the camera's caps which fits `filter` and comes nearest to `size` and
/// to FPS pictures per second: width, height and pictures per second.
fn mode(entry: &gst::Caps, filter: &str, (w, h): (i32, i32)) -> Option<(i32, i32, gst::Fraction)> {
    let filter: gst::Caps = filter.parse().ok()?;
    let mut both = entry.intersect(&filter);
    if both.is_empty() {
        return None;
    }
    let first = both.make_mut().structure_mut(0)?;
    first.fixate_field_nearest_int("width", w);
    first.fixate_field_nearest_int("height", h);
    first.fixate_field_nearest_fraction("framerate", gst::Fraction::new(FPS as i32, 1));
    Some((first.get("width").ok()?, first.get("height").ok()?, first.get("framerate").ok()?))
}

/// The way from the camera to the pictures the program takes, in size `w` x `h`: raw if the camera
/// is fast enough in that size or a larger one, else its JPEG pictures of that size or larger,
/// else the largest raw ones.
fn camera_front(caps: &gst::Caps, (w, h): (i32, i32)) -> String {
    // A camera which lowers its rate in dim light gives brighter pictures instead of noise. One
    // without this control only makes GStreamer warn.
    let source = "v4l2src name=send-src extra-controls=\"c,exposure_dynamic_framerate=1\"";
    let target = format!("video/x-raw,format=YUY2,width={w},height={h}");
    let entries: Vec<gst::Caps> = caps
        .iter()
        .map(|s| {
            let mut one = gst::Caps::new_empty();
            one.make_mut().append_structure(s.to_owned());
            one
        })
        .collect();
    let find = |filter: String, size| entries.iter().filter_map(move |e| mode(e, &filter, size));
    let area = |m: &(i32, i32, gst::Fraction)| i64::from(m.0) * i64::from(m.1);
    let fast = "framerate=[25/1,1000/1]";
    let large = format!("video/x-raw,width=[{w},32767],height=[{h},32767],{fast}");
    let jpeg = format!("image/jpeg,width=[{w},32767],height=[{h},32767],{fast}");
    let (kind, decode, found) = if let Some(m) = find(large, (w, h)).min_by_key(area) {
        ("video/x-raw", "", m)
    } else if let Some(m) = find(jpeg, (w, h)).min_by_key(area) {
        ("image/jpeg", "! jpegdec ", m)
    } else if let Some(m) = find(format!("video/x-raw,{fast}"), (i32::MAX, i32::MAX)).max_by_key(area) {
        ("video/x-raw", "", m)
    } else {
        return format!("{source} ! videoconvert ! videoscale ! {target},framerate={FPS}/1");
    };
    let (width, height, rate) = found;
    format!(
        "{source} ! {kind},width={width},height={height},framerate={}/{} {decode}! videoconvert ! videoscale \
         ! {target}",
        rate.numer(),
        rate.denom()
    )
}

/// The raw pictures the encoder takes.
fn raw(hardware: bool, (w, h): (i32, i32)) -> String {
    if hardware {
        format!("video/x-raw(memory:VAMemory),format=NV12,width={w},height={h}")
    } else {
        format!("video/x-raw,format=I420,width={w},height={h}")
    }
}

/// The video encoder up to its sink: constrained baseline without B-frames, keyframes on request.
fn encoder(hardware: bool, size: (i32, i32), kbit: u32) -> String {
    let caps = raw(hardware, size);
    let encode = if hardware {
        format!(
            "vapostproc name=send-convert \
             ! capsfilter name=send-size caps=\"{}\" \
             ! vah264enc name=send-enc rate-control=cbr bitrate={kbit} b-frames=0 ref-frames=1 key-int-max=1024",
            caps
        )
    } else {
        format!(
            "videoconvert name=send-convert ! videoscale \
             ! capsfilter name=send-size caps=\"{}\" \
             ! x264enc name=send-enc tune=zerolatency speed-preset=superfast bitrate={kbit} key-int-max=1024 \
             threads=2 sliced-threads=false",
            caps
        )
    };
    format!(
        "{encode} ! video/x-h264,profile=constrained-baseline,stream-format=byte-stream,alignment=au \
         ! appsink name=send-out sync=false max-buffers=8"
    )
}

fn parse(text: &str) -> Result<gst::Pipeline> {
    gst::parse::launch(text)?.downcast().map_err(|_| anyhow!("not a pipeline"))
}

fn element<T: IsA<gst::Element>>(pipeline: &gst::Pipeline, name: &str) -> Result<T> {
    pipeline.by_name(name).and_then(|e| e.downcast().ok()).ok_or_else(|| anyhow!("no {name}"))
}

/// The first error a pipeline reported, if any. One of the camera is `NoCamera`: a camera in use
/// often says so only when it is started.
fn bus_error(pipeline: &gst::Pipeline) -> Option<anyhow::Error> {
    let bus = pipeline.bus()?;
    let msg = bus.pop_filtered(&[gst::MessageType::Error])?;
    let camera = msg
        .src()
        .and_then(|o| o.downcast_ref::<gst::Element>())
        .and_then(|e| e.factory())
        .is_some_and(|f| f.name() == "v4l2src");
    match msg.view() {
        gst::MessageView::Error(_) if camera => Some(NoCamera.into()),
        gst::MessageView::Error(e) => Some(anyhow!(e.error().to_string())),
        _ => None,
    }
}

fn set_state(pipeline: &gst::Pipeline, state: gst::State) -> Result<()> {
    if let Err(e) = pipeline.set_state(state) {
        return Err(bus_error(pipeline).unwrap_or_else(|| e.into()));
    }
    Ok(())
}

fn start(pipeline: &gst::Pipeline) -> Result<()> {
    set_state(pipeline, gst::State::Playing)
}

/// Moving raw YUY2 frames, rendered once. Playing them back costs what a camera buffer costs:
/// one upload to the GPU, and no drawing.
fn test_clip((w, h): (i32, i32), frames: usize) -> Result<Vec<gst::Buffer>> {
    let pipeline = parse(&format!(
        "videotestsrc num-buffers={frames} pattern=zone-plate kx2=12 ky2=12 kt=2 \
         ! video/x-raw,format=YUY2,width={w},height={h},framerate={FPS}/1 \
         ! appsink name=out sync=false"
    ))?;
    let sink: gst_app::AppSink = element(&pipeline, "out")?;
    start(&pipeline)?;
    let mut clip = Vec::with_capacity(frames);
    while let Ok(sample) = sink.pull_sample() {
        clip.extend(sample.buffer_owned());
    }
    pipeline.set_state(gst::State::Null)?;
    if clip.is_empty() {
        bail!("no test picture");
    }
    Ok(clip)
}

/// The own picture, for the window: RGBA, mirrored as in a mirror.
pub struct Own {
    pub rgba: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// The camera has too little light to keep its rate by itself.
    pub dim: bool,
}

/// Below this many pictures per second the camera may no longer lower its rate.
const SLOWEST: f64 = 15.0;
/// How long one measurement of the rate lasts, and how many in a row decide.
const WINDOW: Duration = Duration::from_secs(2);
const IN_A_ROW: u8 = 2;
/// Without a brighter picture the camera is tried again after this time.
const TRY_AGAIN: Duration = Duration::from_secs(300);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Exposure {
    /// The camera lowers its rate in dim light.
    Free,
    /// Held at its full rate, because the light was too little.
    Held,
    /// Holding it changed nothing: it is slow for another reason.
    Useless,
}

/// Keeps the camera from becoming a slide show in dim light. It only counts; the caller sets the
/// control of the camera.
struct LowLight {
    exposure: Exposure,
    dim: bool,
    /// Measurements in a row which speak for a change.
    votes: u8,
    /// Measurements since the camera is held.
    held: u32,
    since: Instant,
    /// How bright the picture was right after the camera was held.
    dark: Option<u8>,
}

impl LowLight {
    fn new(now: Instant) -> Self {
        LowLight { exposure: Exposure::Free, dim: false, votes: 0, held: 0, since: now, dark: None }
    }

    /// Takes one measurement. Answers whether the camera may lower its rate, if that changes.
    fn measured(&mut self, now: Instant, rate: f64, brightness: Option<u8>) -> Option<bool> {
        match self.exposure {
            Exposure::Free => {
                self.votes = if rate < SLOWEST { self.votes + 1 } else { 0 };
                if rate >= SLOWEST {
                    self.dim = false;
                }
                if self.votes < IN_A_ROW {
                    return None;
                }
                *self = LowLight { exposure: Exposure::Held, dim: self.dim, ..LowLight::new(now) };
                Some(false)
            }
            Exposure::Held => {
                self.held += 1;
                // The first measurement still holds pictures of before.
                if self.held == 1 {
                    return None;
                }
                if !self.dim && self.held <= u32::from(IN_A_ROW) + 1 {
                    self.votes = if rate < SLOWEST { self.votes + 1 } else { 0 };
                    if self.votes >= IN_A_ROW {
                        self.exposure = Exposure::Useless;
                        return Some(true);
                    }
                    if self.held == u32::from(IN_A_ROW) + 1 {
                        self.votes = 0;
                        self.dim = true;
                        self.dark = brightness;
                    }
                    return None;
                }
                self.dim = true;
                self.dark = self.dark.or(brightness);
                let brighter = matches!((self.dark, brightness),
                    (Some(dark), Some(now)) if u32::from(now) >= u32::from(dark) * 7 / 5 + 8);
                self.votes = if brighter { self.votes + 1 } else { 0 };
                if self.votes < IN_A_ROW && now.duration_since(self.since) < TRY_AGAIN {
                    return None;
                }
                // The word stays until the camera has shown that it is fast again.
                *self = LowLight { dim: true, ..LowLight::new(now) };
                Some(true)
            }
            Exposure::Useless => None,
        }
    }
}

/// What the camera and the own picture tell each other about the light.
#[derive(Default)]
struct Light {
    dim: AtomicBool,
    /// Mean of the own picture, 0 to 255; above that not known.
    brightness: AtomicU32,
    /// What `sight` last said about the own picture.
    sight: AtomicU8,
}

/// Whether a picture is black (1), very dark (2) or neither (0), judged like the guest page does:
/// by 16 by 9 parts of it, each the mean of its light.
fn sight(rgba: &[u8], width: usize) -> u8 {
    let height = rgba.len() / 4 / width.max(1);
    let mut parts = [(0u64, 0u64); 16 * 9];
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let p = &rgba[(y * width + x) * 4..];
            let light = 21 * u64::from(p[0]) + 72 * u64::from(p[1]) + 7 * u64::from(p[2]);
            let part = &mut parts[y * 9 / height * 16 + x * 16 / width];
            *part = (part.0 + light, part.1 + 100);
        }
    }
    let light = parts.map(|(sum, count)| sum / count.max(1));
    let mean = light.iter().sum::<u64>() / light.len() as u64;
    match (light.iter().max(), mean) {
        (Some(&most), _) if most < 12 => 1,
        (_, mean) if mean < 30 => 2,
        _ => 0,
    }
}

/// The mean of the green values of an RGBA picture, from every 16th pixel.
fn brightness(rgba: &[u8]) -> u8 {
    let (sum, count) =
        rgba.chunks_exact(4).step_by(16).fold((0u64, 0u64), |(s, n), p| (s + u64::from(p[1]), n + 1));
    u8::try_from(sum / count.max(1)).unwrap_or(u8::MAX)
}

/// The control of the camera which lets it lower its rate.
fn exposure_control(free: bool) -> gst::Structure {
    gst::Structure::builder("c").field("exposure_dynamic_framerate", i32::from(free)).build()
}

/// Counts what the camera delivers and holds its rate when the light gets too little.
fn watch_light(source: &gst::Element, light: Arc<Light>) -> Result<()> {
    let pad = source.static_pad("src").context("pad")?;
    let camera = source.downgrade();
    let state = Mutex::new((LowLight::new(Instant::now()), Instant::now(), 0u32));
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
        let Ok(mut state) = state.lock() else { return gst::PadProbeReturn::Ok };
        let (watch, begin, pictures) = &mut *state;
        *pictures += 1;
        let now = Instant::now();
        let time = now.duration_since(*begin);
        if time >= WINDOW {
            let rate = f64::from(*pictures) / time.as_secs_f64();
            let seen = u8::try_from(light.brightness.load(Relaxed)).ok();
            if let Some(free) = watch.measured(now, rate, seen)
                && let Some(camera) = camera.upgrade()
            {
                camera.set_property("extra-controls", exposure_control(free));
            }
            light.dim.store(watch.dim, Relaxed);
            (*begin, *pictures) = (now, 0);
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

pub type ShowOwn = Arc<dyn Fn(Own) + Send + Sync>;
type Deliver = Arc<dyn Fn(Kind, Frame) + Send + Sync>;

const OWN_SIZE: (i32, i32) = (320, 180);

/// What both pipelines and the rebuilt ones share.
struct Shared {
    deliver: Deliver,
    /// Set once pictures and sound may leave.
    sending: Arc<AtomicBool>,
    /// Video bytes encoded so far.
    bytes: Arc<AtomicU64>,
    /// Set while the network is so far behind that further pictures would only wait.
    full: Arc<AtomicBool>,
    /// Set when the encoder puts out a full picture.
    keyframed: Arc<AtomicBool>,
    /// Pictures the source has delivered.
    taken: Arc<AtomicU64>,
    own: Option<ShowOwn>,
    /// The pipelines of both kinds count their time from here, which keeps them together.
    epoch: gst::ClockTime,
}

/// One video pipeline with the thread which feeds it the test picture.
struct Picture {
    pipeline: gst::Pipeline,
    /// The test picture, until `play` hands it to the feeder.
    clip: Vec<gst::Buffer>,
    stop: Arc<AtomicBool>,
    feeder: Option<std::thread::JoinHandle<()>>,
    /// Whether it delivers from a camera, so that `taken` counts.
    camera: bool,
    light: Arc<Light>,
}

/// Puts `pipeline` on the common clock.
fn on_one_clock(pipeline: &gst::Pipeline, epoch: gst::ClockTime) {
    pipeline.use_clock(Some(&gst::SystemClock::obtain()));
    pipeline.set_start_time(gst::ClockTime::NONE);
    pipeline.set_base_time(epoch);
}

impl Picture {
    fn new(source: &Source, height: i32, hardware: bool, kbit: u32, shared: &Shared) -> Result<Self> {
        let (w, h) = size(height);
        let front = match source {
            Source::Test => format!(
                "appsrc name=send-src is-live=true format=time do-timestamp=true max-buffers=2 leaky-type=downstream \
                 caps=video/x-raw,format=YUY2,width={w},height={h},framerate={FPS}/1"
            ),
            Source::Camera(device) => camera_front(&camera_caps(device)?, (w, h)),
            Source::Black => format!(
                "videotestsrc name=send-src is-live=true pattern=black \
                 ! video/x-raw,format=YUY2,width={w},height={h},framerate={BLACK_FPS}/1"
            ),
        };
        if front.contains("jpegdec") && !exists("jpegdec") {
            bail!(MissingElement("jpegdec", "gst-plugins-good"));
        }
        let light = Arc::new(Light::default());
        light.brightness.store(u32::MAX, Relaxed);
        let encode = encoder(hardware, (w, h), kbit);
        // The own picture is taken off before the encoder, small and at half the rate.
        let own = shared.own.as_ref().filter(|_| !matches!(source, Source::Black));
        let text = match own {
            Some(_) => {
                let (ow, oh) = OWN_SIZE;
                format!(
                    "{front} ! tee name=send-tee send-tee. ! queue max-size-buffers=2 ! {encode} \
                     send-tee. ! queue leaky=downstream max-size-buffers=1 ! videorate drop-only=true max-rate=15 \
                     ! videoscale ! videoflip method=horizontal-flip ! videoconvert \
                     ! video/x-raw,format=RGBA,width={ow},height={oh},pixel-aspect-ratio=1/1 \
                     ! appsink name=send-own sync=false max-buffers=1 drop=true async=false"
                )
            }
            None => format!("{front} ! {encode}"),
        };
        let pipeline = parse(&text)?;
        on_one_clock(&pipeline, shared.epoch);
        if let Source::Camera(device) = source {
            element::<gst::Element>(&pipeline, "send-src")?.set_property("device", device);
        }
        if let Some(show) = own {
            let show = show.clone();
            let light = light.clone();
            element::<gst_app::AppSink>(&pipeline, "send-own")?.set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |sink| {
                        let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                        let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                        let (width, height) = OWN_SIZE;
                        if map.len() == (width * height * 4) as usize {
                            light.brightness.store(u32::from(brightness(&map)), Relaxed);
                            light.sight.store(sight(&map, width as usize), Relaxed);
                            show(Own { rgba: map.to_vec(), width, height, dim: light.dim.load(Relaxed) });
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
        }
        let (count, deliver, sending) =
            (shared.bytes.clone(), shared.deliver.clone(), shared.sending.clone());
        on_frame(&element(&pipeline, "send-out")?, Kind::Video, move |kind, frame| {
            if sending.load(Relaxed) {
                count.fetch_add(frame.data.len() as u64, Relaxed);
                deliver(kind, frame);
            }
        });
        let made = shared.keyframed.clone();
        let pad = element::<gst::Element>(&pipeline, "send-enc")?.static_pad("src").context("pad")?;
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            if info.buffer().is_some_and(|b| !b.flags().contains(gst::BufferFlags::DELTA_UNIT)) {
                made.store(true, Relaxed);
            }
            gst::PadProbeReturn::Ok
        });
        let camera = matches!(source, Source::Camera(_));
        if camera {
            let counting = shared.taken.clone();
            let pad = element::<gst::Element>(&pipeline, "send-src")?.static_pad("src").context("pad")?;
            pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
                counting.fetch_add(1, Relaxed);
                gst::PadProbeReturn::Ok
            });
            watch_light(&element(&pipeline, "send-src")?, light.clone())?;
        }
        let hold = shared.full.clone();
        let pad = element::<gst::Element>(&pipeline, "send-enc")?.static_pad("sink").context("pad")?;
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            if hold.load(Relaxed) { gst::PadProbeReturn::Drop } else { gst::PadProbeReturn::Ok }
        });
        let clip = match source {
            Source::Test => test_clip((w, h), 2 * FPS as usize)?,
            _ => Vec::new(),
        };
        Ok(Picture { pipeline, clip, stop: Arc::new(AtomicBool::new(false)), feeder: None, camera, light })
    }

    fn play(&mut self) -> Result<()> {
        start(&self.pipeline)?;
        let clip = std::mem::take(&mut self.clip);
        if clip.is_empty() {
            return Ok(());
        }
        let src: gst_app::AppSrc = element(&self.pipeline, "send-src")?;
        let stop = self.stop.clone();
        self.feeder = Some(std::thread::Builder::new().name("send-feed".into()).spawn(move || {
            let begin = Instant::now();
            for (n, frame) in (0u64..).zip(clip.iter().cycle()) {
                std::thread::sleep(due(begin, n).saturating_duration_since(Instant::now()));
                let mut frame = frame.clone();
                frame.make_mut().set_pts(gst::ClockTime::NONE);
                if stop.load(Relaxed) || src.push_buffer(frame).is_err() {
                    break;
                }
            }
        })?);
        Ok(())
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(feeder) = self.feeder.take() {
            let _ = feeder.join();
        }
        // This releases the camera.
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// Takes the sound of the microphone into the encoder. Cheap to clone.
#[derive(Clone)]
pub struct Microphone {
    source: gst_app::AppSrc,
    epoch: gst::ClockTime,
    /// Time of the next sample, in nanoseconds since the epoch.
    next: Arc<Mutex<u64>>,
}

impl Microphone {
    /// 48 kHz mono.
    pub fn push(&self, sound: &[i16]) {
        let length = sound.len() as u64 * 1_000_000_000 / 48_000;
        let now = gst::SystemClock::obtain().time().saturating_sub(self.epoch).nseconds();
        let mut next = self.next.lock().unwrap_or_else(|e| e.into_inner());
        // Counted by samples, so that the sound is one piece; taken again after a gap or a drift.
        if next.abs_diff(now) > 100_000_000 {
            *next = now.saturating_sub(length);
        }
        let mut buffer =
            gst::Buffer::from_slice(sound.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>());
        if let Some(b) = buffer.get_mut() {
            b.set_pts(gst::ClockTime::from_nseconds(*next));
            b.set_duration(gst::ClockTime::from_nseconds(length));
        }
        *next += length;
        let _ = self.source.push_buffer(buffer);
    }
}

pub struct Sender {
    picture: Picture,
    audio: gst::Pipeline,
    shared: Shared,
    source: Source,
    height: i32,
    encoder: &'static str,
    rate: Rate,
    hardware: bool,
    keyframes: Keyframes,
    microphone: Option<Microphone>,
    speech: SpeechRate,
    started: bool,
}

impl Sender {
    /// Prepares everything, but sends nothing before `start`.
    pub fn new(
        source: &Source,
        voice: Voice,
        height: i32,
        software: bool,
        own: Option<ShowOwn>,
        deliver: impl Fn(Kind, Frame) + Send + Sync + 'static,
    ) -> Result<Self> {
        let hardware = !software && va_encoder();
        let rate = Rate::new(height);
        let shared = Shared {
            deliver: Arc::new(deliver),
            sending: Arc::default(),
            bytes: Arc::default(),
            full: Arc::default(),
            keyframed: Arc::default(),
            taken: Arc::default(),
            own,
            epoch: gst::SystemClock::obtain().time(),
        };
        let picture = Picture::new(source, height, hardware, rate.kbit(), &shared)?;
        let tail = "! queue name=send-audio ! appsink name=send-aout sync=false";
        let front = match voice {
            Voice::Tone => {
                "audiotestsrc name=send-tone is-live=true wave=ticks ! audio/x-raw,rate=48000,channels=1 \
                            ! opusenc name=send-opus bitrate=20000 audio-type=voice dtx=true"
                    .to_string()
            }
            Voice::Fed => {
                format!(
                    "appsrc name=send-mic is-live=true format=time max-buffers=20 leaky-type=downstream \
                           caps=audio/x-raw,format=S16LE,rate=48000,channels=1,layout=interleaved \
                           ! opusenc name=send-opus bitrate={} complexity=10 audio-type=voice \
                     inband-fec=true packet-loss-percentage=0 dtx=false",
                    SPEECH_KBIT * 1000
                )
            }
        };
        let audio = parse(&format!("{front} {tail}"))?;
        on_one_clock(&audio, shared.epoch);
        let (out, sending) = (shared.deliver.clone(), shared.sending.clone());
        on_frame(&element(&audio, "send-aout")?, Kind::Audio, move |kind, frame| {
            if sending.load(Relaxed) {
                out(kind, frame);
            }
        });
        let microphone = match voice {
            Voice::Fed => Some(Microphone {
                source: element(&audio, "send-mic")?,
                epoch: shared.epoch,
                next: Arc::default(),
            }),
            Voice::Tone => None,
        };
        let sender = Sender {
            picture,
            audio,
            shared,
            source: source.clone(),
            height,
            encoder: if hardware { "vah264enc" } else { "x264enc" },
            rate,
            hardware,
            keyframes: Keyframes::default(),
            microphone,
            speech: SpeechRate::default(),
            started: false,
        };
        set_state(&sender.picture.pipeline, gst::State::Paused)?;
        set_state(&sender.audio, gst::State::Paused)?;
        Ok(sender)
    }
}

impl Sending for Sender {
    fn microphone(&self) -> Option<Feed> {
        let microphone = self.microphone.clone()?;
        Some(Box::new(move |sound| microphone.push(sound)))
    }

    fn preview(&mut self) -> Result<()> {
        self.picture.play()
    }

    fn start(&mut self) -> Result<()> {
        self.shared.sending.store(true, Relaxed);
        self.started = true;
        self.picture.play()?;
        start(&self.audio)?;
        self.keyframe();
        Ok(())
    }

    fn switch(&mut self, source: Source) -> Result<()> {
        if source == self.source {
            return Ok(());
        }
        // The old camera is closed before the new one is opened.
        let running = self.started || self.picture.feeder.is_some() || self.picture.camera;
        let black = Picture::new(&Source::Black, self.height, self.hardware, self.rate.kbit(), &self.shared)?;
        drop(std::mem::replace(&mut self.picture, black));
        let picture = Picture::new(&source, self.height, self.hardware, self.rate.kbit(), &self.shared);
        let result = picture.and_then(|mut picture| {
            // The picture now sent may be smaller than the chosen one.
            set_size(&picture.pipeline, self.hardware, self.rate.height());
            if running {
                picture.play()?;
            }
            self.picture = picture;
            self.source = source;
            Ok(())
        });
        if result.is_err() {
            if running {
                self.picture.play()?;
            }
            self.source = Source::Black;
        }
        self.keyframe();
        result
    }

    fn keyframe(&self) {
        if let Some(enc) = self.picture.pipeline.by_name("send-enc") {
            enc.send_event(gst_video::UpstreamForceKeyUnitEvent::builder().all_headers(true).build());
        }
    }

    fn ask_keyframe(&mut self) {
        // Only a full picture made from now on answers this request.
        self.shared.keyframed.store(false, Relaxed);
        if self.keyframes.ask(Instant::now()) {
            self.keyframe();
        }
    }

    fn answer_keyframes(&mut self) -> Option<Duration> {
        if self.shared.keyframed.swap(false, Relaxed) {
            self.keyframes.delivered();
        }
        let now = Instant::now();
        if self.keyframes.due(now) {
            self.keyframe();
        }
        self.keyframes.wait(now)
    }

    fn adapt(&mut self, estimate: Option<u32>, backlog: Duration, loss: Option<f32>) {
        let full = backlog > Duration::from_millis(200);
        self.shared.full.store(full, Relaxed);
        if self.microphone.is_some()
            && let Some(speech) = self.speech.fit(estimate, loss, Instant::now())
            && let Some(enc) = self.audio.by_name("send-opus")
        {
            enc.set_property("bitrate", speech.kbit as i32 * 1000);
            enc.set_property("packet-loss-percentage", speech.loss as i32);
        }
        let before = self.rate.height();
        let bytes = self.shared.bytes.load(Relaxed);
        // The black picture tells nothing about what the encoder makes.
        let held = full || self.source == Source::Black;
        let Some((kbit, height)) = self.rate.next(estimate, bytes, held, Instant::now()) else {
            return;
        };
        if height != before {
            set_size(&self.picture.pipeline, self.hardware, height);
        }
        if let Some(enc) = self.picture.pipeline.by_name("send-enc") {
            enc.set_property("bitrate", kbit);
        }
    }

    fn height(&self) -> i32 {
        self.rate.height()
    }

    fn narrowed(&self) -> bool {
        self.rate.narrowed()
    }

    fn delivered(&self, seconds: f64) -> u64 {
        match self.source {
            Source::Camera(_) => self.shared.taken.load(Relaxed),
            Source::Test => (seconds * FPS as f64) as u64,
            // With the camera off the computer is not asked for much.
            Source::Black => (seconds * BLACK_FPS as f64) as u64,
        }
    }

    fn sight(&self) -> Option<&'static str> {
        match self.picture.light.sight.load(Relaxed) {
            1 => Some("black"),
            2 => Some("dark"),
            _ => None,
        }
    }

    fn encoder(&self) -> &'static str {
        self.encoder
    }

    fn error(&self) -> Option<anyhow::Error> {
        bus_error(&self.picture.pipeline).or_else(|| bus_error(&self.audio))
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.shared.sending.store(false, Relaxed);
        let _ = self.audio.set_state(gst::State::Null);
    }
}

/// Sets the size of the pictures the encoder takes.
fn set_size(pipeline: &gst::Pipeline, hardware: bool, height: i32) {
    if let Some(filter) = pipeline.by_name("send-size")
        && let Ok(caps) = raw(hardware, size(height)).parse::<gst::Caps>()
    {
        filter.set_property("caps", caps);
    }
}

/// When frame `n` is due.
fn due(begin: Instant, n: u64) -> Instant {
    begin + Duration::from_nanos(n * 1_000_000_000 / FPS)
}

fn on_frame(sink: &gst_app::AppSink, kind: Kind, deliver: impl Fn(Kind, Frame) + Send + 'static) {
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let pts = buffer.pts().map_or(0, |t| t.nseconds());
                deliver(kind, Frame { data: map.as_slice().into(), pts });
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

/// What arrived and was decoded, kept over a restart of the pipeline.
#[derive(Default, Clone)]
struct Counters {
    pictures: Arc<AtomicU64>,
    sound: Arc<Sound>,
}

#[derive(Default)]
struct Sound {
    samples: AtomicU64,
    peak: AtomicU16,
}

/// Where the decoded pictures and sound go. Without them they are only counted.
#[derive(Default, Clone)]
pub struct Outputs {
    /// A sink element for pictures, for the window.
    pub picture: Option<gst::Element>,
    pub sound: Option<Hear>,
}

pub struct Receiver {
    pipeline: gst::Pipeline,
    video: gst_app::AppSrc,
    audio: gst_app::AppSrc,
    counted: Counters,
    outputs: Outputs,
    software: bool,
    decoder: &'static str,
    /// Errors stay: the bus hands each one out once.
    failed: Mutex<Option<String>>,
    /// Timestamp the next packet of sound should carry; 0 before the first.
    next_sound: AtomicU64,
}

impl Receiver {
    pub fn new(software: bool, outputs: Outputs) -> Result<Self> {
        Self::counting(software, outputs, Counters::default())
    }

    /// Stops the pipeline and takes the window's sink out of it, so that it can be used again.
    fn release(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
        if let Some(sink) = &self.outputs.picture
            && sink.parent().as_ref() == Some(self.pipeline.upcast_ref())
        {
            let _ = self.pipeline.remove(sink);
        }
    }

    fn counting(software: bool, outputs: Outputs, counted: Counters) -> Result<Self> {
        let hardware = !software && exists("vah264dec");
        let decode = if hardware { "vah264dec name=recv-dec" } else { "avdec_h264 name=recv-dec" };
        // The queues never drop: while the decoder starts up, the keyframe is the oldest entry.
        // Neither sink waits for a first buffer (async=false), so sound plays without pictures.
        let show = match (&outputs.picture, hardware) {
            (None, true) => {
                " ! video/x-raw(memory:VAMemory) ! fakesink name=recv-sink sync=false async=false"
            }
            (None, false) => " ! fakesink name=recv-sink sync=false async=false",
            (Some(_), true) => "",
            (Some(_), false) => " ! videoconvert name=recv-convert",
        };
        let mono = if outputs.sound.is_some() { ",channels=1,rate=48000" } else { "" };
        let pipeline = parse(&format!(
            "appsrc name=recv-src is-live=true format=time max-buffers=0 max-bytes=0 max-time=0 \
             caps=video/x-h264,stream-format=byte-stream,alignment=au \
             ! h264parse ! {decode}{show} \
             appsrc name=recv-asrc is-live=true format=time \
             caps=audio/x-opus,channel-mapping-family=0,channels=2,rate=48000 \
             ! opusdec name=recv-opus plc=true use-inband-fec=true ! audioconvert \
             ! audio/x-raw,format=S16LE{mono} ! appsink name=recv-aout sync=false async=false"
        ))?;
        if let Some(sink) = &outputs.picture {
            pipeline.add(sink)?;
            let last = if hardware { "recv-dec" } else { "recv-convert" };
            element::<gst::Element>(&pipeline, last)?.link(sink)?;
        }
        let count = counted.pictures.clone();
        let pad = element::<gst::Element>(&pipeline, "recv-dec")?.static_pad("src").context("pad")?;
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            count.fetch_add(1, Relaxed);
            gst::PadProbeReturn::Ok
        });
        let (heard, hear) = (counted.sound.clone(), outputs.sound.clone());
        element::<gst_app::AppSink>(&pipeline, "recv-aout")?.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                    let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                    let channels = sample
                        .caps()
                        .and_then(|c| c.structure(0)?.get::<i32>("channels").ok())
                        .ok_or(gst::FlowError::Error)?;
                    let values = map.as_slice().chunks_exact(2);
                    heard.samples.fetch_add((values.len() / channels.max(1) as usize) as u64, Relaxed);
                    let sound: Vec<i16> = values.map(|v| i16::from_le_bytes([v[0], v[1]])).collect();
                    let peak = sound.iter().map(|v| v.unsigned_abs()).max();
                    heard.peak.fetch_max(peak.unwrap_or(0), Relaxed);
                    if let Some(hear) = &hear {
                        hear(&sound, buffer.pts().map_or(0, |t| t.nseconds()));
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        start(&pipeline)?;
        let video = element(&pipeline, "recv-src")?;
        let audio = element(&pipeline, "recv-asrc")?;
        Ok(Receiver {
            pipeline,
            video,
            audio,
            counted,
            outputs,
            software,
            decoder: if hardware { "vah264dec" } else { "avdec_h264" },
            failed: Mutex::new(None),
            next_sound: AtomicU64::new(0),
        })
    }
}

impl Receiving for Receiver {
    fn restart(&mut self) -> Result<()> {
        let outputs = self.outputs.clone();
        self.release();
        *self = Self::counting(self.software, outputs, self.counted.clone())?;
        Ok(())
    }

    fn push(&self, kind: Kind, frame: Frame, contiguous: bool) {
        if kind == Kind::Audio {
            let end = frame.pts + sound_nanoseconds(&frame.data);
            let expected = self.next_sound.swap(end, Relaxed);
            // The decoder bridges a gap it is told about. A long one is better left silent, and a
            // jump without a lost packet is a pause of the speaker.
            let gap = frame.pts.saturating_sub(expected);
            if !contiguous && expected > 0 && gap > 0 && gap <= 200_000_000 {
                let (start, length) =
                    (gst::ClockTime::from_nseconds(expected), gst::ClockTime::from_nseconds(gap));
                self.audio.send_event(gst::event::Gap::builder(start).duration(length).build());
            }
        }
        let mut buffer = gst::Buffer::from_slice(frame.data);
        if let Some(b) = buffer.get_mut() {
            b.set_pts(gst::ClockTime::from_nseconds(frame.pts));
        }
        let src = match kind {
            Kind::Audio => &self.audio,
            Kind::Video => &self.video,
        };
        // An error here also reaches the bus, where `error` finds it.
        let _ = src.push_buffer(buffer);
    }

    fn received(&self) -> Received {
        let caps = self.pipeline.by_name("recv-dec").and_then(|e| e.static_pad("src")?.current_caps());
        let side = |name| caps.as_ref().and_then(|c| c.structure(0)?.get::<i32>(name).ok()).unwrap_or(0);
        Received {
            pictures: self.counted.pictures.load(Relaxed),
            width: side("width"),
            height: side("height"),
            samples: self.counted.sound.samples.load(Relaxed),
            peak: self.counted.sound.peak.load(Relaxed),
        }
    }

    fn picture_memory(&self) -> Option<&'static str> {
        let caps = self.outputs.picture.as_ref()?.static_pad("sink")?.current_caps()?;
        let features = caps.features(0)?;
        Some(if features.contains("memory:DMABuf") {
            "dmabuf"
        } else if features.contains("memory:GLMemory") {
            "gl"
        } else {
            "system"
        })
    }

    fn decoder(&self) -> &'static str {
        self.decoder
    }

    fn error(&self) -> Option<String> {
        let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if failed.is_none() {
            *failed = bus_error(&self.pipeline).map(|e| e.to_string());
        }
        failed.clone()
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amsel_core::rate::{KBIT_MIN, max_kbit};

    const SIZE: (i32, i32) = (960, 540);

    fn picture_source() -> String {
        let (w, h) = SIZE;
        format!(
            "videotestsrc num-buffers=30 pattern=zone-plate kx2=12 ky2=12 kt=2 \
             ! video/x-raw,format=NV12,width={w},height={h},framerate={FPS}/1"
        )
    }

    /// Encodes the moving test picture, decodes it again and compares the brightness.
    fn compare(hardware: bool) {
        let (w, h) = SIZE;
        let raw = parse(&format!("{} ! appsink name=out sync=false", picture_source())).unwrap();
        let encode = parse(
            &format!("{} ! {}", picture_source(), encoder(hardware, SIZE, 800))
                .replace("max-buffers=8", "max-buffers=0"),
        )
        .unwrap();
        let out: gst_app::AppSink = element(&encode, "send-out").unwrap();
        start(&encode).unwrap();
        let mut clip = Vec::new();
        while let Ok(sample) = out.pull_sample() {
            clip.push(sample.buffer_owned().unwrap());
        }
        assert!(bus_error(&encode).is_none());
        assert_eq!(clip.len(), 30);
        let decode = if hardware { "vah264dec ! vapostproc" } else { "avdec_h264 ! videoconvert" };
        let decoded = parse(&format!(
            "appsrc name=in format=time caps=video/x-h264,stream-format=byte-stream,alignment=au \
             ! h264parse ! {decode} ! video/x-raw,format=NV12 ! appsink name=out sync=false"
        ))
        .unwrap();
        let src: gst_app::AppSrc = element(&decoded, "in").unwrap();
        for buffer in clip {
            src.push_buffer(buffer).unwrap();
        }
        src.end_of_stream().unwrap();
        let sinks = [&raw, &decoded].map(|p| {
            start(p).unwrap();
            element::<gst_app::AppSink>(p, "out").unwrap()
        });
        let luma = |sink: &gst_app::AppSink| {
            let sample = sink.pull_sample().unwrap();
            let info = gst_video::VideoInfo::from_caps(sample.caps().unwrap()).unwrap();
            let frame =
                gst_video::VideoFrameRef::from_buffer_ref_readable(sample.buffer().unwrap(), &info).unwrap();
            let stride = info.stride()[0] as usize;
            let rows = frame.plane_data(0).unwrap().chunks(stride).take(h as usize);
            rows.flat_map(|r| r[..w as usize].to_vec()).collect::<Vec<u8>>()
        };
        for n in 0..30 {
            let (a, b) = (luma(&sinks[0]), luma(&sinks[1]));
            let error = a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>() / a.len() as u64;
            assert!(error < 20, "picture {n}: mean difference {error} of 255");
        }
        for pipeline in [raw, encode, decoded] {
            pipeline.set_state(gst::State::Null).unwrap();
        }
    }

    #[test]
    fn pictures_survive_encoding_and_decoding_in_software() {
        gst::init().unwrap();
        compare(false);
    }

    #[test]
    fn pictures_survive_encoding_and_decoding_in_hardware() {
        gst::init().unwrap();
        if !va_encoder() || !exists("vah264dec") {
            eprintln!("SKIP: no VA-API H.264 here");
            return;
        }
        compare(true);
    }

    #[test]
    fn sender_and_receiver_fit() {
        gst::init().unwrap();
        let receiver = Arc::new(Receiver::new(true, Outputs::default()).unwrap());
        let into = receiver.clone();
        let deliver = move |kind, frame| into.push(kind, frame, true);
        let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, true, None, deliver).unwrap();
        assert_eq!(sender.encoder(), "x264enc");
        assert_eq!(receiver.decoder(), "avdec_h264");
        sender.start().unwrap();
        let begin = Instant::now();
        loop {
            let r = receiver.received();
            if r.pictures >= 30 && r.samples > 24000 && r.peak > 1000 {
                assert_eq!((r.width, r.height), SIZE);
                break;
            }
            assert!(sender.error().is_none());
            assert_eq!(receiver.error(), None);
            assert!(
                begin.elapsed() < Duration::from_secs(10),
                "{} pictures, {} samples, peak {}",
                r.pictures,
                r.samples,
                r.peak
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_camera_switched_off_and_on_delivers_again() {
        gst::init().unwrap();
        for software in [true, !exists("vah264enc")] {
            let pictures = Arc::new(AtomicU64::new(0));
            let into = pictures.clone();
            let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, software, None, move |kind, _| {
                if kind == Kind::Video {
                    into.fetch_add(1, Relaxed);
                }
            })
            .unwrap();
            sender.start().unwrap();
            let in_a_second = || {
                std::thread::sleep(Duration::from_millis(500));
                let before = pictures.load(Relaxed);
                std::thread::sleep(Duration::from_secs(1));
                pictures.load(Relaxed) - before
            };
            assert!(in_a_second() > 20);
            sender.switch(Source::Black).unwrap();
            assert!((1..10).contains(&in_a_second()));
            sender.switch(Source::Test).unwrap();
            let again = in_a_second();
            assert!(again > 20, "{again} pictures, {:?}", sender.error());
        }
    }

    /// A guest whose camera delivers nothing must still be heard.
    #[test]
    fn sound_arrives_without_pictures() {
        gst::init().unwrap();
        let receiver = Arc::new(Receiver::new(true, Outputs::default()).unwrap());
        let into = receiver.clone();
        let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, true, None, move |kind, frame| {
            if kind == Kind::Audio {
                into.push(kind, frame, true);
            }
        })
        .unwrap();
        sender.start().unwrap();
        let begin = Instant::now();
        while receiver.received().samples <= 24000 {
            assert!(begin.elapsed() < Duration::from_secs(5), "{} samples", receiver.received().samples);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_restarted_receiver_goes_on_counting() {
        gst::init().unwrap();
        let receiver = Arc::new(Mutex::new(Receiver::new(true, Outputs::default()).unwrap()));
        let into = receiver.clone();
        let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, true, None, move |kind, frame| {
            into.lock().unwrap().push(kind, frame, true);
        })
        .unwrap();
        sender.start().unwrap();
        let pictures = || receiver.lock().unwrap().received().pictures;
        let until = |count: u64| {
            let begin = Instant::now();
            while pictures() < count {
                assert!(begin.elapsed() < Duration::from_secs(10), "{} of {count} pictures", pictures());
                sender.keyframe();
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        until(10);
        receiver.lock().unwrap().push(Kind::Video, Frame { data: vec![0xaa; 4000].into(), pts: 0 }, true);
        receiver.lock().unwrap().restart().unwrap();
        assert_eq!(receiver.lock().unwrap().error(), None);
        until(pictures() + 10);
    }

    #[test]
    fn bitrate_stays_in_range() {
        gst::init().unwrap();
        let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, true, None, |_, _| {}).unwrap();
        let bitrate =
            |sender: &Sender| sender.picture.pipeline.by_name("send-enc").unwrap().property::<u32>("bitrate");
        sender.adapt(Some(1), Duration::ZERO, None);
        assert_eq!(bitrate(&sender), KBIT_MIN);
        for _ in 0..3 {
            std::thread::sleep(Rate::DOWN);
            sender.adapt(Some(99999), Duration::ZERO, None);
        }
        assert!(bitrate(&sender) <= max_kbit(540));
    }

    #[test]
    fn a_requested_keyframe_arrives() {
        gst::init().unwrap();
        for software in [false, true] {
            let (tx, rx) = std::sync::mpsc::channel();
            let sender = Sender::new(&Source::Test, Voice::Tone, 540, software, None, move |kind, frame| {
                if kind == Kind::Video {
                    let _ = tx.send(frame.data.windows(4).any(|w| w[..3] == [0, 0, 1] && w[3] & 31 == 5));
                }
            });
            // Without a GPU there is only the software encoder to test.
            let Ok(mut sender) = sender else {
                assert!(!software);
                continue;
            };
            sender.start().unwrap();
            // The first picture is a full one anyway; wait for the stream to be under way.
            for _ in 0..5 {
                rx.recv_timeout(Duration::from_secs(5)).unwrap();
            }
            sender.ask_keyframe();
            let asked = Instant::now();
            while !rx.recv_timeout(Duration::from_millis(300)).unwrap() {
                assert!(
                    asked.elapsed() < Duration::from_millis(300),
                    "no full picture, software: {software}"
                );
            }
            sender.answer_keyframes();
            assert!(sender.keyframes.wait(Instant::now()).is_none());
        }
    }

    /// The sizes of the sound packets sent until there are `enough`, or in 5 seconds.
    fn sound_sent(wave: &str, dtx: bool, enough: Option<usize>) -> Vec<usize> {
        gst::init().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut sender = Sender::new(&Source::Test, Voice::Tone, 540, true, None, move |kind, frame| {
            if kind == Kind::Audio {
                let _ = tx.send(frame.data.len());
            }
        })
        .unwrap();
        // Changed while stopped: a source which is just starting can miss the new wave and keep the
        // ticks, which are mostly silence.
        sender.audio.set_state(gst::State::Null).unwrap();
        sender.audio.by_name("send-tone").unwrap().set_property_from_str("wave", wave);
        sender.audio.by_name("send-opus").unwrap().set_property("dtx", dtx);
        sender.start().unwrap();
        match enough {
            // Counted in packets, because the start takes up to seconds on a busy computer.
            Some(n) => (0..n).map(|_| rx.recv_timeout(Duration::from_secs(20)).unwrap()).collect(),
            None => {
                std::thread::sleep(Duration::from_secs(5));
                rx.try_iter().collect()
            }
        }
    }

    #[test]
    fn a_pause_in_silence_costs_little_audio() {
        let sizes = sound_sent("silence", true, None);
        assert!(!sizes.is_empty(), "nothing was sent at all");
        let kbit = sizes.iter().sum::<usize>() * 8 / 5 / 1000;
        assert!(kbit <= 4, "{kbit} kbit/s of silence");
    }

    /// Opus chooses between two ways to code this tone, about 22 and 56 bytes per packet, so the
    /// sizes are not compared with each other.
    #[test]
    fn a_steady_tone_is_not_taken_for_a_pause() {
        let sizes = sound_sent("sine", true, Some(150));
        assert!(sizes.iter().skip(5).all(|&n| n > 10), "{sizes:?}");
        let kbit = sizes.iter().sum::<usize>() * 8 / 3 / 1000;
        assert!(kbit <= 34, "{kbit} kbit/s of a tone");
    }

    #[test]
    fn lost_audio_is_bridged() {
        gst::init().unwrap();
        let pipeline = parse(
            "audiotestsrc num-buffers=200 samplesperbuffer=960 ! audio/x-raw,rate=48000,channels=1 \
             ! opusenc bitrate=20000 audio-type=voice ! appsink name=out sync=false",
        )
        .unwrap();
        let out: gst_app::AppSink = element(&pipeline, "out").unwrap();
        start(&pipeline).unwrap();
        let mut packets = Vec::new();
        while let Ok(sample) = out.pull_sample() {
            let buffer = sample.buffer().unwrap();
            let data: Arc<[u8]> = buffer.map_readable().unwrap().as_slice().into();
            assert_eq!(sound_nanoseconds(&data), 20_000_000);
            packets.push(Frame { data, pts: packets.len() as u64 * 20_000_000 });
        }
        pipeline.set_state(gst::State::Null).unwrap();
        // All decoded values, and how loud each stretch of 20 ms is.
        let decode = |lose: bool| {
            let receiver = Receiver::new(true, Outputs::default()).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            element::<gst_app::AppSink>(&receiver.pipeline, "recv-aout").unwrap().set_callbacks(
                gst_app::AppSinkCallbacks::builder()
                    .new_sample(move |sink| {
                        let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                        let map = sample.buffer().unwrap().map_readable().unwrap();
                        let channels =
                            sample.caps().unwrap().structure(0).unwrap().get::<i32>("channels").unwrap();
                        let values = map.as_slice().chunks_exact(2 * channels as usize);
                        for v in values {
                            let _ = tx.send(i16::from_le_bytes([v[0], v[1]]).unsigned_abs());
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
            let mut lost = false;
            for (n, frame) in packets.iter().enumerate() {
                if lose && n % 10 == 9 && n + 1 < packets.len() {
                    lost = true;
                    continue;
                }
                let frame = Frame { data: frame.data.clone(), pts: frame.pts };
                receiver.push(Kind::Audio, frame, !std::mem::take(&mut lost));
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(500));
            rx.try_iter().collect::<Vec<u16>>()
        };
        let (whole, bridged) = (decode(false), decode(true));
        assert!(
            whole.len().abs_diff(bridged.len()) * 100 <= whole.len(),
            "{} {}",
            whole.len(),
            bridged.len()
        );
        let loudness =
            |values: &[u16]| values.iter().map(|&v| u64::from(v)).sum::<u64>() / values.len() as u64;
        // The stretches of the lost packets, away from both ends.
        for n in (19..180).step_by(10) {
            assert!(loudness(&bridged[n * 960..(n + 1) * 960]) > 0, "silence in the gap {n}");
        }
    }

    fn front(caps: &str) -> String {
        gst::init().unwrap();
        let caps: gst::Caps = caps.parse().unwrap_or_else(|_| gst::Caps::new_empty());
        camera_front(&caps, (1280, 720))
    }

    const SMALL_RAW: &str = "video/x-raw,format=YUY2,width=640,height=480,framerate={30/1,15/1}";
    const JPEG: &str = "image/jpeg,width={640,1280},height={480,720},framerate=30/1";

    #[test]
    fn camera_with_full_size_only_as_jpeg() {
        let way = front(&format!("{SMALL_RAW};image/jpeg,width=1280,height=720,framerate=30/1"));
        assert!(way.contains("image/jpeg,width=1280,height=720,framerate=30/1 ! jpegdec"), "{way}");
    }

    #[test]
    fn camera_with_fast_raw_pictures() {
        let way = front(&format!(
            "video/x-raw,width=1920,height=1080,framerate=30/1;\
             video/x-raw,width=1280,height=720,framerate={{60/1,30/1}};{JPEG}"
        ));
        assert!(way.contains("video/x-raw,width=1280,height=720,framerate=30/1 !"), "{way}");
        assert!(!way.contains("jpegdec"));
    }

    #[test]
    fn camera_with_slow_raw_pictures() {
        let way = front(&format!("video/x-raw,width=1280,height=720,framerate=10/1;{JPEG}"));
        assert!(way.contains("image/jpeg,width=1280,height=720"), "{way}");
    }

    #[test]
    fn camera_with_small_pictures_only() {
        let way = front(SMALL_RAW);
        assert!(way.contains("video/x-raw,width=640,height=480,framerate=30/1 !"), "{way}");
    }

    #[test]
    fn camera_with_larger_jpeg_than_raw() {
        let caps = "video/x-raw,format=YUY2,width=640,height=480,framerate=30/1;\
                    image/jpeg,width=1920,height=1080,framerate=30/1;\
                    image/jpeg,width=1280,height=720,framerate=30/1";
        gst::init().unwrap();
        let way = camera_front(&caps.parse().unwrap(), (960, 540));
        assert!(way.contains("image/jpeg,width=1280,height=720"), "{way}");
    }

    #[test]
    fn camera_without_any_named_mode() {
        let way = front("EMPTY");
        assert!(way.ends_with("width=1280,height=720,framerate=30/1"), "{way}");
        assert!(way.contains("exposure_dynamic_framerate=1"));
    }

    #[test]
    fn a_camera_which_fails_at_the_start_is_named() {
        gst::init().unwrap();
        let pipeline = parse("v4l2src device=/nonexistent ! fakesink").unwrap();
        let error = start(&pipeline).unwrap_err();
        assert!(error.is::<NoCamera>(), "{error}");
        pipeline.set_state(gst::State::Null).unwrap();
    }

    /// Feeds two-second measurements and collects what the camera is told.
    fn measure(watch: &mut LowLight, at: &mut Instant, rate: f64, brightness: u8, times: u32) -> Vec<bool> {
        (0..times)
            .filter_map(|_| {
                *at += WINDOW;
                watch.measured(*at, rate, Some(brightness))
            })
            .collect()
    }

    #[test]
    fn dim_light_holds_the_rate_of_the_camera_until_it_gets_brighter() {
        let mut at = Instant::now();
        let mut watch = LowLight::new(at);
        assert!(measure(&mut watch, &mut at, 30.0, 120, 5).is_empty());
        assert_eq!(measure(&mut watch, &mut at, 5.0, 40, 2), [false]);
        assert!(!watch.dim, "not said before it is known to be the light");
        assert!(measure(&mut watch, &mut at, 30.0, 30, 10).is_empty());
        assert!(watch.dim);
        assert_eq!(measure(&mut watch, &mut at, 30.0, 110, 2), [true]);
        assert!(watch.dim, "the word stays until the camera was fast again");
        assert!(measure(&mut watch, &mut at, 30.0, 110, 1).is_empty());
        assert!(!watch.dim);
    }

    #[test]
    fn a_camera_still_dark_is_tried_again_after_a_while() {
        let mut at = Instant::now();
        let mut watch = LowLight::new(at);
        assert_eq!(measure(&mut watch, &mut at, 5.0, 40, 2), [false]);
        assert_eq!(measure(&mut watch, &mut at, 30.0, 30, 150), [true]);
        assert_eq!(measure(&mut watch, &mut at, 5.0, 40, 2), [false]);
        assert!(watch.dim);
    }

    #[test]
    fn a_camera_slow_for_another_reason_is_left_alone() {
        let mut at = Instant::now();
        let mut watch = LowLight::new(at);
        assert_eq!(measure(&mut watch, &mut at, 10.0, 120, 30), [false, true]);
        assert!(!watch.dim);
    }

    #[test]
    fn a_black_picture_is_told_from_a_dark_and_a_lit_one() {
        let picture = |value: u8| [value, value, value, 255].repeat(320 * 180);
        assert_eq!(sight(&picture(0), 320), 1);
        assert_eq!(sight(&picture(11), 320), 1);
        assert_eq!(sight(&picture(20), 320), 2);
        assert_eq!(sight(&picture(80), 320), 0);
        // One lamp in a black room is no covered camera.
        let mut lamp = picture(0);
        for row in 0..40 {
            lamp[row * 320 * 4..][..40 * 4].fill(255);
        }
        assert_eq!(sight(&lamp, 320), 2);
    }

    #[test]
    fn the_brightness_is_the_mean_of_green() {
        assert_eq!(brightness(&[0, 200, 0, 255].repeat(64)), 200);
        assert_eq!(brightness(&[]), 0);
    }

    #[test]
    fn camera_which_is_none() {
        gst::init().unwrap();
        let error = Sender::new(&Source::Camera("/dev/null".into()), Voice::Tone, 540, true, None, |_, _| {})
            .err()
            .unwrap();
        assert!(error.is::<NoCamera>(), "{error}");
    }
}
