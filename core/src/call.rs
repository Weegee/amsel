// SPDX-License-Identifier: GPL-3.0-or-later
//! One call from the link to the end. It knows nothing about the screen: what happens goes to a
//! `Front`, what the person wants comes in as a `Command`, and the device it runs on is a
//! `Platform`. The program for Linux and an app for Android use the same.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::Trouble;
use crate::link::Link;
use crate::measure::{Report, Snapshot};
use crate::media::{
    Audio, Feed, Frame, Hear, Kind, NoCamera, Platform, Play, Receiving, Record, Sending, Source, Voice,
};
use crate::net::{End, Gate, Happening, Host, Inbox, Post, Quality, Reason};
use crate::playout::{Jitter, LipSync, MILLISECOND, Ring};
use crate::speech::{Blocks, Echo, Speech};
use crate::ways::{Reach, Scout};

/// What the person wants.
#[derive(Debug, Clone)]
pub enum Command {
    /// Answer the guest: from now on picture and sound go out.
    Accept,
    HangUp,
    Microphone(bool),
    Camera(bool),
    ChooseCamera(String),
    /// None is the device of the system.
    ChooseMicrophone(Option<String>),
    ChooseSpeaker(Option<String>),
    /// Whether background noise is removed from the own microphone.
    RemoveNoise(bool),
}

pub enum Message {
    Frame(Kind, Frame),
    Command(Command),
}

pub type Commands = Post<Message>;
pub type Mail = Inbox<Message>;

/// What the call tells.
pub enum Event<'a> {
    Link {
        url: &'a str,
        sandbox: &'static str,
        /// How a guest from outside can come in.
        reach: Reach,
    },
    Refused(Reason),
    /// A guest is there. `code` is the check code of this connection; `first` is false after an
    /// interruption which needed a new connection.
    Connected {
        milliseconds: u64,
        code: &'a str,
        first: bool,
    },
    /// As a guest: the own picture is there, and the person has to accept before anything goes out.
    Ready,
    /// The person has to accept before anything goes out.
    Ringing,
    Accepted,
    FirstFrame {
        milliseconds: u64,
    },
    Interrupted,
    Resumed,
    Stats(&'a Stats),
    /// Why less is sent than was chosen, told now.
    Advice(Cause),
    /// This camera is in use or gone; the call goes on without its picture.
    CameraFailed(&'a str),
    Expired,
}

pub trait Front {
    fn event(&mut self, event: Event<'_>);
}

/// What the call is made of.
pub struct Settings {
    pub page: String,
    pub addresses: Vec<IpAddr>,
    pub port: u16,
    /// Looks for ways for a guest from outside; taken by the call.
    pub scout: RefCell<Option<Scout>>,
    pub size: i32,
    /// The camera, the test picture or nothing.
    pub source: Source,
    /// The link to open, as a guest. None makes one and waits for the guest.
    pub join: Option<Link>,
    /// Ask before picture and sound go out.
    pub ask: bool,
    /// Remove background noise from the own microphone, from the start of the call.
    pub remove_noise: bool,
}

/// Values of the running call, every five seconds.
pub struct Stats {
    pub height_out: i32,
    pub fps_out: u64,
    pub height_in: i32,
    pub fps_in: u64,
    pub kbit_out: u64,
    pub kbit_in: u64,
    pub quality: Quality,
    pub cause: Cause,
    /// Sound held back before it is played.
    pub audio_delay_ms: Option<u64>,
    pub picture_memory: Option<&'static str>,
}

/// Why less is sent than was chosen.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    #[default]
    None,
    Network,
    Computer,
}

impl Cause {
    pub fn word(self) -> &'static str {
        match self {
            Cause::None => "none",
            Cause::Network => "network",
            Cause::Computer => "computer",
        }
    }

    /// `narrowed` by the network, or else fewer than 80 % of the pictures came out of the encoder.
    fn of(narrowed: bool, encoded: u64, delivered: u64) -> Self {
        if narrowed {
            Cause::Network
        } else if encoded * 5 < delivered * 4 {
            Cause::Computer
        } else {
            Cause::None
        }
    }
}

