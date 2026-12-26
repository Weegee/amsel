// SPDX-License-Identifier: GPL-3.0-or-later
//! Amsel: one-to-one voice and video calls by link.

mod keys;
mod link;
mod measure;
mod media;
mod net;
mod sandbox;
mod sframe;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gettextrs::{LocaleCategory, gettext, pgettext};
use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};

use crate::measure::{Report, Snapshot};
use crate::media::{Kind, Receiver, Sender, Source};
use crate::net::{End, Gate, Happening, Host, Reason, mailbox};

const PROG: &str = "amsel";

/// Replaces `{}` in a translated text, one argument after the other.
fn fill(text: String, args: &[&str]) -> String {
    args.iter().fold(text, |t, a| t.replacen("{}", a, 1))
}

/// Writes one line of results. A closed pipe ends silently.
fn out(line: &str) {
    let _ = writeln!(std::io::stdout(), "{line}");
}

fn note(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

struct Style {
    bold: &'static str,
    code: &'static str,
    bad: &'static str,
    off: &'static str,
}

fn style(terminal: bool) -> Style {
    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let dumb = std::env::var_os("TERM").is_none_or(|t| t == "dumb");
    if !set("NO_COLOR") && (set("FORCE_COLOR") || (terminal && !dumb)) {
        Style { bold: "\x1b[1m", code: "\x1b[36m", bad: "\x1b[31m", off: "\x1b[0m" }
    } else {
        Style { bold: "", code: "", bad: "", off: "" }
    }
}

fn complain(what: &str, help: &str) {
    let s = style(std::io::stderr().is_terminal());
    note(&format!("{PROG}: {}{}{} {what}", s.bad, gettext("error:"), s.off));
    if !help.is_empty() {
        note(help);
    }
}

#[derive(Debug)]
struct Options {
    page: String,
    addresses: Vec<IpAddr>,
    port: u16,
    size: i32,
    camera: Option<String>,
    software: bool,
    json: bool,
    stats: bool,
}

#[derive(Debug)]
enum Task {
    Call(Options),
    /// No command at all: the short help.
    Nothing,
    Help,
    Version,
}

/// Cuts off everything from the first “#” on: it may be the secret of a link.
fn without_secret(text: &str) -> String {
    match text.split_once('#') {
        Some((before, _)) => format!("{before}#…"),
        None => text.to_string(),
    }
}

/// A process image on disk would hold the keys of the call.
fn no_core_dump() {
    // One byte, not zero: a limit of 0 does not stop a crash handler named in core_pattern, a
    // limit of exactly 1 does (fs/coredump.c), and no file fits into one byte either.
    let one = Rlimit { current: Some(1), maximum: Some(1) };
    // With a hard limit of 0, as some build machines and services set it, the limit cannot be
    // raised to 1. Then the process is marked as not to be dumped at all. Only then: the desktop
    // cannot look into such a process, which some of its services need.
    if setrlimit(Resource::Core, one).is_err() {
        let _ = set_dumpable_behavior(DumpableBehavior::NotDumpable);
    }
}

/// Says in the user's language what `lexopt` refused.
fn refused(error: lexopt::Error) -> String {
    use lexopt::Error::*;
    match error {
        MissingValue { option: Some(option) } => fill(gettext("The option “{}” needs a value."), &[&option]),
        UnexpectedOption(option) => fill(gettext("There is no option “{}”."), &[&option]),
        UnexpectedArgument(value) => {
            fill(gettext("The argument “{}” is one too many."), &[&without_secret(&value.to_string_lossy())])
        }
        UnexpectedValue { option, .. } => fill(gettext("The option “{}” takes no value."), &[&option]),
        NonUnicodeValue(value) => {
            fill(gettext("“{}” is not readable text."), &[&without_secret(&value.to_string_lossy())])
        }
        other => fill(gettext("The options cannot be read: {}"), &[&without_secret(&other.to_string())]),
    }
}

fn arguments(args: impl IntoIterator<Item = OsString>) -> Result<Task, String> {
    use lexopt::prelude::*;
    let mut o = Options {
        page: String::new(),
        addresses: Vec::new(),
        port: 0,
        size: 720,
        camera: None,
        software: false,
        json: false,
        stats: false,
    };
    let mut call = false;
    let mut parser = lexopt::Parser::from_args(args);
    let value = |parser: &mut lexopt::Parser| parser.value().and_then(|v| v.string()).map_err(refused);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('p') | Long("page") => {
                let page = value(&mut parser)?;
                let web = page.starts_with("http://") || page.starts_with("https://");
                if !web || page.contains('#') || page.contains(char::is_whitespace) {
                    let text = gettext("--page needs an http:// or https:// address without “#”, not “{}”.");
                    return Err(fill(text, &[&without_secret(&page)]));
                }
                o.page = page;
            }
            Short('a') | Long("address") => {
                let text = value(&mut parser)?;
                match text.parse::<IpAddr>() {
                    Ok(address) if !address.is_unspecified() => o.addresses.push(address),
                    _ => {
                        let what = gettext("--address needs an IP address, not “{}”.");
                        return Err(fill(what, &[&without_secret(&text)]));
                    }
                }
            }
            Short('P') | Long("port") => {
                let text = value(&mut parser)?;
                match text.parse() {
                    Ok(port @ 1024..) => o.port = port,
                    _ => {
                        let what = gettext("--port needs a number from 1024 to 65535, not “{}”.");
                        return Err(fill(what, &[&without_secret(&text)]));
                    }
                }
            }
            Short('s') | Long("size") => {
                let text = value(&mut parser)?;
                match text.as_str() {
                    "540" => o.size = 540,
                    "720" => o.size = 720,
                    _ => {
                        return Err(fill(
                            gettext("--size needs 540 or 720, not “{}”."),
                            &[&without_secret(&text)],
                        ));
                    }
                }
            }
            Short('c') | Long("camera") => o.camera = Some(value(&mut parser)?),
            Long("software") => o.software = true,
            Long("json") => o.json = true,
            Long("stats") => o.stats = true,
            Short('h') | Long("help") => return Ok(Task::Help),
            Short('V') | Long("version") => return Ok(Task::Version),
            Value(command) if !call && command == "call" => call = true,
            Value(other) => {
                let other = without_secret(&other.to_string_lossy());
                return Err(fill(gettext("There is no command “{}”."), &[&other]));
            }
            other => return Err(refused(other.unexpected())),
        }
    }
    if !call {
        return Ok(Task::Nothing);
    }
    if o.page.is_empty() {
        return Err(gettext("“amsel call” needs --page=URL, the address of the guest page."));
    }
    Ok(Task::Call(o))
}

