// SPDX-License-Identifier: GPL-3.0-or-later
//! GStreamer pipelines: capture and encode, receive and decode. VA-API where it exists, software
//! otherwise. Nothing is shown or played.

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;

pub const FPS: u64 = 30;
/// Video bitrate in kbit/s before the bandwidth estimate says otherwise.
const KBIT: u32 = 600;
const KBIT_MIN: u32 = 150;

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

pub enum Source {
    Test,
    Camera(String),
}

/// Largest video bitrate in kbit/s for a picture height.
pub fn max_kbit(height: i32) -> u32 {
    if height >= 720 { 1500 } else { 800 }
}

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

/// The video encoder up to its sink: constrained baseline without B-frames, keyframes on request.
fn encoder(hardware: bool, (w, h): (i32, i32), kbit: u32) -> String {
    let encode = if hardware {
        format!(
            "vapostproc name=send-convert ! video/x-raw(memory:VAMemory),format=NV12,width={w},height={h} \
             ! vah264enc name=send-enc rate-control=cbr bitrate={kbit} b-frames=0 ref-frames=1 key-int-max=1024"
        )
    } else {
        format!(
            "videoconvert name=send-convert ! video/x-raw,format=I420 \
             ! x264enc name=send-enc tune=zerolatency speed-preset=superfast bitrate={kbit} key-int-max=1024 \
             threads=2 sliced-threads=false"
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

/// The first error a pipeline reported, if any.
fn bus_error(pipeline: &gst::Pipeline) -> Option<String> {
    let bus = pipeline.bus()?;
    let msg = bus.pop_filtered(&[gst::MessageType::Error])?;
    match msg.view() {
        gst::MessageView::Error(e) => Some(e.error().to_string()),
        _ => None,
    }
}

fn set_state(pipeline: &gst::Pipeline, state: gst::State) -> Result<()> {
    if let Err(e) = pipeline.set_state(state) {
        bail!("{}", bus_error(pipeline).unwrap_or_else(|| e.to_string()));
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

pub struct Sender {
    pipeline: gst::Pipeline,
    /// The test picture, until `start` hands it to the feeder.
    clip: Vec<gst::Buffer>,
    stop: Arc<AtomicBool>,
    feeder: Option<std::thread::JoinHandle<()>>,
    encoder: &'static str,
    kbit: AtomicU32,
    max_kbit: u32,
}

impl Sender {
    /// Prepares everything, but sends nothing before `start`.
    pub fn new(
        source: &Source,
        height: i32,
        software: bool,
        deliver: impl Fn(Kind, Frame) + Send + Clone + 'static,
    ) -> Result<Self> {
        let (w, h) = size(height);
        let front = match source {
            Source::Test => format!(
                "appsrc name=send-src is-live=true format=time do-timestamp=true max-buffers=2 leaky-type=downstream \
                 caps=video/x-raw,format=YUY2,width={w},height={h},framerate={FPS}/1"
            ),
            Source::Camera(_) => format!(
                "v4l2src name=send-src ! videoconvert ! videoscale \
                 ! video/x-raw,format=YUY2,width={w},height={h},framerate={FPS}/1"
            ),
        };
        let hardware = !software && va_encoder();
        let max = max_kbit(height);
        let kbit = KBIT.min(max);
        let audio = "audiotestsrc name=send-tone is-live=true wave=ticks ! audio/x-raw,rate=48000,channels=1 \
                     ! opusenc name=send-opus bitrate=20000 audio-type=voice ! queue name=send-audio \
                     ! appsink name=send-aout sync=false";
        let pipeline = parse(&format!("{front} ! {} {audio}", encoder(hardware, (w, h), kbit)))?;
        if let Source::Camera(device) = source {
            element::<gst::Element>(&pipeline, "send-src")?.set_property("device", device);
        }
        on_frame(&element(&pipeline, "send-out")?, Kind::Video, deliver.clone());
        on_frame(&element(&pipeline, "send-aout")?, Kind::Audio, deliver);
        let clip = match source {
            Source::Test => test_clip((w, h), 2 * FPS as usize)?,
            Source::Camera(_) => Vec::new(),
        };
        let sender = Sender {
            pipeline,
            clip,
            stop: Arc::new(AtomicBool::new(false)),
            feeder: None,
            encoder: if hardware { "vah264enc" } else { "x264enc" },
            kbit: AtomicU32::new(kbit),
            max_kbit: max,
        };
        set_state(&sender.pipeline, gst::State::Paused)?;
        Ok(sender)
    }

    pub fn start(&mut self) -> Result<()> {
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

    pub fn keyframe(&self) {
        if let Some(enc) = self.pipeline.by_name("send-enc") {
            enc.send_event(gst_video::UpstreamForceKeyUnitEvent::builder().all_headers(true).build());
        }
    }

    /// Sets the video bitrate, within bounds. Changes below 5 % are not worth a reconfiguration.
    pub fn set_bitrate(&self, kbit: u32) {
        let kbit = kbit.clamp(KBIT_MIN, self.max_kbit);
        let now = self.kbit.load(Relaxed);
        if kbit.abs_diff(now) * 20 < now {
            return;
        }
        if let Some(enc) = self.pipeline.by_name("send-enc") {
            enc.set_property("bitrate", kbit);
            self.kbit.store(kbit, Relaxed);
        }
    }

    pub fn encoder(&self) -> &'static str {
        self.encoder
    }

    pub fn error(&self) -> Option<String> {
        bus_error(&self.pipeline)
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(feeder) = self.feeder.take() {
            let _ = feeder.join();
        }
        let _ = self.pipeline.set_state(gst::State::Null);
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

pub struct Receiver {
    pipeline: gst::Pipeline,
    video: gst_app::AppSrc,
    audio: gst_app::AppSrc,
    counted: Counters,
    software: bool,
    decoder: &'static str,
    /// Errors stay: the bus hands each one out once.
    failed: Mutex<Option<String>>,
}

impl Receiver {
    pub fn new(software: bool) -> Result<Self> {
        Self::counting(software, Counters::default())
    }

    /// Replaces the pipeline after an error with a new one; the counters carry on.
    pub fn restart(&mut self) -> Result<()> {
        *self = Self::counting(self.software, self.counted.clone())?;
        Ok(())
    }

    fn counting(software: bool, counted: Counters) -> Result<Self> {
        let hardware = !software && exists("vah264dec");
        let decode = if hardware {
            "vah264dec name=recv-dec ! video/x-raw(memory:VAMemory)"
        } else {
            "avdec_h264 name=recv-dec"
        };
        // The queues never drop: while the decoder starts up, the keyframe is the oldest entry.
        // Neither sink waits for a first buffer (async=false), so sound plays without pictures.
        let pipeline = parse(&format!(
            "appsrc name=recv-src is-live=true format=time max-buffers=0 max-bytes=0 max-time=0 \
             caps=video/x-h264,stream-format=byte-stream,alignment=au \
             ! h264parse ! {decode} ! fakesink name=recv-sink sync=false async=false \
             appsrc name=recv-asrc is-live=true format=time \
             caps=audio/x-opus,channel-mapping-family=0,channels=2,rate=48000 \
             ! opusdec name=recv-opus ! audio/x-raw,format=S16LE ! appsink name=recv-aout sync=false async=false"
        ))?;
        let count = counted.pictures.clone();
        let pad = element::<gst::Element>(&pipeline, "recv-sink")?.static_pad("sink").context("pad")?;
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            count.fetch_add(1, Relaxed);
            gst::PadProbeReturn::Ok
        });
        let heard = counted.sound.clone();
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
                    let peak = values.map(|v| i16::from_le_bytes([v[0], v[1]]).unsigned_abs()).max();
                    heard.peak.fetch_max(peak.unwrap_or(0), Relaxed);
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
            software,
            decoder: if hardware { "vah264dec" } else { "avdec_h264" },
            failed: Mutex::new(None),
        })
    }

    pub fn push(&self, kind: Kind, frame: Frame) {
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

    pub fn received(&self) -> Received {
        let caps = self.pipeline.by_name("recv-sink").and_then(|e| e.static_pad("sink")?.current_caps());
        let side = |name| caps.as_ref().and_then(|c| c.structure(0)?.get::<i32>(name).ok()).unwrap_or(0);
        Received {
            pictures: self.counted.pictures.load(Relaxed),
            width: side("width"),
            height: side("height"),
            samples: self.counted.sound.samples.load(Relaxed),
            peak: self.counted.sound.peak.load(Relaxed),
        }
    }

    pub fn decoder(&self) -> &'static str {
        self.decoder
    }

    pub fn error(&self) -> Option<String> {
        let mut failed = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if failed.is_none() {
            *failed = bus_error(&self.pipeline);
        }
        failed.clone()
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(bus_error(&encode), None);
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
        let receiver = Arc::new(Receiver::new(true).unwrap());
        let into = receiver.clone();
        let mut sender =
            Sender::new(&Source::Test, 540, true, move |kind, frame| into.push(kind, frame)).unwrap();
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
            assert_eq!(sender.error(), None);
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

    /// A guest whose camera delivers nothing must still be heard.
    #[test]
    fn sound_arrives_without_pictures() {
        gst::init().unwrap();
        let receiver = Arc::new(Receiver::new(true).unwrap());
        let into = receiver.clone();
        let mut sender = Sender::new(&Source::Test, 540, true, move |kind, frame| {
            if kind == Kind::Audio {
                into.push(kind, frame);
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
        let receiver = Arc::new(Mutex::new(Receiver::new(true).unwrap()));
        let into = receiver.clone();
        let mut sender = Sender::new(&Source::Test, 540, true, move |kind, frame| {
            into.lock().unwrap().push(kind, frame);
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
        receiver.lock().unwrap().push(Kind::Video, Frame { data: vec![0xaa; 4000].into(), pts: 0 });
        receiver.lock().unwrap().restart().unwrap();
        assert_eq!(receiver.lock().unwrap().error(), None);
        until(pictures() + 10);
    }

    #[test]
    fn bitrate_stays_in_range() {
        gst::init().unwrap();
        let sender = Sender::new(&Source::Test, 540, true, |_, _| {}).unwrap();
        let bitrate = || sender.pipeline.by_name("send-enc").unwrap().property::<u32>("bitrate");
        sender.set_bitrate(1);
        assert_eq!(bitrate(), KBIT_MIN);
        sender.set_bitrate(99999);
        assert_eq!(bitrate(), max_kbit(540));
    }
}