/// Says when a cause has held long enough to be told: not before HOLD, and not twice in QUIET.
#[derive(Default)]
struct Limit {
    told: Cause,
    since: Option<(Cause, Instant)>,
    spoke: Option<Instant>,
}

impl Limit {
    const HOLD: Duration = Duration::from_secs(5);
    const QUIET: Duration = Duration::from_secs(60);

    fn tell(&mut self, cause: Cause, now: Instant) -> Option<Cause> {
        if self.since.is_none_or(|(c, _)| c != cause) {
            self.since = Some((cause, now));
        }
        let held = self.since.is_some_and(|(_, t)| now >= t + Self::HOLD);
        let quiet = self.spoke.is_none_or(|t| now >= t + Self::QUIET);
        if cause == self.told || !held || !quiet {
            return None;
        }
        self.told = cause;
        self.spoke = Some(now);
        Some(cause)
    }
}

/// Times the decoder was started anew, so that a broken one does not go on forever.
#[derive(Default)]
struct Restarts(Vec<Instant>);

impl Restarts {
    /// At most five in any minute.
    fn allow(&mut self, now: Instant) -> bool {
        self.0.retain(|&t| now < t + Duration::from_secs(60));
        let free = self.0.len() < 5;
        if free {
            self.0.push(now);
        }
        free
    }
}

/// What was counted at the last report, and the sums for the summary.
struct Reports {
    at: Instant,
    sent: u64,
    decoded: u64,
    delivered: u64,
    traffic: (u64, u64),
    limit: Limit,
    /// Sum and number of delay, of loss in each direction and of the delay of the sound.
    means: [(f64, u32); 4],
}

impl Reports {
    const EVERY: Duration = Duration::from_secs(5);

    fn new(traffic: (u64, u64), delivered: u64) -> Self {
        let (at, limit, means) = (Instant::now(), Limit::default(), Default::default());
        Reports { at, sent: 0, decoded: 0, delivered, traffic, limit, means }
    }

    fn mean(&self, which: usize) -> Option<f64> {
        let (sum, count) = self.means[which];
        (count > 0).then(|| sum / f64::from(count))
    }

    fn report(
        &mut self,
        (host, sender, receiver): (&Host, &impl Sending, &impl Receiving),
        (sent, delivered): (u64, u64),
        audio_delay_ms: Option<u64>,
    ) -> (Stats, Option<Cause>) {
        let now = Instant::now();
        let seconds = (now - self.at).as_secs_f64();
        let (received, traffic, quality) = (receiver.received(), host.traffic(), host.quality());
        let per_second = |count: u64| (count as f64 / seconds).round() as u64;
        let kbit = |bytes: u64| (bytes as f64 * 8.0 / 1000.0 / seconds).round() as u64;
        let cause = Cause::of(sender.narrowed(), sent - self.sent, delivered - self.delivered);
        let stats = Stats {
            height_out: sender.height(),
            fps_out: per_second(sent - self.sent),
            height_in: received.height,
            fps_in: per_second(received.pictures - self.decoded),
            kbit_out: kbit(traffic.0 - self.traffic.0),
            kbit_in: kbit(traffic.1 - self.traffic.1),
            quality,
            cause,
            audio_delay_ms,
            picture_memory: receiver.picture_memory(),
        };
        (self.at, self.sent, self.decoded) = (now, sent, received.pictures);
        (self.delivered, self.traffic) = (delivered, traffic);
        let values = [
            quality.rtt_ms.map(|v| v as f64),
            quality.loss_out.map(f64::from),
            quality.loss_in.map(f64::from),
            audio_delay_ms.map(|v| v as f64),
        ];
        for (mean, value) in self.means.iter_mut().zip(values) {
            if let Some(value) = value {
                *mean = (mean.0 + value, mean.1 + 1);
            }
        }
        (stats, self.limit.tell(cause, now))
    }
}