fn usage(s: &Style) -> String {
    format!("{} {}{PROG} call --page=URL [{}]{}", gettext("Usage:"), s.code, gettext("OPTIONS"), s.off)
}

fn hint() -> String {
    fill(gettext("“{} --help” lists the options."), &[PROG])
}

fn help() {
    let s = style(std::io::stdout().is_terminal());
    let example = |what: String, command: &str| out(&format!("  {what}\n    {}{command}{}", s.code, s.off));
    let option = |name: &str, what: String| out(&format!("  {}{name:<22}{} {what}", s.code, s.off));
    out(&format!("{}\n", usage(&s)));
    out(&gettext("Call someone who opens a link in a browser. Audio and video go directly"));
    out(&format!("{}\n", gettext("to this computer; no server takes part.")));
    out(&format!("{}{}{}", s.bold, gettext("Examples"), s.off));
    example(gettext("Print a link and wait for one guest:"), "amsel call --page=https://example.org/amsel/");
    example(
        gettext("Offer the public address of the router and a forwarded port:"),
        "amsel call --page=URL --address=203.0.113.7 --port=40000",
    );
    out(&format!("\n{}{}{}", s.bold, gettext("Options"), s.off));
    option("-p, --page=URL", gettext("Put this address of the guest page into the link"));
    option("-a, --address=ADDR", gettext("Put this IP address into the link; repeatable"));
    option("-P, --port=PORT", gettext("Listen on this UDP port, 1024 to 65535"));
    option("-s, --size=HEIGHT", gettext("Send pictures 540 or 720 high (default: 720)"));
    option("-c, --camera=DEVICE", gettext("Send the camera instead of the test picture"));
    option("    --software", gettext("Encode and decode without the GPU"));
    option("    --stats", gettext("Show delay, loss and rates every 5 seconds"));
    option("    --json", gettext("Print one JSON object per event"));
    option("-h, --help", gettext("Show this help"));
    option("-V, --version", gettext("Show the version"));
    out(&format!("\n{}", gettext("Without --address the link names the addresses of this computer.")));
    out(&gettext("Without --camera a moving test picture and a test tone are sent."));
    out(&gettext("Incoming pictures and sound are decoded and counted, not shown or played."));
}

