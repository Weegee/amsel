// SPDX-License-Identifier: GPL-3.0-or-later
//! One call from the link to the end. It knows nothing about the screen: what happens goes to a
//! `Front`, what the person wants comes in as a `Command`, and the device it runs on is a
//! `Platform`. The program for Linux and an app for Android use the same.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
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
use crate::meet::Line;
use crate::net::{Devices, End, Gate, Happening, Host, Inbox, Post, Quality, Reason};
use crate::pair::Standing;
use crate::playout::{Jitter, LipSync, MILLISECOND, Ring};
use crate::records;
use crate::speech::{Blocks, Echo, Speech};
use crate::trouble::{Doctor, Rule, Signs, Step, Timeline, Value};
use crate::ways::{Reach, Scout};

/// How long a guest waits for the answer to its report.
const REPORT_WAIT: Duration = Duration::from_secs(15);
/// The exchange of reports: the first one goes soon, so that a short call leaves something, then one
/// now and then, so that a call which breaks off does.
const SWAP_FIRST: Duration = Duration::from_secs(5);
const SWAP_EVERY: Duration = Duration::from_secs(30);
/// How long the last report may hold back hanging up.
const LAST_REPORT: Duration = Duration::from_millis(500);
/// How long the connection stays open after its last part, so that this can leave.
const LAST_LINGER: Duration = Duration::from_millis(200);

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
    /// Whether reports are exchanged with the other side and kept, see `Settings::exchange`.
    Exchange(bool),
    /// As a guest: sends this report to the other side.
    Report(Vec<u8>),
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
        /// Another program has the usual port, so a rule of a firewall for it does not hold here.
        port_taken: bool,
    },
    Refused(Reason),
    /// A guest is there. `code` is the check code of this connection; `first` is false after an
    /// interruption which needed a new connection.
    Connected {
        milliseconds: u64,
        code: &'a str,
        first: bool,
        /// Who has seen the address of this device by now; as a guest that is known only here.
        reach: Reach,
    },
    /// As a guest: the own picture is there, and the person has to accept before anything goes out.
    Ready,
    /// The person has to accept before anything goes out. `caller` is the name of a contact.
    Ringing {
        caller: Option<&'a str>,
    },
    Accepted,
    FirstFrame {
        milliseconds: u64,
    },
    Interrupted,
    Resumed,
    Stats(&'a Stats),
    /// A trouble was found, is being repaired, needs the person or is over.
    Trouble {
        rule: &'static Rule,
        step: Step,
    },
    /// The guest has sent its report, which belongs to the one of this call from now on.
    GuestReport,
    /// Which devices of the other side are on. A new connection starts with both until told.
    Theirs(Devices),
    /// As a guest: the other side has our report.
    ReportArrived,
    /// As a guest: no answer came to our report in time.
    ReportMissed,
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
    /// 0 takes the usual one, see `net::PORT`, or a free one if that is taken.
    pub port: u16,
    /// Looks for ways for a guest from outside; taken by the call.
    pub scout: RefCell<Option<Scout>>,
    /// The way to the meeting place, if public servers may be asked; taken by the call.
    pub meet: RefCell<Option<Line>>,
    pub size: i32,
    /// The camera, the test picture or nothing.
    pub source: Source,
    /// The link to open, as a guest. None makes one and waits for the guest.
    pub join: Option<Link>,
    /// Who may call with an invitation of their own; taken by the call.
    pub contacts: RefCell<Vec<Standing>>,
    /// Ask before picture and sound go out.
    pub ask: bool,
    /// Remove background noise from the own microphone, from the start of the call.
    pub remove_noise: bool,
    /// The last minutes of the call, for a report.
    pub timeline: Arc<Mutex<Timeline>>,
    /// Where the reports of both sides are kept, see `records`.
    pub records: Option<PathBuf>,
    /// Whether this side exchanges them: sends its own by itself and keeps both. Off sends and
    /// keeps nothing by itself.
    pub exchange: bool,
    /// The version of the program or app, named in its reports.
    pub version: String,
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

impl Stats {
    /// The values the rules and the timeline know.
    fn signs(&self, signs: &mut Signs) {
        let quality = &self.quality;
        let known = [
            ("height_out", Some(f64::from(self.height_out))),
            ("fps_out", Some(self.fps_out as f64)),
            ("height_in", Some(f64::from(self.height_in))),
            ("fps_in", Some(self.fps_in as f64)),
            ("kbit_out", Some(self.kbit_out as f64)),
            ("kbit_in", Some(self.kbit_in as f64)),
            ("rtt_ms", quality.rtt_ms.map(|v| v as f64)),
            ("loss_out", quality.loss_out.map(f64::from)),
            ("loss_in", quality.loss_in.map(f64::from)),
            ("estimate_kbit", quality.estimate_kbit.map(f64::from)),
            ("refused", Some(quality.refused as f64)),
            ("audio_delay_ms", self.audio_delay_ms.map(|v| v as f64)),
        ];
        signs.extend(known.into_iter().filter_map(|(name, value)| Some((name, Value::Number(value?)))));
        signs.insert("limited_by", Value::Word(self.cause.word()));
        if let Some(way) = quality.path {
            signs.insert("way", Value::Word(way));
        }
        if let Some(interface) = quality.interface {
            signs.insert("interface", Value::Word(interface));
        }
    }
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
    /// Pictures of the guest which had arrived.
    arrived: u64,
    /// Sum and number of delay, of loss in each direction and of the delay of the sound.
    means: [(f64, u32); 4],
}

impl Reports {
    const EVERY: Duration = Duration::from_secs(5);

    fn new(traffic: (u64, u64), delivered: u64) -> Self {
        let (at, means) = (Instant::now(), Default::default());
        Reports { at, sent: 0, decoded: 0, delivered, traffic, arrived: 0, means }
    }

    fn mean(&self, which: usize) -> Option<f64> {
        let (sum, count) = self.means[which];
        (count > 0).then(|| sum / f64::from(count))
    }

    fn report(
        &mut self,
        (host, sender, receiver): (&Host, &impl Sending, &impl Receiving),
        (sent, delivered, arrived): (u64, u64, u64),
        audio_delay_ms: Option<u64>,
    ) -> (Stats, Signs) {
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
        // A picture or two may be on their way at any moment.
        let stuck = |came: u64, went: u64, went_before: u64| went == went_before && came > 5;
        let flow = |stuck| Value::Word(if stuck { "stuck" } else { "moving" });
        let mut signs = Signs::from([
            ("picture_out", flow(stuck(delivered - self.delivered, sent, self.sent))),
            ("picture_in", flow(stuck(arrived - self.arrived, received.pictures, self.decoded))),
        ]);
        stats.signs(&mut signs);
        (self.at, self.sent, self.decoded) = (now, sent, received.pictures);
        (self.delivered, self.traffic, self.arrived) = (delivered, traffic, arrived);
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
        (stats, signs)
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
    pub interface: Option<&'static str>,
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
    /// Whether the microphone has ever given anything but zeros.
    heard: Arc<AtomicBool>,
    /// What `speech::Faults` says about the own sound.
    echo: Arc<AtomicBool>,
    overdriven: Arc<AtomicBool>,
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
            heard: Arc::default(),
            echo: Arc::default(),
            overdriven: Arc::default(),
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
        let any = self.heard.clone();
        let (echoes, overdriven) = (self.echo.clone(), self.overdriven.clone());
        let record: Record = Box::new(move |sound| {
            let Some(microphone) = &microphone else { return };
            if !any.load(Relaxed) && sound.iter().any(|&s| s != 0) {
                any.store(true, Relaxed);
            }
            blocks.push(sound, |block| {
                while let Some(reference) = played() {
                    speech.heard(&reference);
                }
                speech.process(block);
                overdriven.store(speech.faults().overdriven, Relaxed);
                echoes.store(speech.faults().echo, Relaxed);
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

    fn microphone(&self) -> &'static str {
        match (self.muted.load(Relaxed), self.heard.load(Relaxed)) {
            (true, _) => "off",
            (false, true) => "on",
            (false, false) => "silent",
        }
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

/// How a guest from outside can come in, for the report.
fn ways(reach: Reach) -> Vec<(&'static str, Value)> {
    let mut known =
        vec![("router", Value::Word(reach.router.unwrap_or("none"))), ("stun", Value::Flag(reach.stun))];
    if reach.relay.or(reach.turn).is_some() {
        let silent = reach.relay == Some(false) || reach.turn == Some(false);
        known.push(("server", Value::Word(if silent { "silent" } else { "up" })));
    }
    known
}

/// The exchange of reports of one call, see `records`.
struct Swap<'a> {
    folder: Option<&'a Path>,
    on: bool,
    /// Picture and sound have gone out, so there is a call to keep.
    begun: bool,
    version: &'a str,
    record: Option<records::Record>,
    due: Option<Instant>,
    /// The other side takes part: as a guest because it has said so, as the host because a report
    /// has come by itself.
    partner: bool,
    /// As the host: the guest still has to hear that reports are taken.
    say: bool,
}

impl<'a> Swap<'a> {
    fn new(settings: &'a Settings) -> Self {
        Swap {
            folder: settings.records.as_deref(),
            on: settings.exchange,
            begun: false,
            version: &settings.version,
            record: None,
            due: None,
            partner: false,
            say: false,
        }
    }

    /// Picture and sound go out from now on, over a connection which may be a new one.
    fn begin(&mut self, as_host: bool) {
        self.begun = true;
        self.say = as_host;
        self.due.get_or_insert_with(|| Instant::now() + SWAP_FIRST);
    }

    /// A new connection stands: whoever is there now has to hear it again.
    fn renewed(&mut self, as_host: bool) {
        self.say = as_host && self.begun;
    }

    fn takes_part(&self) -> bool {
        self.on && self.folder.is_some()
    }

    fn send(&self, host: &mut Host, timeline: &Mutex<Timeline>) {
        if !self.takes_part() || !self.partner {
            return;
        }
        let report = timeline.lock().unwrap_or_else(|e| e.into_inner()).own_report(self.version);
        host.send_report(report.to_string().as_bytes(), true);
    }

    /// Writes what is known of both sides over the record of this call.
    fn keep(&mut self, timeline: &Mutex<Timeline>) {
        let Some(folder) = self.folder.filter(|_| self.on && self.begun) else { return };
        let timeline = timeline.lock().unwrap_or_else(|e| e.into_inner());
        let Some(call) = timeline.call() else { return };
        let record = self.record.get_or_insert_with(|| records::Record::new(folder, call));
        // A record which cannot be written is no reason to disturb the call.
        let _ = record.write(&timeline.report(self.version));
    }

    /// What is due now. A guest sends by its own clock, the host answers each report.
    fn tick(&mut self, host: &mut Host, timeline: &Mutex<Timeline>, as_guest: bool) {
        if self.say && self.takes_part() && host.collect() {
            self.say = false;
        }
        if self.due.is_some_and(|due| due <= Instant::now()) && (!as_guest || self.partner) {
            self.due = Some(Instant::now() + SWAP_EVERY);
            if as_guest {
                self.send(host, timeline);
            }
            self.keep(timeline);
        }
    }

    /// How long the call may sleep until something is due.
    fn wait(&self, as_guest: bool) -> Option<Duration> {
        let due = self.due.filter(|_| !as_guest || self.partner)?;
        Some(due.saturating_duration_since(Instant::now()))
    }

    /// The last report before this side hangs up: without the pauses between its parts, and with a
    /// moment to leave.
    fn last(&self, host: &mut Host, timeline: &Mutex<Timeline>, inbox: &Mail) -> Result<()> {
        if !self.takes_part() || !self.partner {
            return Ok(());
        }
        let until = Instant::now() + LAST_REPORT;
        // One still on its way goes first, or the newest would be refused.
        host.hurry_report();
        host.drive()?;
        while host.report_waits() && Instant::now() < until {
            host.wait(inbox, Duration::from_millis(20))?;
            host.drive()?;
        }
        self.send(host, timeline);
        host.hurry_report();
        host.drive()?;
        let mut left = None;
        while Instant::now() < until
            && (host.report_waits() || left.get_or_insert_with(Instant::now).elapsed() < LAST_LINGER)
        {
            host.wait(inbox, Duration::from_millis(20))?;
            host.drive()?;
        }
        Ok(())
    }
}

/// Watches a call: what is known now, what follows from it and what is remembered of it.
struct Watch<'a> {
    doctor: Doctor,
    signs: Signs,
    began: Instant,
    judged: Instant,
    timeline: &'a Mutex<Timeline>,
}

impl<'a> Watch<'a> {
    fn new(timeline: &'a Mutex<Timeline>) -> Self {
        let now = Instant::now();
        // The program's own window never stops the camera, so its picture counts as seen.
        let signs = Signs::from([("path", Value::Word("unheard")), ("visible", Value::Flag(true))]);
        Watch { doctor: Doctor::default(), signs, began: now, judged: now, timeline }
    }

    fn timeline(&self) -> std::sync::MutexGuard<'a, Timeline> {
        self.timeline.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sound of this device: what is wrong with it and with the chosen devices.
    fn sound(&mut self, sounds: Option<&Sounds>, audio: &dyn Audio, choice: &Choice) {
        if audio.lost() {
            self.set("sound_system", "lost");
        }
        for (name, node, microphone) in
            [("microphone_choice", &choice.microphone, true), ("speaker_choice", &choice.speaker, false)]
        {
            if let Some(node) = node {
                self.set(name, if audio.gone(node, microphone) { "gone" } else { "ok" });
            } else {
                self.signs.remove(name);
            }
        }
        if let Some(sounds) = sounds {
            let muted = sounds.muted.load(Relaxed);
            // Nobody hears a muted microphone.
            self.flag("echo", !muted && sounds.echo.load(Relaxed));
            self.flag("overdriven", !muted && sounds.overdriven.load(Relaxed));
        }
    }

    fn flag(&mut self, name: &'static str, on: bool) {
        let value = Value::Flag(on);
        // What was never wrong needs no word in the report.
        if self.signs.insert(name, value).map_or(on, |before| before != value) {
            self.timeline().note(&[(name, value)]);
        }
    }

    /// Something happened: remember it if it is new.
    fn set(&mut self, name: &'static str, word: &'static str) {
        let value = Value::Word(word);
        if self.signs.insert(name, value) != Some(value) {
            self.timeline().note(&[(name, value)]);
        }
    }

    /// While the connection is down every second counts.
    fn due(&self) -> bool {
        let down = self.signs.get("path") == Some(&Value::Word("down"));
        self.judged.elapsed() >= if down { Duration::from_secs(1) } else { Reports::EVERY }
    }

    /// Tells every step and gives the attempts which are to be made now.
    fn judge(&mut self, front: &mut dyn Front) -> Vec<&'static str> {
        self.judged = Instant::now();
        let mut attempts = Vec::new();
        for (rule, step) in self.doctor.judge(self.began.elapsed(), &self.signs) {
            self.timeline().step(rule, step);
            front.event(Event::Trouble { rule, step });
            if let Step::Try(what) = step {
                attempts.push(what);
            }
        }
        attempts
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
        None if settings.port == 0 => Host::usual(&settings.addresses)?,
        None => Host::new(&settings.addresses, settings.port)?,
    };
    host.admit(settings.contacts.take());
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
    if let Some(line) = settings.meet.take() {
        host.meet(line);
    }
    // Everything that needs a program or a new connection is open by now.
    let sandbox = platform.restrict();
    let audio = platform.audio();
    if settings.join.is_none() {
        let url = format!("{}#{}", settings.page, host.fragment());
        let port_taken = settings.port == 0 && !host.is_usual();
        front.event(Event::Link { url: &url, sandbox, reach: host.reach(), port_taken });
    } else if settings.ask {
        preview(&mut sender, &source, &mut camera_on, front)?;
        front.event(Event::Ready);
    } else {
        host.connect()?;
    }

    let mut watch = Watch::new(&settings.timeline);
    watch.timeline().note(&ways(host.reach()));
    if settings.join.is_some() {
        watch.timeline().join();
        // A guest does not wait for one.
        watch.set("path", "waiting");
    }
    watch.set("camera", if camera_on { "on" } else { "off" });
    let mut arrived = 0u64;
    let mut reported: Option<Instant> = None;
    // As a guest: when the report went out and the answer is still missing.
    let mut sent_report: Option<Instant> = None;
    let mut swap = Swap::new(settings);
    let mut swapped: Option<Instant> = None;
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
        if let Some(at) = sent_report
            && at.elapsed() >= REPORT_WAIT
        {
            sent_report = None;
            front.event(Event::ReportMissed);
        }
        // Whatever this round queues has to go out before the loop may sleep.
        let mut moved = false;
        let mut accept = false;
        for happening in host.drive()? {
            moved = true;
            match happening {
                Happening::Refused(reason) => {
                    watch.timeline().note(&[("reason", Value::Word(reason.word()))]);
                    // Only the agreement with the one real guest is a trouble; it cannot begin then.
                    if reason == Reason::Unconfirmed && !rang {
                        watch.set("keys", "refused");
                        watch.judge(front);
                    }
                    front.event(Event::Refused(reason));
                }
                // The guest opened a new connection; the call goes on where it was.
                Happening::Connected if rang => {
                    watch.set("path", "up");
                    watch.timeline().connected(host.name());
                    watch.timeline().note(&ways(host.reach()));
                    front.event(Event::Connected {
                        milliseconds: 0,
                        code: host.code(),
                        first: false,
                        reach: host.reach(),
                    });
                    gate.lost();
                    host.want_keyframe();
                    sender.keyframe();
                }
                Happening::Connected => {
                    swap.renewed(settings.join.is_none());
                    rang = true;
                    watch.signs.remove("keys");
                    watch.set("path", "up");
                    watch.timeline().connected(host.name());
                    watch.timeline().note(&ways(host.reach()));
                    let milliseconds = host.guest_since().map_or(0, |t| t.elapsed().as_millis() as u64);
                    front.event(Event::Connected {
                        milliseconds,
                        code: host.code(),
                        first: true,
                        reach: host.reach(),
                    });
                    // A guest has accepted before it connected.
                    if settings.ask && settings.join.is_none() {
                        preview(&mut sender, &source, &mut camera_on, front)?;
                        front.event(Event::Ringing { caller: host.caller() });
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
                    arrived += 1;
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
                Happening::Interrupted => {
                    watch.set("path", "down");
                    front.event(Event::Interrupted);
                }
                Happening::Resumed => {
                    watch.set("path", "up");
                    front.event(Event::Resumed);
                    watch.judge(front);
                }
                Happening::Theirs(devices) => front.event(Event::Theirs(devices)),
                Happening::KeyframeWanted => sender.ask_keyframe(),
                Happening::Damaged => {
                    gate.lost();
                    host.want_keyframe();
                }
                Happening::Estimate(kbit) => estimate = Some(kbit),
                // One in five seconds is enough, so that nobody can flood the person with them.
                Happening::Report { text, by_itself: false } => {
                    let early = reported.is_some_and(|at| at.elapsed() < Duration::from_secs(5));
                    if !early && watch.timeline().other_sent(&text) {
                        reported = Some(Instant::now());
                        host.report_arrived();
                        front.event(Event::GuestReport);
                    }
                }
                // Part of the exchange: nothing is told, and nothing is taken without it.
                Happening::Report { text, by_itself: true } => {
                    let early = swapped.is_some_and(|at| at.elapsed() < Duration::from_millis(400));
                    if swap.takes_part() && !early && watch.timeline().other_sent(&text) {
                        swapped = Some(Instant::now());
                        if settings.join.is_none() {
                            swap.partner = true;
                            swap.send(&mut host, &settings.timeline);
                        }
                        swap.keep(&settings.timeline);
                    }
                }
                Happening::Collects => {
                    if !swap.partner {
                        swap.partner = true;
                        swap.due = Some(Instant::now() + SWAP_FIRST);
                    }
                }
                Happening::ReportArrived => {
                    if sent_report.take().is_some() {
                        front.event(Event::ReportArrived);
                    }
                }
                // Only told while two people become contacts.
                Happening::Contact(_) => {}
                Happening::Closed(how) => {
                    if how == End::Lost {
                        watch.set("path", "lost");
                        watch.judge(front);
                    }
                    end = Some(how);
                }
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
                Command::Exchange(on) => swap.on = on,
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
                Command::Report(text) => {
                    if sent_report.is_none() {
                        if host.send_report(&text, false) {
                            sent_report = Some(Instant::now());
                        } else {
                            front.event(Event::ReportMissed);
                        }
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
            swap.begin(settings.join.is_none());
            if settings.ask {
                host.want_keyframe();
                front.event(Event::Accepted);
            }
        }
        if connected.is_some() {
            swap.tick(&mut host, &settings.timeline, settings.join.is_some());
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
                let counted = (sent, delivered, arrived);
                let (stats, signs) = reports.report((&host, &sender, &receiver), counted, delay);
                front.event(Event::Stats(&stats));
                let values: Vec<_> = signs.iter().map(|(name, value)| (*name, *value)).collect();
                watch.timeline().note(&values);
                // Values which are not known any more must not stay.
                watch.signs.retain(|name, _| {
                    const KEPT: [&str; 11] = [
                        "path",
                        "camera",
                        "microphone",
                        "vpn",
                        "network",
                        "visible",
                        "sound_system",
                        "microphone_choice",
                        "speaker_choice",
                        "echo",
                        "overdriven",
                    ];
                    KEPT.contains(name)
                });
                watch.signs.extend(signs);
            }
            let sight = sender.sight().unwrap_or("on");
            watch.set("camera", if camera_on { sight } else { "off" });
            if let Some(sounds) = &sounds {
                watch.set("microphone", sounds.microphone());
            }
        } else if host.reached() && watch.signs.get("path") == Some(&Value::Word("unheard")) {
            watch.set("path", "waiting");
        }
        if watch.due() {
            if let Some(audio) = audio {
                let running = sounds.as_ref().filter(|_| connected.is_some());
                watch.sound(running, audio, &choice);
            }
            watch.set("vpn", host.vpn().word());
            // A guest finds its way anew by itself.
            if settings.join.is_none()
                && let Some(moved) = host.moved()
            {
                watch.set("network", if moved { "changed" } else { "same" });
            }
            for what in watch.judge(front) {
                moved = true;
                match what {
                    "keyframe" => sender.keyframe(),
                    "reopen-camera" if camera_on => {
                        switch(&mut sender, source.clone(), &mut camera_on, front)?;
                    }
                    "ask-keyframe" => {
                        gate.lost();
                        host.want_keyframe();
                    }
                    "restart-picture" => {
                        receiver.restart()?;
                        gate.lost();
                        host.want_keyframe();
                    }
                    // Waiting for the guest is all there is to do.
                    _ => {}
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
            watch.timeline().note(&[("do", Value::Word("restart-picture"))]);
            if !restarts.allow(Instant::now()) {
                watch.set("decoder", "failed");
                watch.judge(front);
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
        if connected.is_some() {
            let microphone = sounds.as_ref().is_none_or(|sounds| !sounds.muted.load(Relaxed));
            host.tell_devices(Devices { microphone, camera: camera_on });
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
            if let Some(wait) = swap.wait(settings.join.is_some()) {
                limit = limit.min(wait);
            }
            if let Some(at) = sent_report {
                limit = limit.min(REPORT_WAIT.saturating_sub(at.elapsed()));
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
    let reason = match end {
        Some(End::Guest) => "guest",
        Some(End::Lost) => "lost",
        None if stop => "hangup",
        None => "signal",
    };
    let (encoder, decoder) = (sender.encoder(), receiver.decoder());
    watch.timeline().note(&[
        ("reason", Value::Word(reason)),
        ("encoder", Value::Word(encoder)),
        ("decoder", Value::Word(decoder)),
    ]);
    let kbit = |bytes: u64| bytes as f64 * 8.0 / 1000.0 / seconds.max(0.001);
    // Only an end of this side leaves a connection the last report could still go over.
    if end.is_none() {
        // A failure here must not turn the end of a call into an error.
        let _ = swap.last(&mut host, &settings.timeline, &inbox);
    }
    swap.keep(&settings.timeline);
    host.hang_up();
    let summary = Summary {
        reason,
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
        encoder,
        decoder,
        rtt_ms: reports.mean(0),
        loss_out: reports.mean(1),
        loss_in: reports.mean(2),
        audio_delay_ms: reports.mean(3),
        path: host.quality().path,
        interface: host.quality().interface,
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
    use crate::place::Vpn;

    #[test]
    fn the_decoder_is_not_restarted_forever() {
        let (mut restarts, t) = (Restarts::default(), Instant::now());
        assert!((0..5).all(|_| restarts.allow(t)));
        assert!(!restarts.allow(t + Duration::from_secs(59)));
        assert!(restarts.allow(t + Duration::from_secs(60)));
    }

    #[test]
    fn the_report_holds_the_ways_for_a_guest_from_outside() {
        let mut timeline = Timeline::default();
        let reach = Reach { router: Some("upnp"), turn: Some(false), stun: true, ..Reach::default() };
        timeline.note(&ways(reach));
        timeline.note(&ways(Reach { router: Some("pcp"), relay: Some(true), ..Reach::default() }));
        timeline.note(&ways(Reach::default()));
        timeline.note(&[("way", Value::Word("relay"))]);
        // What the packets leave through and what a VPN does, as words alone.
        for kind in ["wlan", "lan", "mobile", "tunnel", "other"] {
            timeline.note(&[("interface", Value::Word(kind))]);
        }
        for vpn in [Vpn::Off, Vpn::On, Vpn::Closed] {
            timeline.note(&[("vpn", Value::Word(vpn.word())), ("network", Value::Word("changed"))]);
        }
        let report = timeline.report("1");
        let entry = |n: usize| {
            let mut entry = report["timeline"][n].clone();
            entry.as_object_mut().unwrap().remove("at");
            entry
        };
        assert_eq!(entry(0), serde_json::json!({ "router": "upnp", "stun": true, "server": "silent" }));
        assert_eq!(entry(1), serde_json::json!({ "router": "pcp", "stun": false, "server": "up" }));
        assert_eq!(entry(2), serde_json::json!({ "router": "none", "stun": false }));
        assert_eq!(entry(3), serde_json::json!({ "way": "relay" }));
        assert_eq!(entry(7), serde_json::json!({ "interface": "tunnel" }));
        assert_eq!(entry(11), serde_json::json!({ "vpn": "closed", "network": "changed" }));
    }

    #[test]
    fn a_cause_is_named() {
        assert_eq!(Cause::of(true, 0, 150), Cause::Network);
        assert_eq!(Cause::of(false, 119, 150), Cause::Computer);
        assert_eq!(Cause::of(false, 120, 150), Cause::None);
    }

    use crate::media::Received;

    /// Counters as a sender and a receiver would have them.
    struct Counted {
        pictures: u64,
    }

    impl Sending for Counted {
        fn microphone(&self) -> Option<Feed> {
            None
        }
        fn preview(&mut self) -> Result<()> {
            Ok(())
        }
        fn start(&mut self) -> Result<()> {
            Ok(())
        }
        fn switch(&mut self, _: Source) -> Result<()> {
            Ok(())
        }
        fn keyframe(&self) {}
        fn ask_keyframe(&mut self) {}
        fn answer_keyframes(&mut self) -> Option<Duration> {
            None
        }
        fn adapt(&mut self, _: Option<u32>, _: Duration, _: Option<f32>) {}
        fn height(&self) -> i32 {
            720
        }
        fn narrowed(&self) -> bool {
            false
        }
        fn delivered(&self, _: f64) -> u64 {
            0
        }
        fn encoder(&self) -> &'static str {
            "x264enc"
        }
        fn error(&self) -> Option<anyhow::Error> {
            None
        }
    }

    impl Receiving for Counted {
        fn push(&self, _: Kind, _: Frame, _: bool) {}
        fn received(&self) -> Received {
            Received { pictures: self.pictures, width: 1280, height: 720, samples: 0, peak: 0 }
        }
        fn restart(&mut self) -> Result<()> {
            Ok(())
        }
        fn picture_memory(&self) -> Option<&'static str> {
            None
        }
        fn decoder(&self) -> &'static str {
            "avdec_h264"
        }
        fn error(&self) -> Option<String> {
            None
        }
    }

    /// What the rules make of the counters, five seconds after five seconds: the camera delivers
    /// `delivered` pictures, `sent` of them leave the encoder, `arrived` come and `shown` are decoded.
    fn found(delivered: u64, sent: u64, arrived: u64, shown: u64) -> Vec<(&'static str, Step)> {
        let host = Host::new(&["127.0.0.1".parse().unwrap()], 0).unwrap();
        let mut reports = Reports::new((0, 0), 0);
        let mut doctor = Doctor::default();
        let mut steps = Vec::new();
        for n in 1..=12 {
            reports.at = Instant::now() - Reports::EVERY;
            let side = Counted { pictures: shown * n };
            let (_, mut signs) =
                reports.report((&host, &side, &side), (sent * n, delivered * n, arrived * n), None);
            signs.insert("path", Value::Word("up"));
            let judged = doctor.judge(Reports::EVERY * n as u32, &signs);
            steps.extend(judged.into_iter().map(|(rule, step)| (rule.id.as_str(), step)));
        }
        steps
    }

    #[test]
    fn counters_which_stand_still_become_troubles() {
        assert_eq!(found(150, 150, 150, 150), []);
        assert_eq!(found(0, 0, 0, 0), [], "no camera on either side");
        let mut stopped = found(150, 0, 150, 150);
        stopped.retain(|(id, _)| *id == "encoder-stuck");
        assert_eq!(
            stopped,
            [
                ("encoder-stuck", Step::Found),
                ("encoder-stuck", Step::Try("keyframe")),
                ("encoder-stuck", Step::Try("reopen-camera")),
                ("encoder-stuck", Step::Try("reopen-camera")),
                ("encoder-stuck", Step::Advise),
            ]
        );
        let stuck = found(150, 150, 150, 0);
        assert_eq!(
            stuck[..2],
            [("picture-stuck", Step::Found), ("picture-stuck", Step::Try("ask-keyframe"))]
        );
        assert_eq!(stuck.last(), Some(&("picture-stuck", Step::Advise)));
        let busy = found(150, 60, 150, 150);
        assert_eq!(busy, [("device-busy", Step::Found), ("device-busy", Step::Advise)]);
    }
}