/// What a finished call came to.
pub struct Summary {
    pub reason: &'static str,
    pub seconds: f64,
    pub sent: u64,
    pub decoded: u64,
    pub width: i32,
    pub height: i32,
    pub audio_ms: u64,
    pub audio_peak: u16,
    pub kbit_out: f64,
    pub kbit_in: f64,
    pub report: Option<Report>,
    pub encoder: &'static str,
    pub decoder: &'static str,
    /// Means over the call, and how the guest was reached.
    pub rtt_ms: Option<f64>,
    pub loss_out: Option<f64>,
    pub loss_in: Option<f64>,
    pub audio_delay_ms: Option<f64>,
    pub path: Option<&'static str>,
}

/// How a call ended.
pub struct Outcome {
    /// None if nothing was ever sent.
    pub summary: Option<Summary>,
    /// Who or what ended it; None means here.
    pub end: Option<End>,
    /// A guest was there, accepted or not.
    pub rang: bool,
}

/// The sound of a running call: from the microphone to the encoder, and from the decoder through
/// the buffer to the speaker.
struct Sounds {
    ring: Arc<Mutex<Ring>>,
    jitter: Jitter,
    /// The delay wanted, in microseconds, read by the speaker.
    target: Arc<AtomicU64>,
    /// The sender's time minus the time of the stream, in nanoseconds; 0 until the guest told it.
    to_sender: Arc<AtomicI64>,
    sync: Arc<Mutex<LipSync>>,
    muted: Arc<AtomicBool>,
    remove_noise: Arc<AtomicBool>,
}

/// Delay between a sound handed to the speaker and it being heard.
const SPEAKER: Duration = Duration::from_millis(20);

impl Sounds {
    fn new() -> Self {
        Sounds {
            ring: Arc::default(),
            jitter: Jitter::default(),
            target: Arc::new(AtomicU64::new(30_000)),
            to_sender: Arc::default(),
            sync: Arc::default(),
            muted: Arc::default(),
            remove_noise: Arc::default(),
        }
    }

    /// What the decoder does with its sound.
    fn hear(&self) -> Hear {
        let (ring, to_sender) = (self.ring.clone(), self.to_sender.clone());
        Arc::new(move |sound, stream| {
            let time = stream.saturating_add_signed(to_sender.load(Relaxed));
            ring.lock().unwrap_or_else(|e| e.into_inner()).push(sound, time);
        })
    }

    /// A packet of sound arrived, sent at `captured` if the guest told the time.
    fn arrived(&mut self, stream: u64, captured: Option<u64>, now: Instant) {
        self.target.store(self.jitter.arrived(stream, now).as_micros() as u64, Relaxed);
        if let Some(captured) = captured {
            self.to_sender.store(captured as i64 - stream as i64, Relaxed);
        }
    }

    /// Opens microphone and speaker: the microphone into `microphone`, the speaker from the buffer.
    fn open(&self, audio: &dyn Audio, microphone: Option<Feed>, choice: &Choice) {
        let echo = Arc::new(Mutex::new(Echo::default()));
        let (heard, muted) = (echo.clone(), self.muted.clone());
        let (mut blocks, mut speech) = (Blocks::default(), Speech::new(self.remove_noise.clone()));
        // The lock is let go before a block is worked on: the speaker must not wait.
        let played = move || heard.lock().unwrap_or_else(|e| e.into_inner()).take();
        let record: Record = Box::new(move |sound| {
            let Some(microphone) = &microphone else { return };
            blocks.push(sound, |block| {
                while let Some(reference) = played() {
                    speech.heard(&reference);
                }
                speech.process(block);
                if muted.load(Relaxed) {
                    block.fill(0);
                }
                microphone(block);
            });
        });
        let (ring, target, to_sender, sync) =
            (self.ring.clone(), self.target.clone(), self.to_sender.clone(), self.sync.clone());
        let play: Play = Box::new(move |out| {
            let target = Duration::from_micros(target.load(Relaxed));
            let time = ring.lock().unwrap_or_else(|e| e.into_inner()).pull(out, target);
            echo.lock().unwrap_or_else(|e| e.into_inner()).played(out);
            if let Some(time) = time.filter(|_| to_sender.load(Relaxed) != 0) {
                let mut sync = sync.lock().unwrap_or_else(|e| e.into_inner());
                sync.heard((time / 1000) as i64, Instant::now() + SPEAKER);
            }
        });
        audio.start(record, play, choice.microphone.clone(), choice.speaker.clone());
    }