fn number(value: f64, digits: usize) -> String {
    // Translators: the decimal separator of numbers.
    format!("{value:.digits$}").replace('.', &pgettext("decimal separator", "."))
}

/// What a finished call came to.
struct Summary {
    reason: &'static str,
    seconds: f64,
    sent: u64,
    decoded: u64,
    width: i32,
    height: i32,
    audio_ms: u64,
    audio_peak: u16,
    kbit_out: f64,
    kbit_in: f64,
    report: Option<Report>,
    encoder: &'static str,
    decoder: &'static str,
    /// Means over the call, and how the guest was reached.
    rtt_ms: Option<f64>,
    loss_out: Option<f64>,
    loss_in: Option<f64>,
    path: Option<&'static str>,
}

impl Summary {
    /// Whether both encoding and decoding ran on the GPU.
    fn hardware(&self) -> bool {
        self.encoder.starts_with("va") && self.decoder.starts_with("va")
    }

    fn json(&self) -> String {
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        let mut line = serde_json::json!({
            "event": "ended",
            "reason": self.reason,
            "seconds": round(self.seconds),
            "sent": self.sent,
            "decoded": self.decoded,
            "width": self.width,
            "height": self.height,
            "audio_ms": self.audio_ms,
            "audio_peak": self.audio_peak,
            "kbit_out": round(self.kbit_out),
            "kbit_in": round(self.kbit_in),
            "encoder": self.encoder,
            "decoder": self.decoder,
            "hardware": self.hardware(),
            "rtt_ms": self.rtt_ms.map(round),
            "loss_out": self.loss_out.map(round),
            "loss_in": self.loss_in.map(round),
            "path": self.path,
        });
        if let Some(r) = &self.report {
            let parts: BTreeMap<_, _> = r.parts.iter().map(|(p, v)| (*p, round(*v))).collect();
            let gpu: BTreeMap<_, _> = r.gpu_percent.iter().map(|(p, v)| (p, round(*v))).collect();
            line["cpu_ms_per_picture"] = round(r.cpu_ms).into();
            line["cpu_percent"] = round(r.cpu_percent).into();
            line["cpu_ms_by_part"] = serde_json::json!(parts);
            line["gpu_percent"] = serde_json::json!(gpu);
        }
        line.to_string()
    }

