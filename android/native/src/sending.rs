// SPDX-License-Identifier: GPL-3.0-or-later
//! What leaves: the camera through the graphics unit into the encoder, and the microphone into Opus.
//! One thread owns camera, graphics context and encoder; everything it is told comes as a message.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver as Inlet, RecvTimeoutError, Sender as Outlet, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use amsel_core::media::{Deliver, Feed, Frame, Kind, NoCamera, Sending, Source};
use amsel_core::rate::{Keyframes, Rate, Speech, SpeechRate};
use anyhow::{Context, Result, anyhow};
use ndk::native_window::NativeWindow;

use crate::camera::Camera;
use crate::codec::{Encoded, Encoder, FPS, held};
use crate::egl::{Fit, Gl, Target};
use crate::opus;

const BLACK_FPS: u64 = 5;
/// A camera which delivers nothing for so long counts as gone.
const DEAD: Duration = Duration::from_secs(5);

enum Order {
    /// The camera has a new picture.
    Picture,
    Run(Outlet<Result<()>>),
    Send(Outlet<Result<()>>),
    Switch(Source, Outlet<Result<()>>),
    /// Kilobits per second and the shorter side.
    Rate(u32, i32),
    Keyframe,
    /// The surface for the own picture has changed.
    Own(Outlet<()>),
    Stop,
}

/// Where the own picture is shown, and how the screen is turned; both outlive a call.
#[derive(Default)]
pub struct Own {
    window: Mutex<Option<NativeWindow>>,
    orders: Mutex<Option<Outlet<Order>>>,
    /// `Display.getRotation` in degrees.
    pub screen: AtomicI32,
}

impl Own {
    /// Shows the own picture there from now on. When this returns, the old surface is free.
    pub fn show(&self, window: Option<NativeWindow>) {
        *held(&self.window) = window;
        let (done, wait) = channel();
        let told = held(&self.orders).as_ref().is_some_and(|orders| orders.send(Order::Own(done)).is_ok());
        if told {
            let _ = wait.recv_timeout(Duration::from_secs(1));
        }
    }
}

struct Shared {
    deliver: Deliver,
    epoch: Instant,
    bytes: AtomicU64,
    /// The network is full: no more pictures for now.
    full: AtomicBool,
    keyframed: AtomicBool,
    /// Pictures the camera has made.
    taken: AtomicU64,
    /// What the encoder of the speech is to change next.
    speech: Mutex<Option<Speech>>,
    failed: Mutex<Option<anyhow::Error>>,
}

impl Shared {
    fn failed(&self, error: anyhow::Error) {
        held(&self.failed).get_or_insert(error);
    }

    fn now(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }
}

/// The age of a picture. Its time is in one of two clocks, depending on the camera.
fn age(timestamp: i64) -> u64 {
    let ages = [libc::CLOCK_BOOTTIME, libc::CLOCK_MONOTONIC].map(|clock| {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `t` is a valid place for the answer.
        unsafe { libc::clock_gettime(clock, &mut t) };
        t.tv_sec * 1_000_000_000 + t.tv_nsec - timestamp
    });
    ages.into_iter().find(|age| (0..1_000_000_000).contains(age)).unwrap_or(0) as u64
}

struct Picture {
    gl: Gl,
    shared: Arc<Shared>,
    own: Arc<Own>,
    orders: Outlet<Order>,
    source: Source,
    camera: Option<Camera>,
    encoder: Option<(Encoder, Target, (i32, i32))>,
    mirror: Option<Target>,
    kbit: u32,
    height: i32,
    /// Whether the picture stands upright, as the phone does.
    upright: bool,
    running: bool,
    sending: bool,
    count: u64,
    last: u64,
    due: Instant,
}