    /// The sound waiting to be played, in milliseconds.
    fn delay_ms(&self) -> u64 {
        let ring = self.ring.lock().unwrap_or_else(|e| e.into_inner());
        (ring.len() / MILLISECOND) as u64 + SPEAKER.as_millis() as u64
    }

    /// When a picture sent at `captured` is to be shown.
    fn due(&self, captured: Option<u64>, now: Instant) -> Instant {
        match captured {
            Some(captured) => {
                let sync = self.sync.lock().unwrap_or_else(|e| e.into_inner());
                sync.due((captured / 1000) as i64, now)
            }
            None => now,
        }
    }
}

/// Devices the person chose.
#[derive(Default)]
struct Choice {
    microphone: Option<String>,
    speaker: Option<String>,
}

/// Names the camera where it is the cause.
fn sender_failed(error: anyhow::Error, source: &Source) -> anyhow::Error {
    match source {
        Source::Camera(device) if error.is::<NoCamera>() => Trouble::Camera(device.clone()).into(),
        _ => error,
    }
}

/// Runs one call until someone ends it, a command ends it or a signal arrives.
pub fn run<P: Platform>(
    settings: &Settings,
    platform: &mut P,
    mail: (Commands, Mail),
    signal: &AtomicUsize,
    front: &mut dyn Front,
) -> Result<Outcome> {
    let (post, inbox) = mail;
    let mut sounds = platform.audio().map(|_| Sounds::new());
    if let Some(sounds) = &sounds {
        sounds.remove_noise.store(settings.remove_noise, Relaxed);
    }
    let mut host = match &settings.join {
        Some(link) => Host::join(link, &settings.addresses)?,
        None => Host::new(&settings.addresses, settings.port)?,
    };
    let mut receiver = platform.receiver(sounds.as_ref().map(Sounds::hear))?;
    let voice = if sounds.is_some() { Voice::Fed } else { Voice::Tone };
    let mut new_sender = |source: &Source| {
        let post = post.clone();
        let deliver = Box::new(move |kind, frame| {
            post.send(Message::Frame(kind, frame));
        });
        platform.sender(source, voice, settings.size, deliver)
    };
    let mut source = settings.source.clone();
    let mut camera_on = source != Source::Black;
    let mut sender = match new_sender(&source) {
        Ok(sender) => sender,
        Err(e) if settings.ask && e.is::<NoCamera>() => {
            if let Source::Camera(device) = &source {
                front.event(Event::CameraFailed(device));
            }
            camera_on = false;
            new_sender(&Source::Black)?
        }
        Err(e) => return Err(sender_failed(e, &source)),
    };
    if let Some(scout) = settings.scout.take() {
        host.open_ways(scout)?;
    }
    // Everything that needs a program or a new connection is open by now.
    let sandbox = platform.restrict();
    let audio = platform.audio();
    if settings.join.is_none() {
        let url = format!("{}#{}", settings.page, host.fragment());
        front.event(Event::Link { url: &url, sandbox, reach: host.reach() });
    } else if settings.ask {
        preview(&mut sender, &source, &mut camera_on, front)?;
        front.event(Event::Ready);
    } else {
        host.connect()?;
    }

    let mut choice = Choice::default();
    let mut gate = Gate::default();
    let mut restarts = Restarts::default();
    let mut connected: Option<(Snapshot, Instant)> = None;
    let mut rang = false;
    let mut first_frame = false;
    let mut sent = 0u64;
    let mut end = None;
    let mut stop = false;
    let mut estimate = None;
    let mut reports = Reports::new((0, 0), 0);
    // Pictures waiting for their sound.
    let mut held: VecDeque<(Instant, Frame, bool)> = VecDeque::new();
    while end.is_none() && !stop && signal.load(Relaxed) == 0 {
        // Whatever this round queues has to go out before the loop may sleep.
        let mut moved = false;
        let mut accept = false;
        for happening in host.drive()? {
            moved = true;
            match happening {
                Happening::Refused(reason) => front.event(Event::Refused(reason)),
                // The guest opened a new connection; the call goes on where it was.
                Happening::Connected if rang => {
                    front.event(Event::Connected { milliseconds: 0, code: host.code(), first: false });
                    gate.lost();
                    host.want_keyframe();
                    sender.keyframe();
                }
                Happening::Connected => {
                    rang = true;
                    let milliseconds = host.guest_since().map_or(0, |t| t.elapsed().as_millis() as u64);
                    front.event(Event::Connected { milliseconds, code: host.code(), first: true });
                    // A guest has accepted before it connected.
                    if settings.ask && settings.join.is_none() {
                        preview(&mut sender, &source, &mut camera_on, front)?;
                        front.event(Event::Ringing);
                    } else {
                        accept = true;
                    }
                }
                Happening::Media { kind: Kind::Audio, frame, contiguous, captured, .. } => {
                    // Before the call is accepted nothing of the guest is heard or seen.
                    if connected.is_some() {
                        if let Some(sounds) = &mut sounds {
                            sounds.arrived(frame.pts, captured, Instant::now());
                        }
                        receiver.push(Kind::Audio, frame, contiguous)
                    }
                }
                Happening::Media { kind: Kind::Video, frame, keyframe, contiguous, captured } => {
                    if connected.is_none() {
                        continue;
                    }
                    gate.round_trip = host.round_trip();
                    let (show, ask) = gate.check(keyframe, contiguous, Instant::now());
                    if ask {
                        host.want_keyframe();
                    }
                    if show {
                        let now = Instant::now();
                        let mut due = sounds.as_ref().map_or(now, |s| s.due(captured, now));
                        // Never before the one in front.
                        if let Some((before, ..)) = held.back() {
                            due = due.max(*before);
                        }
                        held.push_back((due, frame, contiguous));
                    }
                }
                Happening::Interrupted => front.event(Event::Interrupted),
                Happening::Resumed => front.event(Event::Resumed),
                Happening::KeyframeWanted => sender.ask_keyframe(),
                Happening::Damaged => {
                    gate.lost();
                    host.want_keyframe();
                }
                Happening::Estimate(kbit) => estimate = Some(kbit),
                Happening::Closed(how) => end = Some(how),
                Happening::Failed(trouble) => bail!(trouble),
                Happening::Expired => {
                    front.event(Event::Expired);
                    bail!(Trouble::Expired);
                }
            }
        }
        while let Some(message) = inbox.take() {
            moved = true;
            let command = match message {
                Message::Frame(kind, frame) => {
                    host.send(kind, &frame)?;
                    if kind == Kind::Video && connected.is_some() {
                        sent += 1;
                    }
                    continue;
                }
                Message::Command(command) => command,
            };
            match command {
                Command::Accept if settings.join.is_some() => host.connect()?,
                Command::Accept => accept |= rang && connected.is_none(),
                Command::HangUp => stop = true,
                Command::Microphone(on) => {
                    if let Some(sounds) = &sounds {
                        sounds.muted.store(!on, Relaxed);
                    }
                }
                Command::Camera(on) => {
                    camera_on = on;
                    let wanted = if on { source.clone() } else { Source::Black };
                    switch(&mut sender, wanted, &mut camera_on, front)?;
                }
                Command::RemoveNoise(on) => {
                    if let Some(sounds) = &sounds {
                        sounds.remove_noise.store(on, Relaxed);
                    }
                }
                Command::ChooseCamera(device) => {
                    source = Source::Camera(device);
                    if camera_on {
                        switch(&mut sender, source.clone(), &mut camera_on, front)?;
                    }
                }
                Command::ChooseMicrophone(node) => {
                    choice.microphone = node.clone();
                    if let Some(audio) = audio.filter(|_| connected.is_some()) {
                        audio.choose_microphone(node);
                    }
                }
                Command::ChooseSpeaker(node) => {
                    choice.speaker = node.clone();
                    if let Some(audio) = audio.filter(|_| connected.is_some()) {
                        audio.choose_speaker(node);
                    }
                }
            }
        }
        if accept && end.is_none() && !stop {
            sender.start().map_err(|e| sender_failed(e, &source))?;
            connected = Some((Snapshot::now(0, 0), Instant::now()));
            reports = Reports::new(host.traffic(), sender.delivered(0.0));
            if let (Some(audio), Some(sounds)) = (audio, &sounds) {
                sounds.open(audio, sender.microphone(), &choice);
            }
            gate.lost();
            if settings.ask {
                host.want_keyframe();
                front.event(Event::Accepted);
            }
        }
        // Pictures whose sound is due now.
        while held.front().is_some_and(|(due, ..)| *due <= Instant::now()) {
            if let Some((_, frame, contiguous)) = held.pop_front() {
                receiver.push(Kind::Video, frame, contiguous);
                moved = true;
            }
        }
        if let Some((_, at)) = connected.as_ref() {
            sender.adapt(estimate.take(), host.backlog(), host.quality().loss_out);
            if reports.at.elapsed() >= Reports::EVERY {
                let delivered = sender.delivered(at.elapsed().as_secs_f64());
                let delay = sounds.as_ref().map(Sounds::delay_ms);
                let (stats, advice) = reports.report((&host, &sender, &receiver), (sent, delivered), delay);
                front.event(Event::Stats(&stats));
                if let Some(cause) = advice {
                    front.event(Event::Advice(cause));
                }
            }
        }
        if let Some(e) = sender.error() {
            if settings.ask
                && e.is::<NoCamera>()
                && let Source::Camera(device) = &source
            {
                front.event(Event::CameraFailed(device));
                camera_on = false;
                sender.switch(Source::Black)?;
            } else {
                return Err(sender_failed(e, &source));
            }
        }
        // What the guest sends can upset the decoder; a fresh one carries on.
        if let Some(e) = receiver.error() {
            if !restarts.allow(Instant::now()) {
                bail!(Trouble::Decoder(e));
            }
            receiver.restart()?;
            gate.lost();
            host.want_keyframe();
        }
        if !first_frame && receiver.received().pictures > 0 {
            first_frame = true;
            let milliseconds = host.guest_since().map_or(0, |t| t.elapsed().as_millis() as u64);
            front.event(Event::FirstFrame { milliseconds });
        }
        if !moved {
            // Until the first picture is out of the decoder, look more often.
            // A guest without a camera never sends a picture.
            let starting = connected.as_ref().is_some_and(|(_, at)| at.elapsed() < Duration::from_secs(10));
            let limit = if starting && !first_frame { 10 } else { 500 };
            let mut limit = Duration::from_millis(limit);
            if let Some(wait) = sender.answer_keyframes() {
                limit = limit.min(wait);
            }
            if let Some((due, ..)) = held.front() {
                limit = limit.min(due.saturating_duration_since(Instant::now()));
            }
            host.wait(&inbox, limit)?;
        }
    }

    if let Some(audio) = audio {
        audio.stop();
    }
    let Some((from, at)) = connected else {
        host.hang_up();
        if end.is_some() && !rang {
            bail!(Trouble::LeftEarly);
        }
        return Ok(Outcome { summary: None, end, rang });
    };
    // Counted while the threads of the pipelines still exist.
    let received = receiver.received();
    let report = Report::new(&from, &Snapshot::now(sent, received.pictures));
    let elapsed = at.elapsed().as_secs_f64();
    // Without pictures there is no report; the counters are the same either way.
    let (seconds, sent, decoded) =
        report.as_ref().map_or((elapsed, sent, received.pictures), |r| (r.seconds, r.sent, r.shown));
    let (out_bytes, in_bytes) = host.traffic();
    let kbit = |bytes: u64| bytes as f64 * 8.0 / 1000.0 / seconds.max(0.001);
    host.hang_up();
    let summary = Summary {
        reason: match end {
            Some(End::Guest) => "guest",
            Some(End::Lost) => "lost",
            None if stop => "hangup",
            None => "signal",
        },
        seconds,
        sent,
        decoded,
        width: received.width,
        height: received.height,
        audio_ms: received.samples / 48,
        audio_peak: received.peak,
        kbit_out: kbit(out_bytes),
        kbit_in: kbit(in_bytes),
        report,
        encoder: sender.encoder(),
        decoder: receiver.decoder(),
        rtt_ms: reports.mean(0),
        loss_out: reports.mean(1),
        loss_in: reports.mean(2),
        audio_delay_ms: reports.mean(3),
        path: host.quality().path,
    };
    Ok(Outcome { summary: Some(summary), end, rang })
}