    fn print(&self) {
        let s = style(std::io::stdout().is_terminal());
        let title = match self.reason {
            "guest" => gettext("Call ended: the guest hung up."),
            "lost" => gettext("Call ended: the connection was lost."),
            _ => gettext("Call ended: stopped here."),
        };
        out(&format!("{}{title}{}", s.bold, s.off));
        // Pad by characters; format! counts them the same way.
        let row = |name: String, value: String| out(&format!("  {name:<22} {value}"));
        row(gettext("Duration"), format!("{} s", number(self.seconds, 1)));
        row(gettext("Pictures sent"), self.sent.to_string());
        let size = format!("{} ({}x{})", self.decoded, self.width, self.height);
        row(gettext("Pictures decoded"), size);
        let loudness = number(f64::from(self.audio_peak) / 327.68, 0);
        let audio = number(self.audio_ms as f64 / 1000.0, 1);
        row(gettext("Audio received"), fill(gettext("{} s, peak {} %"), &[&audio, &loudness]));
        row(gettext("Sent"), format!("{} kbit/s", number(self.kbit_out, 0)));
        row(gettext("Received"), format!("{} kbit/s", number(self.kbit_in, 0)));
        if let Some(r) = &self.report {
            let value =
                fill(gettext("{} ms ({} % of one core)"), &[&number(r.cpu_ms, 2), &number(r.cpu_percent, 1)]);
            row(gettext("CPU time per picture"), value);
        }
        if let Some(rtt) = self.rtt_ms {
            row(gettext("Delay there and back"), format!("{} ms", number(rtt, 0)));
        }
        if let (Some(out), Some(in_)) = (self.loss_out, self.loss_in) {
            let value = fill(
                gettext("{} % sent, {} % received"),
                &[&number(out * 100.0, 1), &number(in_ * 100.0, 1)],
            );
            row(gettext("Lost packets"), value);
        }
        if let Some(path) = self.path {
            row(gettext("Connection"), path_name(path));
        }
        row(gettext("Encoder"), self.encoder.to_string());
        row(gettext("Decoder"), self.decoder.to_string());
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

/// How the guest is reached, in words.
fn path_name(path: &str) -> String {
    match path {
        "local" => gettext("in the local network"),
        "internet-v4" => gettext("direct over the internet (IPv4)"),
        _ => gettext("direct over the internet (IPv6)"),
    }
}

/// Why less is sent than was chosen.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Cause {
    #[default]
    None,
    Network,
    Computer,
}

impl Cause {
    fn word(self) -> &'static str {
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