impl Picture {
    fn run(mut self, inlet: &Inlet<Order>) {
        self.take_own();
        loop {
            let made = self.source == Source::Test || self.source == Source::Black;
            let wait = match (self.running, made) {
                (true, true) => self.due.saturating_duration_since(Instant::now()),
                (true, false) => DEAD,
                (false, _) => Duration::from_secs(3600),
            };
            match inlet.recv_timeout(wait) {
                Ok(Order::Picture) => {}
                Ok(Order::Run(done)) => {
                    let _ = done.send(self.begin());
                    continue;
                }
                Ok(Order::Send(done)) => {
                    self.sending = true;
                    let _ = done.send(self.begin());
                    self.keyframe();
                    continue;
                }
                Ok(Order::Switch(source, done)) => {
                    // The old camera is closed before the new one is opened.
                    self.camera = None;
                    self.source = source;
                    let mut result = Ok(());
                    if self.running {
                        self.running = false;
                        result = self.begin();
                        if result.is_err() {
                            self.source = Source::Black;
                            let _ = self.begin();
                        }
                    }
                    self.keyframe();
                    let _ = done.send(result);
                    continue;
                }
                Ok(Order::Rate(kbit, height)) => {
                    (self.kbit, self.height) = (kbit, height);
                    if let Some((encoder, ..)) = &self.encoder {
                        encoder.bitrate(kbit);
                    }
                    continue;
                }
                Ok(Order::Keyframe) => {
                    self.keyframe();
                    continue;
                }
                Ok(Order::Own(done)) => {
                    self.take_own();
                    let _ = done.send(());
                    continue;
                }
                Err(RecvTimeoutError::Timeout) if made && self.running => {}
                Err(RecvTimeoutError::Timeout) if self.running => {
                    self.lose_camera();
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
            if let Err(e) = self.picture() {
                self.shared.failed(e);
                self.running = false;
            }
        }
        for target in [
            self.mirror.take(),
            self.encoder.take().map(|(encoder, target, _)| {
                drop(encoder);
                target
            }),
        ]
        .into_iter()
        .flatten()
        {
            self.gl.drop_target(target);
        }
    }

    fn keyframe(&self) {
        if let Some((encoder, ..)) = &self.encoder {
            encoder.keyframe();
        }
    }

    fn begin(&mut self) -> Result<()> {
        if self.running {
            return Ok(());
        }
        if let Source::Camera(id) = &self.source {
            let orders = self.orders.clone();
            self.camera = Some(Camera::open(id, (1280, 720), move || {
                let _ = orders.send(Order::Picture);
            })?);
        }
        self.due = Instant::now();
        self.running = true;
        Ok(())
    }

    fn lose_camera(&mut self) {
        self.camera = None;
        self.running = false;
        self.shared.failed(NoCamera.into());
    }

    fn take_own(&mut self) {
        if let Some(old) = self.mirror.take() {
            self.gl.drop_target(old);
        }
        let window = held(&self.own.window).clone();
        self.mirror = window.and_then(|window| self.gl.target(window).ok());
    }

    /// The encoder for the present size, a new one if that has changed.
    fn encoder(&mut self) -> Result<()> {
        let long = self.height * 16 / 9;
        let size = if self.upright { (self.height, long) } else { (long, self.height) };
        if self.encoder.as_ref().is_some_and(|(.., now)| *now == size) {
            return Ok(());
        }
        if let Some((encoder, target, _)) = self.encoder.take() {
            drop(encoder);
            self.gl.drop_target(target);
        }
        let (shared, failing) = (self.shared.clone(), self.shared.clone());
        let out: Encoded = Arc::new(move |data, pts, full| {
            shared.bytes.fetch_add(data.len() as u64, Relaxed);
            if full {
                shared.keyframed.store(true, Relaxed);
            }
            (shared.deliver)(Kind::Video, Frame { data: data.into(), pts });
        });
        let (encoder, window) = Encoder::new(size, self.kbit, out, move |e| failing.failed(e))?;
        let target = self.gl.target(window)?;
        self.encoder = Some((encoder, target, size));
        Ok(())
    }

    /// One picture from the source to the encoder and to the screen.
    fn picture(&mut self) -> Result<()> {
        let screen = self.own.screen.load(Relaxed);
        let mut pts = self.shared.now();
        let taken = if let Some(camera) = &mut self.camera {
            if camera.lost() {
                self.lose_camera();
                return Ok(());
            }
            let (turn, front, size) = (camera.turn(screen), camera.front(), camera.size());
            // Two messages may stand for one picture, as only the newest is taken.
            let Some(image) = camera.picture() else { return Ok(()) };
            pts = pts.saturating_sub(age(image.timestamp()?));
            self.shared.taken.fetch_add(1, Relaxed);
            self.upright = (turn % 180 != 0) == (size.0 > size.1);
            Some((image.hardware_buffer()?, size, turn, front))
        } else if self.source == Source::Test || self.source == Source::Black {
            let fps = if self.source == Source::Test { FPS as u64 } else { BLACK_FPS };
            // After a hold-up it goes on from now instead of catching up.
            let step = Duration::from_nanos(1_000_000_000 / fps);
            self.due = (self.due + step).max(Instant::now());
            self.count += 1;
            None
        } else {
            // A message of the camera before this one.
            return Ok(());
        };
        // Times never go back, also from one camera to the next.
        pts = pts.max(self.last + 1000);
        self.last = pts;
        let test = (self.source == Source::Test).then_some(self.count);
        let draw = |gl: &Gl, target: &Target, own: bool| match &taken {
            Some((buffer, size, turn, front)) => {
                gl.draw(target, buffer, *size, Fit { turn: *turn, mirror: own && *front }, pts)
            }
            None => gl.draw_test(target, test, pts),
        };
        if let Some(mirror) = &self.mirror
            && draw(&self.gl, mirror, true).is_err()
        {
            // The app took the surface; it will say so, or give another one.
            if let Some(old) = self.mirror.take() {
                self.gl.drop_target(old);
            }
        }
        if self.sending && !self.shared.full.load(Relaxed) {
            self.encoder()?;
            if let Some((_, target, _)) = &self.encoder {
                draw(&self.gl, target, false).context("encoder")?;
            }
        }
        Ok(())
    }
}

/// Encodes what the microphone hears, on its own thread, so that the system's is never held up.
fn speak(inlet: &Inlet<Vec<i16>>, shared: &Shared, sending: &AtomicBool) -> Result<()> {
    let mut encoder = opus::Encoder::new()?;
    let (mut waiting, mut next) = (Vec::new(), 0u64);
    while let Ok(sound) = inlet.recv() {
        let changed = held(&shared.speech).take();
        if let Some(speech) = changed {
            encoder.fit(speech)?;
        }
        let length = |samples: usize| samples as u64 * 1_000_000_000 / 48_000;
        waiting.extend(sound);
        // Counted by samples, so that the sound is one piece; taken again after a gap or a drift.
        let begun = shared.now().saturating_sub(length(waiting.len()));
        if next.abs_diff(begun) > 100_000_000 {
            next = begun;
        }
        while waiting.len() >= opus::PACKET {
            let packet: [i16; opus::PACKET] = std::array::from_fn(|i| waiting[i]);
            waiting.drain(..opus::PACKET);
            let data = encoder.encode(&packet)?;
            if sending.load(Relaxed) {
                (shared.deliver)(Kind::Audio, Frame { data: data.into(), pts: next });
            }
            next += length(opus::PACKET);
        }
    }
    Ok(())
}

pub struct Sender {
    orders: Outlet<Order>,
    shared: Arc<Shared>,
    own: Arc<Own>,
    source: Source,
    sending: Arc<AtomicBool>,
    sound: Outlet<Vec<i16>>,
    rate: Rate,
    speech: SpeechRate,
    keyframes: Keyframes,
    thread: Option<JoinHandle<()>>,
}

impl Sender {
    pub fn new(source: &Source, height: i32, own: Arc<Own>, deliver: Deliver) -> Result<Self> {
        let shared = Arc::new(Shared {
            deliver,
            epoch: Instant::now(),
            bytes: AtomicU64::new(0),
            full: AtomicBool::new(false),
            keyframed: AtomicBool::new(false),
            taken: AtomicU64::new(0),
            speech: Mutex::new(None),
            failed: Mutex::new(None),
        });
        let rate = Rate::new(height);
        let sending = Arc::new(AtomicBool::new(false));
        let (sound, heard) = channel();
        let (speaker, go) = (shared.clone(), sending.clone());
        std::thread::Builder::new().name("speech".into()).spawn(move || {
            if let Err(e) = speak(&heard, &speaker, &go) {
                speaker.failed(e);
            }
        })?;
        let (orders, inlet) = channel();
        let (told, ready) = channel();
        let (ours, theirs, back) = (shared.clone(), own.clone(), orders.clone());
        let (first, kbit, height) = (source.clone(), rate.kbit(), rate.height());
        let thread = std::thread::Builder::new().name("picture".into()).spawn(move || {
            // The graphics context belongs to this thread.
            let gl = match Gl::new() {
                Ok(gl) => gl,
                Err(e) => return drop(told.send(Err(e))),
            };
            let _ = told.send(Ok(()));
            let picture = Picture {
                gl,
                shared: ours,
                own: theirs,
                orders: back,
                source: first,
                camera: None,
                encoder: None,
                mirror: None,
                kbit,
                height,
                upright: true,
                running: false,
                sending: false,
                count: 0,
                last: 0,
                due: Instant::now(),
            };
            picture.run(&inlet);
        })?;
        ready.recv().context("graphics")??;
        *held(&own.orders) = Some(orders.clone());
        let (speech, keyframes) = (SpeechRate::default(), Keyframes::default());
        let (source, thread) = (source.clone(), Some(thread));
        Ok(Sender { orders, shared, own, source, sending, sound, rate, speech, keyframes, thread })
    }

    /// Has the picture thread do something and waits for how it went.
    fn ask(&self, order: impl FnOnce(Outlet<Result<()>>) -> Order) -> Result<()> {
        let (done, wait) = channel();
        self.orders.send(order(done)).map_err(|_| anyhow!("the camera thread has ended"))?;
        wait.recv().context("the camera thread has ended")?
    }
}

impl Sending for Sender {
    fn microphone(&self) -> Option<Feed> {
        let sound = self.sound.clone();
        Some(Box::new(move |block| {
            let _ = sound.send(block.to_vec());
        }))
    }

    fn preview(&mut self) -> Result<()> {
        self.ask(Order::Run)
    }

    fn start(&mut self) -> Result<()> {
        self.sending.store(true, Relaxed);
        self.ask(Order::Send)
    }

    fn switch(&mut self, source: Source) -> Result<()> {
        if source == self.source {
            return Ok(());
        }
        let result = self.ask(|done| Order::Switch(source.clone(), done));
        self.source = if result.is_ok() { source } else { Source::Black };
        result
    }

    fn keyframe(&self) {
        let _ = self.orders.send(Order::Keyframe);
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
        if let Some(speech) = self.speech.fit(estimate, loss, Instant::now()) {
            *held(&self.shared.speech) = Some(speech);
        }
        let full = backlog > Duration::from_millis(200);
        self.shared.full.store(full, Relaxed);
        // The black picture tells nothing about what the encoder makes.
        let held = full || self.source == Source::Black;
        let bytes = self.shared.bytes.load(Relaxed);
        if let Some((kbit, height)) = self.rate.next(estimate, bytes, held, Instant::now()) {
            let _ = self.orders.send(Order::Rate(kbit, height));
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
            Source::Test => (seconds * f64::from(FPS)) as u64,
            Source::Black => (seconds * BLACK_FPS as f64) as u64,
        }
    }

    fn encoder(&self) -> &'static str {
        "mediacodec"
    }

    fn error(&self) -> Option<anyhow::Error> {
        held(&self.shared.failed).take()
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.sending.store(false, Relaxed);
        *held(&self.own.orders) = None;
        let _ = self.orders.send(Order::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