/// Shows the own picture before anything is sent; without the camera the call goes on.
fn preview(sender: &mut impl Sending, source: &Source, on: &mut bool, front: &mut dyn Front) -> Result<()> {
    if let Err(e) = sender.preview() {
        let Source::Camera(device) = source else { return Err(e) };
        front.event(Event::CameraFailed(device));
        *on = false;
        sender.switch(Source::Black)?;
    }
    Ok(())
}

/// Changes the source of the picture; a camera which cannot be opened leaves it off.
fn switch(sender: &mut impl Sending, source: Source, on: &mut bool, front: &mut dyn Front) -> Result<()> {
    match (sender.switch(source.clone()), source) {
        (Ok(()), _) => Ok(()),
        (Err(e), Source::Camera(device)) if e.is::<NoCamera>() => {
            *on = false;
            front.event(Event::CameraFailed(&device));
            Ok(())
        }
        (Err(e), _) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_decoder_is_not_restarted_forever() {
        let (mut restarts, t) = (Restarts::default(), Instant::now());
        assert!((0..5).all(|_| restarts.allow(t)));
        assert!(!restarts.allow(t + Duration::from_secs(59)));
        assert!(restarts.allow(t + Duration::from_secs(60)));
    }

    #[test]
    fn quality_names_a_cause_only_when_it_holds() {
        assert_eq!(Cause::of(true, 0, 150), Cause::Network);
        assert_eq!(Cause::of(false, 119, 150), Cause::Computer);
        assert_eq!(Cause::of(false, 120, 150), Cause::None);
        let (mut limit, t) = (Limit::default(), Instant::now());
        let at = |s| t + Duration::from_secs(s);
        assert_eq!(limit.tell(Cause::None, at(0)), None);
        assert_eq!(limit.tell(Cause::Network, at(5)), None);
        assert_eq!(limit.tell(Cause::Computer, at(9)), None);
        assert_eq!(limit.tell(Cause::Network, at(10)), None);
        assert_eq!(limit.tell(Cause::Network, at(15)), Some(Cause::Network));
        assert_eq!(limit.tell(Cause::Network, at(30)), None);
        assert_eq!(limit.tell(Cause::None, at(35)), None);
        assert_eq!(limit.tell(Cause::None, at(50)), None, "not twice in a minute");
        assert_eq!(limit.tell(Cause::None, at(75)), Some(Cause::None));
    }
}