    /// What is told, for pictures of this height.
    fn text(self, size: i32) -> String {
        match self {
            Cause::None => gettext("The picture is at full quality again."),
            Cause::Network => gettext(
                "The network is slow, so the picture is less sharp. Moving closer to the Wi-Fi router can help.",
            ),
            Cause::Computer if size == 540 => {
                gettext("This computer is too busy for a smooth picture. Close other programs.")
            }
            Cause::Computer => gettext(
                "This computer is too busy for a smooth picture. Close other programs or use --size=540.",
            ),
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

/// What was counted at the last report, and the sums for the summary.
struct Reports {
    at: Instant,
    sent: u64,
    decoded: u64,
    delivered: u64,
    traffic: (u64, u64),
    limit: Limit,
    /// Sum and number of delay and of loss in each direction.
    means: [(f64, u32); 3],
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
        options: &Options,
        (host, sender, receiver): (&Host, &Sender, &Receiver),
        (sent, delivered): (u64, u64),
    ) {
        let now = Instant::now();
        let seconds = (now - self.at).as_secs_f64();
        let (received, traffic, quality) = (receiver.received(), host.traffic(), host.quality());
        let per_second = |count: u64| (count as f64 / seconds).round() as u64;
        let kbit = |bytes: u64| (bytes as f64 * 8.0 / 1000.0 / seconds).round() as u64;
        let (out_fps, in_fps) = (per_second(sent - self.sent), per_second(received.pictures - self.decoded));
        let (out_kbit, in_kbit) = (kbit(traffic.0 - self.traffic.0), kbit(traffic.1 - self.traffic.1));
        let cause = Cause::of(sender.narrowed(), sent - self.sent, delivered - self.delivered);
        (self.at, self.sent, self.decoded) = (now, sent, received.pictures);
        (self.delivered, self.traffic) = (delivered, traffic);
        let values = [
            quality.rtt_ms.map(|v| v as f64),
            quality.loss_out.map(f64::from),
            quality.loss_in.map(f64::from),
        ];
        for (mean, value) in self.means.iter_mut().zip(values) {
            if let Some(value) = value {
                *mean = (mean.0 + value, mean.1 + 1);
            }
        }
        if options.json {
            let line = serde_json::json!({
                "event": "stats",
                "height_out": sender.height(), "fps_out": out_fps,
                "height_in": received.height, "fps_in": in_fps,
                "kbit_out": out_kbit, "kbit_in": in_kbit,
                "rtt_ms": quality.rtt_ms,
                "loss_out": quality.loss_out, "loss_in": quality.loss_in,
                "estimate_kbit": quality.estimate_kbit,
                "sealed": quality.sealed, "opened": quality.opened, "refused": quality.refused,
                "nacks": quality.nacks, "keyframes_asked": quality.keyframes_asked,
                "path": quality.path,
                "limited_by": cause.word(),
            });
            out(&line.to_string());
        }
        if options.stats {
            let known = |v: Option<u64>| v.map_or("?".into(), |v| v.to_string());
            let percent = |v: Option<f32>| known(v.map(|v| (v * 100.0).round() as u64));
            note(&fill(
                gettext("{}p {} pictures/s out, {}p {} in, {}/{} kbit/s, delay {} ms, loss {}/{} %, {}"),
                &[
                    &sender.height().to_string(),
                    &out_fps.to_string(),
                    &received.height.to_string(),
                    &in_fps.to_string(),
                    &out_kbit.to_string(),
                    &in_kbit.to_string(),
                    &known(quality.rtt_ms),
                    &percent(quality.loss_out),
                    &percent(quality.loss_in),
                    &quality.path.map_or("?".into(), path_name),
                ],
            ));
        }
        if let Some(told) = self.limit.tell(cause, now) {
            note(&told.text(options.size));
        }
    }
}

fn camera_failed(device: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "{}\n{}",
        fill(gettext("The camera {} cannot be opened."), &[&without_secret(device)]),
        gettext("Check that no other program uses it, or name another one with --camera.")
    )
}

/// Says it in the user's words where the camera is the cause.
fn sender_failed(error: anyhow::Error, camera: Option<&str>) -> anyhow::Error {
    match camera {
        Some(device) if error.is::<media::NoCamera>() => camera_failed(device),
        _ => error,
    }
}

/// Both sides can compare these digits. Every new connection has its own.
fn tell_code(options: &Options, code: &str) {
    if options.json {
        out(&serde_json::json!({"event": "code", "code": code}).to_string());
    }
    // Translators: {} is six digits. “More” is the button of the guest page.
    let text = gettext(
        "Check code {}. Your guest finds it under “More”. If both are the same, nobody sits in between.",
    );
    note(&fill(text, &[code]));
}

/// Runs one call. None means a signal stopped it before anyone connected.
fn call(options: &Options, signal: &AtomicUsize, mut restricted: &str) -> Result<Option<Summary>> {
    let (post, inbox) = mailbox()?;
    let mut host = Host::new(&options.addresses, options.port)?;
    let mut receiver = Receiver::new(options.software)?;
    let source = options.camera.clone().map_or(Source::Test, Source::Camera);
    let mut sender = Sender::new(&source, options.size, options.software, move |kind, frame| {
        post.send((kind, frame));
    })
    .map_err(|e| {
        if let Some(media::MissingElement(name, package)) = e.downcast_ref() {
            anyhow::anyhow!(
                "{}\n{}",
                fill(gettext("GStreamer cannot find “{}”."), &[name]),
                fill(gettext("Check that the package {} is installed."), &[package])
            )
        } else {
            sender_failed(e, options.camera.as_deref())
        }
    })?;
    // Everything that needs a program or a new file is open by now.
    // Without the second part there is a way around the first one.
    if sandbox::calls().is_err() {
        restricted = "none";
    }
    if restricted == "none" {
        note(&gettext("This kernel cannot restrict what the program may access."));
    }
    let url = format!("{}#{}", options.page, host.fragment());
    if options.json {
        out(&serde_json::json!({"event": "link", "url": url, "sandbox": restricted}).to_string());
    } else {
        out(&url);
    }
    note(&gettext("Waiting for the guest. The link is valid for 60 minutes and one call. Ctrl+C stops."));

    let mut gate = Gate::default();
    let mut restarts = Restarts::default();
    let mut connected: Option<(Snapshot, Instant)> = None;
    let mut first_frame = false;
    let mut sent = 0u64;
    let mut end = None;
    let mut estimate = None;
    let mut reports = Reports::new((0, 0), 0);
    while end.is_none() && signal.load(Relaxed) == 0 {
        // Whatever this round queues has to go out before the loop may sleep.
        let mut moved = false;
        for happening in host.drive()? {
            moved = true;
            match happening {
                Happening::Refused(reason) => {
                    let (word, text) = match reason {
                        Reason::WrongSecret => {
                            ("wrong-secret", gettext("Refused a guest without the secret of this link."))
                        }
                        Reason::Busy => ("busy", gettext("Refused a second guest.")),
                        Reason::Unconfirmed => (
                            "unconfirmed",
                            gettext("Refused a guest whose encryption could not be confirmed."),
                        ),
                    };
                    if options.json {
                        out(&serde_json::json!({"event": "refused", "reason": word}).to_string());
                    }
                    note(&text);
                }
                // The guest opened a new connection; the call goes on where it was.
                Happening::Connected if connected.is_some() => {
                    tell_code(options, host.code());
                    gate.lost();
                    host.want_keyframe();
                    sender.keyframe();
                }
                Happening::Connected => {
                    sender.start().map_err(|e| sender_failed(e, options.camera.as_deref()))?;
                    connected = Some((Snapshot::now(0, 0), Instant::now()));
                    reports = Reports::new(host.traffic(), sender.delivered(0.0));
                    if options.json {
                        let ms = host.guest_since().map_or(0, |t| t.elapsed().as_millis() as u64);
                        out(&serde_json::json!({"event": "connected", "ms": ms}).to_string());
                    }
                    note(&gettext("Connected."));
                    tell_code(options, host.code());
                }
                Happening::Media { kind: Kind::Audio, frame, contiguous, .. } => {
                    receiver.push(Kind::Audio, frame, contiguous)
                }
                Happening::Media { kind: Kind::Video, frame, keyframe, contiguous } => {
                    gate.round_trip = host.round_trip();
                    let (show, ask) = gate.check(keyframe, contiguous, Instant::now());
                    if ask {
                        host.want_keyframe();
                    }
                    if show {
                        receiver.push(Kind::Video, frame, contiguous);
                    }
                }
                Happening::Interrupted => {
                    if options.json {
                        out(&serde_json::json!({"event": "interrupted"}).to_string());
                    }
                    note(&gettext("The connection is interrupted. Waiting up to 30 seconds for the guest."));
                }
                Happening::Resumed => {
                    if options.json {
                        out(&serde_json::json!({"event": "resumed"}).to_string());
                    }
                    note(&gettext("The connection is back."));
                }
                Happening::KeyframeWanted => sender.ask_keyframe(),
                Happening::Damaged => {
                    gate.lost();
                    host.want_keyframe();
                }
                Happening::Estimate(kbit) => estimate = Some(kbit),
                Happening::Closed(how) => end = Some(how),
                Happening::Expired => {
                    if options.json {
                        out(&serde_json::json!({"event": "expired"}).to_string());
                    }
                    let what = gettext("Nobody joined within 60 minutes, so the link has expired.");
                    bail!("{what}\n{}", gettext("Start the call again to get a new link."));
                }
            }
        }
        if let Some((_, at)) = connected.as_ref() {
            sender.adapt(estimate.take(), host.backlog());
            if reports.at.elapsed() >= Reports::EVERY {
                let delivered = sender.delivered(at.elapsed().as_secs_f64());
                reports.report(options, (&host, &sender, &receiver), (sent, delivered));
            }
        }
        while let Some((kind, frame)) = inbox.take() {
            moved = true;
            host.send(kind, &frame)?;
            if kind == Kind::Video && connected.is_some() {
                sent += 1;
            }
        }
        if let Some(e) = sender.error() {
            return Err(sender_failed(e, options.camera.as_deref()));
        }
        // What the guest sends can upset the decoder; a fresh one carries on.
        if let Some(e) = receiver.error() {
            if !restarts.allow(Instant::now()) {
                let text = gettext("The picture of the guest cannot be decoded.");
                bail!("{text} {}\n{e}", gettext("Try again with --software."));
            }
            receiver.restart()?;
            gate.lost();
            host.want_keyframe();
        }
        if !first_frame && receiver.received().pictures > 0 {
            first_frame = true;
            if options.json {
                let ms = host.guest_since().map_or(0, |t| t.elapsed().as_millis() as u64);
                out(&serde_json::json!({"event": "first-frame", "ms": ms}).to_string());
            }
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
            host.wait(&inbox, limit)?;
        }
    }

    let Some((from, at)) = connected else {
        host.hang_up();
        if end.is_some() {
            bail!(gettext("The guest left before the connection was complete."));
        }
        return Ok(None);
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
    Ok(Some(Summary {
        reason: match end {
            Some(End::Guest) => "guest",
            Some(End::Lost) => "lost",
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
        path: host.quality().path,
    }))
}

/// Where the translations are looked for.
fn locale_dir() -> Option<PathBuf> {
    std::env::var_os("TEXTDOMAINDIR")
        .map(Into::into)
        .or_else(|| Some(std::env::current_exe().ok()?.parent()?.parent()?.join("share/locale")))
}

fn translations() {
    // SAFETY: called first in main, before any other thread exists.
    unsafe {
        gettextrs::setlocale(LocaleCategory::LcMessages, "");
        gettextrs::setlocale(LocaleCategory::LcCType, "");
    }
    if let Some(dir) = locale_dir() {
        let _ = gettextrs::bindtextdomain(PROG, dir);
    }
    let _ = gettextrs::bind_textdomain_codeset(PROG, "UTF-8");
    let _ = gettextrs::textdomain(PROG);
}

fn main() -> ExitCode {
    translations();
    no_core_dump();
    let options = match arguments(std::env::args_os().skip(1)) {
        Ok(Task::Call(options)) => options,
        Ok(Task::Help) => {
            help();
            return ExitCode::SUCCESS;
        }
        Ok(Task::Version) => {
            out(&format!("{PROG} {}", env!("CARGO_PKG_VERSION")));
            return ExitCode::SUCCESS;
        }
        Ok(Task::Nothing) => {
            note(&usage(&style(std::io::stderr().is_terminal())));
            note(&hint());
            return ExitCode::from(2);
        }
        Err(what) => {
            complain(&what, &hint());
            return ExitCode::from(2);
        }
    };

    let signal = Arc::new(AtomicUsize::new(0));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register_usize(sig, signal.clone(), sig as usize);
    }
    // Before GStreamer starts a thread, which would keep the rights it was born with.
    let restricted = sandbox::files(options.camera.as_deref(), locale_dir());
    if let Err(e) = gstreamer::init() {
        complain(&e.to_string(), "");
        return ExitCode::FAILURE;
    }
    if let Some((name, package)) = media::missing() {
        complain(
            &fill(gettext("GStreamer cannot find “{}”."), &[name]),
            &fill(gettext("Check that the package {} is installed."), &[package]),
        );
        return ExitCode::FAILURE;
    }
    match call(&options, &signal, restricted) {
        Ok(Some(summary)) if options.json => out(&summary.json()),
        Ok(Some(summary)) => summary.print(),
        Ok(None) => {}
        Err(e) => {
            complain(&format!("{e:#}"), "");
            return ExitCode::FAILURE;
        }
    }
    match signal.load(Relaxed) {
        0 => ExitCode::SUCCESS,
        n => ExitCode::from(128 + n as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Task, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn options_are_understood() {
        let Ok(Task::Call(o)) = parse(&[
            "call",
            "--page=http://localhost:8080/",
            "-a",
            "192.0.2.1",
            "--address=2001:db8::1",
            "--port=40000",
            "--size=540",
            "-c",
            "/dev/video0",
            "--software",
            "--json",
        ]) else {
            panic!("not a call")
        };
        assert_eq!(o.page, "http://localhost:8080/");
        assert_eq!(o.addresses.len(), 2);
        assert!(o.port == 40000 && o.size == 540 && o.software && o.json);
        assert_eq!(o.camera.as_deref(), Some("/dev/video0"));
        assert!(matches!(parse(&[]), Ok(Task::Nothing)));
        assert!(matches!(parse(&["call", "-h"]), Ok(Task::Help)));
    }

    #[test]
    fn wrong_options_are_refused() {
        let page = "--page=https://example.org/";
        assert!(parse(&["call"]).unwrap_err().contains("--page"));
        for args in [
            &["call", page, "--size=600"][..],
            &["call", "--page=ftp://x"],
            &["call", "--page=https://example.org/#a"],
            &["call", page, "--port=80"],
            &["call", page, "--address=nowhere"],
            &["call", page, "--address=0.0.0.0"],
            &["call", page, "--nope"],
            &["link"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn refusals_name_the_option() {
        for (args, option) in [
            (&["call", "--nope"][..], "“--nope”"),
            (&["call", "-x"], "“-x”"),
            (&["call", "--port"], "“--port”"),
            (&["call", "--json=1"], "“--json”"),
        ] {
            let message = parse(args).unwrap_err();
            assert!(message.contains(option), "{args:?}: {message}");
        }
    }

    #[test]
    fn the_decoder_is_not_restarted_forever() {
        let (mut restarts, t) = (Restarts::default(), Instant::now());
        assert!((0..5).all(|_| restarts.allow(t)));
        assert!(!restarts.allow(t + Duration::from_secs(59)));
        assert!(restarts.allow(t + Duration::from_secs(60)));
    }

    #[test]
    fn messages_never_repeat_a_secret() {
        const LINK: &str = "https://example.org/#SECRETSECRET";
        let page = format!("--page={LINK}");
        for args in [
            &["call", &page][..],
            &["call", LINK],
            &[LINK],
            &["call", "--size", LINK],
            &["call", "--port", LINK],
            &["call", "--address", LINK],
        ] {
            let message = parse(args).unwrap_err();
            assert!(!message.contains("SECRETSECRET"), "{args:?}: {message}");
        }
        assert!(!camera_failed(LINK).to_string().contains("SECRETSECRET"));
    }

    /// Limits hold for the whole process and cannot be raised again, so each case gets its own.
    #[test]
    fn no_core_dump_is_written() {
        const HARD: &str = "AMSEL_CORE_TEST";
        let Ok(hard) = std::env::var(HARD) else {
            for hard in ["inherited", "0"] {
                let run = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "tests::no_core_dump_is_written", "--nocapture"])
                    .env(HARD, hard)
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&run.stdout);
                eprint!("{}", String::from_utf8_lossy(&run.stderr));
                assert!(run.status.success() && said.contains("1 passed"), "hard limit {hard}: {said}");
            }
            return;
        };
        if hard == "0" {
            setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) }).unwrap();
        }
        no_core_dump();
        let limit = rustix::process::getrlimit(Resource::Core);
        let dumpable = rustix::process::dumpable_behavior().unwrap();
        if limit.maximum == Some(0) {
            assert_eq!(dumpable, DumpableBehavior::NotDumpable);
        } else {
            assert_eq!((limit.current, limit.maximum), (Some(1), Some(1)));
            assert_eq!(dumpable, DumpableBehavior::Dumpable);
        }
    }

    #[test]
    fn placeholders_are_filled_in_order() {
        assert_eq!(fill("{} of {}".into(), &["1", "2"]), "1 of 2");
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
