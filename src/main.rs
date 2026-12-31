// SPDX-License-Identifier: GPL-3.0-or-later
//! Amsel: one-to-one voice and video calls by link.

mod a11y;
mod contactcmd;
mod contactwindow;
mod debuglog;
mod firewall;
mod font;
mod health;
mod icons;
mod layers;
mod logcmd;
mod media;
mod meeting;
mod page;
mod paint;
mod platform;
mod post;
mod recordcmd;
mod relaycmd;
mod relaywindow;
mod report;
mod sandbox;
mod sheet;
mod sound;
mod theme;
mod view;
mod wayland;
mod window;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{IsTerminal, Write};
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use amsel_core::call::{self, Event, Front, Outcome, Summary};
use amsel_core::link::PAGE;
use amsel_core::media::Source;
use amsel_core::meet::Line;
use amsel_core::net::{Devices, Reason, mailbox};
use amsel_core::pair::Standing;
use amsel_core::records;
use amsel_core::trouble::{Level, Rule, Step, Timeline};
use amsel_core::ways::{Reach, Scout};
use anyhow::Result;
use gettextrs::{LocaleCategory, gettext, pgettext};
use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};

use crate::platform::Desktop;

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
    /// What `--page` named, or empty.
    named_page: String,
    /// The contact to call.
    contact: Option<String>,
    bell: RefCell<Option<contactcmd::Bell>>,
    contacts: RefCell<Vec<Standing>>,
    addresses: Vec<IpAddr>,
    port: u16,
    relay: Option<String>,
    scout: RefCell<Option<Scout>>,
    meet: RefCell<Option<Line>>,
    /// Why a server of the user cannot help this call, for the window as well.
    told: Vec<String>,
    /// The settings file in which the window may change the guest page; None where `--page`, the
    /// variable or a contact decides it.
    page_file: Option<PathBuf>,
    /// The firewall of this computer which keeps guests out.
    firewall: Option<firewall::Found>,
    size: i32,
    camera: Option<String>,
    software: bool,
    json: bool,
    stats: bool,
    window: bool,
    log_level: Option<debuglog::Severity>,
    log_file: Option<PathBuf>,
    timeline: Arc<Mutex<Timeline>>,
    /// Whether reports are exchanged with the other side and kept.
    exchange: bool,
}

/// The name of `--camera` which means the moving test picture.
const TEST: &str = "test";

#[derive(Debug)]
enum Task {
    Call(Box<Options>),
    Log(logcmd::Options),
    Relay(relaycmd::Action),
    Contact(contactcmd::Action),
    /// Print the report of the running call.
    Report,
    /// List or delete the reports which calls have left here.
    Records(recordcmd::Options),
    /// No command at all: the short help.
    Nothing,
    Help,
    Version,
    Firewall(firewall::Action),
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
        named_page: String::new(),
        contact: None,
        bell: RefCell::new(None),
        contacts: RefCell::default(),
        addresses: Vec::new(),
        port: 0,
        relay: None,
        scout: RefCell::new(None),
        meet: RefCell::new(None),
        told: Vec::new(),
        page_file: None,
        firewall: None,
        size: 720,
        camera: None,
        software: false,
        json: false,
        stats: false,
        window: true,
        log_level: None,
        log_file: None,
        timeline: Arc::default(),
        exchange: true,
    };
    let mut call = false;
    let mut args = args.into_iter().peekable();
    if args.next_if(|a| a == "log").is_some() {
        return Ok(Task::Log(logcmd::arguments(args)?));
    }
    if args.next_if(|a| a == "contact").is_some() {
        return Ok(Task::Contact(contactcmd::arguments(args)?));
    }
    if args.next_if(|a| a == "relay").is_some() {
        return Ok(Task::Relay(relaycmd::arguments(args)?));
    }
    if args.next_if(|a| a == "firewall").is_some() {
        return Ok(Task::Firewall(firewall::arguments(args)?));
    }
    let mut parser = lexopt::Parser::from_args(args);
    let value = |parser: &mut lexopt::Parser| parser.value().and_then(|v| v.string()).map_err(refused);
    while let Some(arg) = parser.next().map_err(refused)? {
        match arg {
            Short('p') | Long("page") => {
                let page = value(&mut parser)?;
                if !contactcmd::page_fits(&page) {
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
            Short('r') | Long("relay") => {
                let text = value(&mut parser)?;
                let good = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
                if text.is_empty() || !text.chars().all(good) {
                    let what = gettext("--relay needs a name or an IP address, not “{}”.");
                    return Err(fill(what, &[&without_secret(&text)]));
                }
                o.relay = Some(text);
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
            Long("no-reports") => o.exchange = false,
            Long("json") => o.json = true,
            Long("stats") => o.stats = true,
            Long("no-window") => o.window = false,
            Long("log-level") => {
                let text = value(&mut parser)?;
                o.log_level = debuglog::Severity::parse(&text);
                if o.log_level.is_none() {
                    let what = gettext("--log-level needs debug, info, warning, error or off, not “{}”.");
                    return Err(fill(what, &[&without_secret(&text)]));
                }
            }
            Long("log-file") => o.log_file = Some(parser.value().map_err(refused)?.into()),
            Short('h') | Long("help") => return Ok(Task::Help),
            Short('V') | Long("version") => return Ok(Task::Version),
            Value(command) if !call && command == "call" => call = true,
            Value(name) if call && o.contact.is_none() => {
                let name = name.into_string().map_err(|n| refused(lexopt::Error::NonUnicodeValue(n)))?;
                // A pasted link is a secret, and never the name of a contact.
                if name.contains("://") || name.contains('#') {
                    return Err(gettext(
                        "A link opens in a browser. “amsel call” takes the name of a contact.",
                    ));
                }
                o.contact = Some(name.trim().into());
            }
            Value(command) if !call && command == "report" => {
                let mut records = recordcmd::Options::default();
                let mut saved = false;
                while let Some(arg) = parser.next().map_err(refused)? {
                    match arg {
                        Long("saved") => saved = true,
                        Long("delete") => records.delete = true,
                        Short('y') | Long("yes") => records.yes = true,
                        Short('n') | Long("dry-run") => records.dry_run = true,
                        Short('h') | Long("help") => return Ok(Task::Help),
                        other => return Err(refused(other.unexpected())),
                    }
                }
                if (records.yes || records.dry_run) && !records.delete {
                    return Err(gettext("--yes and --dry-run belong to “amsel report --delete”."));
                }
                return Ok(if saved || records.delete { Task::Records(records) } else { Task::Report });
            }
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
    Ok(Task::Call(Box::new(o)))
}

fn usage(s: &Style) -> String {
    let (usage, options) = (gettext("Usage:"), gettext("OPTIONS"));
    let indent = " ".repeat(usage.chars().count());
    format!(
        "{usage} {}{PROG} call [NAME] [{options}]{}\n{indent} {}{PROG} contact [add|remove|window]{}\n{indent} {}{PROG} relay [add|remove|check|only|window]{}\n{indent} {}{PROG} firewall [status|allow|remove]{}\n{indent} {}{PROG} report{}\n{indent} {}{PROG} log [show|open|delete]{}",
        s.code, s.off, s.code, s.off, s.code, s.off, s.code, s.off, s.code, s.off, s.code, s.off
    )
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
    out(&format!("{}\n", gettext("to this computer, or over your own server if you set one up.")));
    out(&format!("{}{}{}", s.bold, gettext("Examples"), s.off));
    example(gettext("Print a link and wait for one guest:"), "amsel call");
    example(gettext("Make the phone of a contact ring:"), "amsel call Anna");
    example(
        gettext("Reach a guest outside your network through your own relay:"),
        "amsel call --relay=relay.example.org",
    );
    example(
        gettext("Offer the public address of the router and a forwarded port:"),
        "amsel call --address=203.0.113.7 --port=40000",
    );
    example(
        gettext("Save a report of the running call, without link, keys or addresses:"),
        "amsel report > report.json",
    );
    out(&format!("\n{}{}{}", s.bold, gettext("Options"), s.off));
    option("-p, --page=URL", gettext("Put this address of the guest page into the link"));
    option("-a, --address=ADDR", gettext("Put this IP address into the link; repeatable"));
    option("-P, --port=PORT", gettext("Listen on this UDP port, 1024 to 65535"));
    option("-r, --relay=HOST", gettext("Let this relay tell from where the guest calls"));
    option("-s, --size=HEIGHT", gettext("Send pictures 540 or 720 high (default: 720)"));
    option("-c, --camera=DEVICE", gettext("Use this camera; “test” sends a test picture"));
    option("    --no-window", gettext("Run without a window, for tests and scripts"));
    option("    --software", gettext("Encode and decode without the GPU"));
    option("    --no-reports", gettext("Send and keep no reports of this call by itself"));
    option("    --saved", gettext("“report”: list the reports which calls have left here"));
    option("    --delete", gettext("“report”: delete them, after asking"));
    option("-y, --yes", gettext("“report --delete” without asking"));
    option("-n, --dry-run", gettext("“report --delete”: only say what it would delete"));
    option("    --stats", gettext("Show delay, loss and rates every 5 seconds"));
    option("    --json", gettext("Print one JSON object per event"));
    option("    --log-level=LEVEL", gettext("Debug log: debug, info (default), warning, error or off"));
    option("    --log-file=FILE", gettext("Write the debug log to this file"));
    option("-h, --help", gettext("Show this help"));
    option("-V, --version", gettext("Show the version"));
    // Translators: both {} are file or web addresses, keep the lines short.
    let page = gettext(
        "Without --page the link opens the page in AMSEL_PAGE, in “page=” under [call]\nin {}, or else {}.",
    );
    out(&format!("\n{}", fill(page, &["~/.config/amsel/amsel.conf", PAGE])));
    out(&format!(
        "\n{}",
        gettext("Without --address the link names the addresses of this computer, and Amsel asks")
    ));
    out(&gettext("the router to open the port for this call."));
    out(&gettext("With --no-window nobody is asked: a test tone and a test picture (or --camera)"));
    out(&gettext("are sent, and what comes in is counted, not shown or played."));
    out(&gettext("“amsel firewall” lets guests through the firewall of this computer."));
    out(&gettext("“amsel relay” sets up servers which help if a guest outside does not get through."));
    out(&gettext("“amsel contact” adds the people whose phone rings when you call them."));
    out(&gettext("“amsel log” finds, shows and deletes the debug log; it holds no links."));
}

/// Why the address which was set for good is of no use: what is wrong, and what helps.
pub fn page_refused(wrong: &page::Wrong) -> (String, String) {
    let (what, help) = match wrong {
        page::Wrong::Variable(value) => (
            fill(
                gettext("{} needs an https:// address without “#” or spaces, not “{}”."),
                &[page::VARIABLE, &without_secret(value)],
            ),
            gettext("Correct the variable, or unset it to use the settings file or {}."),
        ),
        page::Wrong::File(file, value) => (
            fill(
                gettext(
                    "“page” under [call] in {} needs an https:// address without “#” or spaces, not “{}”.",
                ),
                &[&file.display().to_string(), &without_secret(value)],
            ),
            gettext("Correct the line, or remove it to use {}."),
        ),
    };
    (what, fill(help, &[PAGE]))
}

fn number(value: f64, digits: usize) -> String {
    // Translators: the decimal separator of numbers.
    format!("{value:.digits$}").replace('.', &pgettext("decimal separator", "."))
}

/// How the guest is reached, in words.
fn path_name(path: &str) -> String {
    match path {
        "local" => gettext("in the local network"),
        "relay" => gettext("through the server you have set up, which sees both IP addresses"),
        "internet-v4" => gettext("direct over the internet (IPv4)"),
        _ => gettext("direct over the internet (IPv6)"),
    }
}

/// The way of a call, and who has seen the IP address of this device for it.
fn way(path: &str, reach: Reach) -> String {
    let public = reach.seen_by();
    let seen = match (reach.own, !public.is_empty()) {
        (false, false) => gettext("Only your guest sees your IP address."),
        (true, false) => gettext("Your guest and your own server see your IP address."),
        (false, true) => gettext("Your guest and {} see your IP address."),
        (true, true) => gettext("Your guest, your own server and {} see your IP address."),
    };
    format!("{}\n{}", path_name(path), fill(seen, &[&public]))
}

/// What to know before a guest comes: a server of the user which does not help. That the router
/// does not help either matters only once a guest does not get through.
fn outside(reach: Reach) -> Option<String> {
    let silent = reach.relay == Some(false) || reach.turn == Some(false);
    match (silent, reach.outside()) {
        (false, _) => None,
        (true, true) => Some(gettext(
            "One of your servers does not answer. A guest outside your network can still get through without it.",
        )),
        (true, false) => {
            Some(gettext("Your server does not answer. A guest outside your network may not get through."))
        }
    }
}

/// The guest has sent its report.
pub fn guest_report() -> String {
    gettext("Your guest has sent a report. “amsel report” prints it together with yours while the call runs.")
}

/// What the person has to know about a step. What Amsel repairs by itself needs no words. A trouble
/// which ends the call is told by its error or the summary; a refused guest ends nothing, so its
/// advice is told here.
pub fn told(rule: &Rule, step: Step) -> Option<String> {
    match step {
        Step::Advise if rule.level != Level::Stop || rule.id == "keys-refused" => Some(health::said(rule)),
        Step::Over { told: true, .. } if rule.level != Level::Stop => {
            Some(gettext("That is over, all is well again."))
        }
        _ => None,
    }
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Whether both encoding and decoding ran on the GPU.
fn hardware(summary: &Summary) -> bool {
    summary.encoder.starts_with("va") && summary.decoder.starts_with("va")
}

fn summary_json(summary: &Summary) -> String {
    let mut line = serde_json::json!({
        "event": "ended",
        "reason": summary.reason,
        "seconds": round(summary.seconds),
        "sent": summary.sent,
        "decoded": summary.decoded,
        "width": summary.width,
        "height": summary.height,
        "audio_ms": summary.audio_ms,
        "audio_peak": summary.audio_peak,
        "kbit_out": round(summary.kbit_out),
        "kbit_in": round(summary.kbit_in),
        "encoder": summary.encoder,
        "decoder": summary.decoder,
        "hardware": hardware(summary),
        "rtt_ms": summary.rtt_ms.map(round),
        "loss_out": summary.loss_out.map(round),
        "loss_in": summary.loss_in.map(round),
        "path": summary.path,
        "interface": summary.interface,
        "audio_delay_ms": summary.audio_delay_ms.map(round),
    });
    if let Some(r) = &summary.report {
        let parts: BTreeMap<_, _> = r.parts.iter().map(|(p, v)| (*p, round(*v))).collect();
        let gpu: BTreeMap<_, _> = r.gpu_percent.iter().map(|(p, v)| (p, round(*v))).collect();
        line["cpu_ms_per_picture"] = round(r.cpu_ms).into();
        line["cpu_percent"] = round(r.cpu_percent).into();
        line["cpu_ms_by_part"] = serde_json::json!(parts);
        line["gpu_percent"] = serde_json::json!(gpu);
    }
    line.to_string()
}

fn print_summary(summary: &Summary) {
    let s = style(std::io::stdout().is_terminal());
    let title = match summary.reason {
        "guest" => gettext("Call ended: the guest hung up."),
        "lost" => gettext("Call ended: the connection was lost."),
        "hangup" => gettext("Call ended: you hung up."),
        _ => gettext("Call ended: stopped here."),
    };
    out(&format!("{}{title}{}", s.bold, s.off));
    // Pad by characters; format! counts them the same way.
    let row = |name: String, value: String| out(&format!("  {name:<22} {value}"));
    row(gettext("Duration"), format!("{} s", number(summary.seconds, 1)));
    row(gettext("Pictures sent"), summary.sent.to_string());
    let size = format!("{} ({}x{})", summary.decoded, summary.width, summary.height);
    row(gettext("Pictures decoded"), size);
    let loudness = number(f64::from(summary.audio_peak) / 327.68, 0);
    let audio = number(summary.audio_ms as f64 / 1000.0, 1);
    row(gettext("Audio received"), fill(gettext("{} s, peak {} %"), &[&audio, &loudness]));
    row(gettext("Sent"), format!("{} kbit/s", number(summary.kbit_out, 0)));
    row(gettext("Received"), format!("{} kbit/s", number(summary.kbit_in, 0)));
    if let Some(r) = &summary.report {
        let value =
            fill(gettext("{} ms ({} % of one core)"), &[&number(r.cpu_ms, 2), &number(r.cpu_percent, 1)]);
        row(gettext("CPU time per picture"), value);
    }
    if let Some(rtt) = summary.rtt_ms {
        row(gettext("Delay there and back"), format!("{} ms", number(rtt, 0)));
    }
    if let (Some(sent), Some(received)) = (summary.loss_out, summary.loss_in) {
        let value = fill(
            gettext("{} % sent, {} % received"),
            &[&number(sent * 100.0, 1), &number(received * 100.0, 1)],
        );
        row(gettext("Lost packets"), value);
    }
    if let Some(delay) = summary.audio_delay_ms {
        row(gettext("Sound held back"), format!("{} ms", number(delay, 0)));
    }
    if let Some(path) = summary.path {
        row(gettext("Connection"), path_name(path));
    }
    row(gettext("Encoder"), summary.encoder.to_string());
    row(gettext("Decoder"), summary.decoder.to_string());
}

/// Writes what happens in a call to the terminal, also while the window shows it.
pub struct Printer {
    json: bool,
    stats: bool,
    /// For the phone of the contact this call is for.
    bell: Option<contactcmd::Bell>,
    /// Told what became of the notification, for a window.
    heard: Option<Box<dyn FnOnce(bool, String) + Send>>,
    /// Which devices of the other side were on when it last said so.
    theirs: Devices,
    /// What the debug log said last about the pictures.
    shape: Option<(i32, i32, &'static str, Option<&'static str>)>,
}

/// One JSON object with the name of an event alone.
fn event_line(name: &str) -> String {
    serde_json::json!({ "event": name }).to_string()
}

impl Printer {
    fn event_json(&self, line: String) {
        if self.json {
            out(&line);
        }
    }

    /// A line for what the other side has switched off or on again.
    fn theirs(&mut self, now: Devices) {
        let line =
            serde_json::json!({"event": "other-side", "microphone": now.microphone, "camera": now.camera});
        self.event_json(line.to_string());
        let before = std::mem::replace(&mut self.theirs, now);
        if before.microphone != now.microphone {
            note(&match now.microphone {
                true => gettext("The other side’s microphone is on again."),
                false => gettext("The other side’s microphone is off."),
            });
        }
        if before.camera != now.camera {
            note(&match now.camera {
                true => gettext("The other side’s camera is on again."),
                false => gettext("The other side’s camera is off."),
            });
        }
    }

    /// Both sides can compare these digits. Every new connection has its own.
    fn code(&self, code: &str) {
        self.event_json(serde_json::json!({"event": "code", "code": code}).to_string());
        // Translators: {} is six digits. “More” is the button of the guest page.
        let text = gettext(
            "Check code {}. Your guest finds it under “More”. If both are the same, nobody sits in between.",
        );
        note(&fill(text, &[code]));
    }

    /// Writes the summary of a finished call.
    pub fn ended(&self, outcome: &Outcome) {
        if let Some(summary) = &outcome.summary {
            record_end(summary);
        }
        match &outcome.summary {
            Some(summary) if self.json => out(&summary_json(summary)),
            Some(summary) => print_summary(summary),
            None => {}
        }
    }

    pub fn failed(&self, error: &anyhow::Error) {
        complain(&format!("{error:#}"), "");
    }

    fn trouble(&self, rule: &Rule, step: Step) {
        let mut line = serde_json::json!({"event": "trouble", "id": rule.id});
        match step {
            Step::Found => line["step"] = "found".into(),
            Step::Try(what) => {
                line["step"] = "try".into();
                line["do"] = what.into();
            }
            Step::Advise => line["step"] = "advise".into(),
            Step::Over { helped, .. } => {
                line["step"] = "over".into();
                line["helped"] = helped.into();
            }
        }
        self.event_json(line.to_string());
        if let Some(text) = told(rule, step) {
            note(&text);
            if self.stats && step == Step::Advise {
                note(&gettext(rule.technical.as_str()));
            }
        }
    }

    fn stats(&self, stats: &call::Stats) {
        let quality = stats.quality;
        self.event_json(
            serde_json::json!({
                "event": "stats",
                "height_out": stats.height_out, "fps_out": stats.fps_out,
                "height_in": stats.height_in, "fps_in": stats.fps_in,
                "kbit_out": stats.kbit_out, "kbit_in": stats.kbit_in,
                "rtt_ms": quality.rtt_ms,
                "loss_out": quality.loss_out, "loss_in": quality.loss_in,
                "estimate_kbit": quality.estimate_kbit,
                "sealed": quality.sealed, "opened": quality.opened, "refused": quality.refused,
                "refused_why": quality.why.map(|(kind, step)| format!("{kind:?}: {step}")),
                "nacks": quality.nacks, "keyframes_asked": quality.keyframes_asked,
                "path": quality.path,
                "interface": quality.interface,
                "transport": quality.transport.map(|t| serde_json::json!({
                    "version": t.version, "key_exchange": t.group, "cipher": t.cipher,
                })),
                "limited_by": stats.cause.word(),
                "audio_delay_ms": stats.audio_delay_ms,
                "picture_memory": stats.picture_memory,
            })
            .to_string(),
        );
        if self.stats {
            let known = |v: Option<u64>| v.map_or("?".into(), |v| v.to_string());
            let percent = |v: Option<f32>| known(v.map(|v| (v * 100.0).round() as u64));
            note(&fill(
                gettext("{}p {} pictures/s out, {}p {} in, {}/{} kbit/s, delay {} ms, loss {}/{} %, {}"),
                &[
                    &stats.height_out.to_string(),
                    &stats.fps_out.to_string(),
                    &stats.height_in.to_string(),
                    &stats.fps_in.to_string(),
                    &stats.kbit_out.to_string(),
                    &stats.kbit_in.to_string(),
                    &known(quality.rtt_ms),
                    &percent(quality.loss_out),
                    &percent(quality.loss_in),
                    &quality.path.map_or("?".into(), path_name),
                ],
            ));
        }
    }
}

impl Front for Printer {
    fn event(&mut self, event: Event<'_>) {
        self.record(&event);
        match event {
            Event::Link { url, sandbox, reach, .. } => {
                if sandbox == "none" {
                    note(&gettext("This kernel cannot restrict what the program may access."));
                }
                if self.json {
                    out(&serde_json::json!({"event": "link", "url": url, "sandbox": sandbox,
                        "router": reach.router, "relay": reach.relay, "turn": reach.turn, "turn_dtls": reach.covered, "stun": reach.stun, "meet": reach.meet})
                    .to_string());
                } else {
                    out(url);
                }
                if let Some(text) = outside(reach) {
                    note(&text);
                    note(&gettext("“amsel relay check” asks your servers."));
                }
                if let Some(bell) = self.bell.take() {
                    let (url, json, heard) = (url.to_string(), self.json, self.heard.take());
                    // The push service may take a while to answer.
                    std::thread::spawn(move || {
                        let (sent, text) = bell.ring(&url);
                        if json {
                            out(&serde_json::json!({"event": "notified", "result": sent.word()}).to_string());
                        }
                        note(&text);
                        if let Some(heard) = heard {
                            heard(sent == post::Sent::Taken, text);
                        }
                    });
                }
                note(&gettext(
                    "Waiting for the guest. The link is valid for 60 minutes and one call. Ctrl+C stops.",
                ));
            }
            Event::Refused(reason) => {
                let (word, text) = match reason {
                    Reason::WrongSecret => {
                        ("wrong-secret", gettext("Refused a guest without the secret of this link."))
                    }
                    Reason::Busy => ("busy", gettext("Refused a second guest.")),
                    Reason::Unconfirmed => {
                        ("unconfirmed", gettext("Refused a guest whose encryption could not be confirmed."))
                    }
                };
                self.event_json(serde_json::json!({"event": "refused", "reason": word}).to_string());
                note(&text);
            }
            Event::Connected { milliseconds, code, first, .. } => {
                // A new connection says it anew.
                self.theirs = Devices::default();
                if first {
                    self.event_json(
                        serde_json::json!({"event": "connected", "ms": milliseconds}).to_string(),
                    );
                    note(&gettext("Connected."));
                }
                self.code(code);
            }
            Event::Ready => self.event_json(event_line("ready")),
            Event::Ringing { caller } => {
                self.event_json(event_line("ringing"));
                note(&match caller {
                    Some(name) => fill(gettext("{} is calling. Accept in the window."), &[name]),
                    None => gettext("Your guest is here. Accept in the window."),
                });
            }
            Event::Accepted => {
                self.event_json(event_line("accepted"));
                note(&gettext("Accepted."));
            }
            Event::FirstFrame { milliseconds } => {
                self.event_json(serde_json::json!({"event": "first-frame", "ms": milliseconds}).to_string());
            }
            Event::Interrupted => {
                self.event_json(event_line("interrupted"));
                note(&gettext("The connection is interrupted. Waiting up to 30 seconds for the guest."));
            }
            Event::Resumed => {
                self.event_json(event_line("resumed"));
                note(&gettext("The connection is back."));
            }
            Event::Stats(stats) => self.stats(stats),
            Event::Trouble { rule, step } => self.trouble(rule, step),
            Event::GuestReport => {
                self.event_json(event_line("report"));
                note(&guest_report());
            }
            Event::ReportArrived | Event::ReportMissed => {}
            Event::CameraFailed(device) => complain(&platform::camera_failed(device), ""),
            Event::Expired => self.event_json(event_line("expired")),
            Event::Theirs(devices) => self.theirs(devices),
        }
    }
}

// What the debug log is told. Never the link, the check code, an address or the name of a device.
impl Printer {
    fn record(&mut self, event: &Event<'_>) {
        use tracing::{debug, info, warn};
        match event {
            Event::Link { sandbox, port_taken, .. } => {
                if *port_taken {
                    warn!(target: "amsel::call", "port.taken");
                }
                info!(target: "amsel::call", sandbox, "link.ready");
            }
            Event::Refused(reason) => {
                let reason = match reason {
                    Reason::WrongSecret => "wrong-secret",
                    Reason::Busy => "busy",
                    Reason::Unconfirmed => "unconfirmed",
                };
                warn!(target: "amsel::call", reason, "guest.refused");
            }
            Event::Connected { milliseconds, first, .. } => {
                info!(target: "amsel::call", ms = milliseconds, first, "connected");
            }
            Event::Ready => {}
            Event::Ringing { .. } => info!(target: "amsel::call", "ringing"),
            Event::Accepted => info!(target: "amsel::call", "accepted"),
            Event::FirstFrame { milliseconds } => {
                info!(target: "amsel::media", ms = milliseconds, "picture.first");
            }
            Event::Interrupted => warn!(target: "amsel::call", "interrupted"),
            Event::Resumed => info!(target: "amsel::call", "resumed"),
            Event::Stats(stats) => {
                let q = &stats.quality;
                let cause = stats.cause.word();
                let shape = (stats.height_out, stats.height_in, cause, q.path);
                if self.shape != Some(shape) {
                    self.shape = Some(shape);
                    info!(target: "amsel::media", height_out = stats.height_out,
                        height_in = stats.height_in, cause, path = q.path, interface = q.interface, "media.changed");
                }
                // Kept in memory, written when an error follows.
                debug!(target: "amsel::media",
                    height_out = stats.height_out, fps_out = stats.fps_out,
                    height_in = stats.height_in, fps_in = stats.fps_in,
                    kbit_out = stats.kbit_out, kbit_in = stats.kbit_in, rtt_ms = q.rtt_ms,
                    loss_out = q.loss_out.map(f64::from), loss_in = q.loss_in.map(f64::from),
                    estimate_kbit = q.estimate_kbit, "stats");
                debug!(target: "amsel::media",
                    sealed = q.sealed, opened = q.opened, refused = q.refused, nacks = q.nacks,
                    keyframes_asked = q.keyframes_asked, audio_delay_ms = stats.audio_delay_ms,
                    picture_memory = stats.picture_memory, "stats.packets");
            }
            Event::Trouble { rule, step } => {
                let (step, attempt) = step.words();
                info!(target: "amsel::call", rule = rule.id, step, attempt, "trouble");
            }
            Event::GuestReport => info!(target: "amsel::call", "guest.report"),
            Event::ReportArrived | Event::ReportMissed => {}
            Event::CameraFailed(_) => warn!(target: "amsel::media", "camera.failed"),
            Event::Expired => warn!(target: "amsel::call", "link.expired"),
            // The terminal and the window say it; nothing for the log.
            Event::Theirs(_) => {}
        }
    }
}

fn record_end(s: &Summary) {
    macro_rules! end {
        ($level:ident) => {
            tracing::$level!(target: "amsel::call",
                reason = s.reason, seconds = s.seconds, sent = s.sent, decoded = s.decoded,
                width = s.width, height = s.height, audio_ms = s.audio_ms, audio_peak = s.audio_peak,
                kbit_out = s.kbit_out, kbit_in = s.kbit_in, encoder = s.encoder, decoder = s.decoder,
                hardware = hardware(s), rtt_ms = s.rtt_ms, path = s.path, interface = s.interface,
                cpu_ms = s.report.as_ref().map(|r| r.cpu_ms),
                cpu_percent = s.report.as_ref().map(|r| r.cpu_percent), "call.end")
        };
    }
    // A broken connection also brings what was only kept in memory into the file.
    if s.reason == "lost" { end!(error) } else { end!(info) }
}

/// The debug log of this run; see docs/debug-log.md.
fn start_log(o: &Options) -> debuglog::Log {
    let env = |name: &str| std::env::var_os(name);
    let Some(config) = debuglog::configure(o.log_level, o.log_file.clone(), env) else {
        return debuglog::Log::default();
    };
    let log = debuglog::Log::open(config);
    let _ = tracing::subscriber::set_global_default(log.subscriber());
    debuglog::catch_panics(&log);
    let camera = match o.camera.as_deref() {
        None => "default",
        Some(TEST) => "test",
        Some(_) => "device",
    };
    tracing::info!(target: "amsel::app", window = o.window, software = o.software, height = o.size,
        camera, named_port = o.port != 0, named_addresses = o.addresses.len(), json = o.json,
        stats = o.stats, "run.settings");
    log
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

/// The exit status of a call which ran until its end.
fn status(signal: &AtomicUsize) -> ExitCode {
    match signal.load(Relaxed) {
        0 => ExitCode::SUCCESS,
        n => ExitCode::from(128 + n as u8),
    }
}

/// What helps where the folder for the sockets of running programs is unknown.
fn no_folder() -> String {
    gettext(
        "Every login sets it. Start Amsel from your desktop or a terminal of your own login, not with sudo or su.",
    )
}

/// Where the reports of both sides of each call are kept.
fn records_folder() -> Option<std::path::PathBuf> {
    sandbox::state_dir().map(|folder| folder.join("reports"))
}

/// Opens the way to the report of this call, or says why there will be none.
fn open_report() -> Option<std::os::unix::net::UnixListener> {
    match report::prepare() {
        Ok(listener) => Some(listener),
        Err(None) => {
            note(&gettext("This call will have no report: XDG_RUNTIME_DIR is not set."));
            note(&no_folder());
            None
        }
        Err(Some(error)) => {
            note(&fill(gettext("This call will have no report: {}"), &[&error.to_string()]));
            None
        }
    }
}

/// Writes the report of the running call.
fn print_report() -> ExitCode {
    if report::folder().is_none() {
        complain(&gettext("The running call cannot be found: XDG_RUNTIME_DIR is not set."), &no_folder());
        return ExitCode::FAILURE;
    }
    let Some(report) = report::fetch() else {
        complain(
            &gettext("No call is running."),
            &gettext(
                "The last minutes of a call are kept only while Amsel runs. Ask for the report before you close it.",
            ),
        );
        return ExitCode::FAILURE;
    };
    out(report.trim_end());
    note(&gettext(
        "The report holds no link, key, check code, address, name, picture or sound. This command sent nothing.",
    ));
    ExitCode::SUCCESS
}

/// Starts GStreamer and says what is missing.
fn gstreamer_ready() -> Result<(), ExitCode> {
    if let Err(e) = gstreamer::init() {
        let said = e.to_string();
        tracing::error!(target: "amsel::app", error = said.as_str(), "gstreamer.failed");
        complain(&e.to_string(), "");
        return Err(ExitCode::FAILURE);
    }
    if let Some((name, package)) = media::missing() {
        tracing::error!(target: "amsel::app", error = name, "gstreamer.missing");
        complain(
            &fill(gettext("GStreamer cannot find “{}”."), &[name]),
            &fill(gettext("Check that the package {} is installed."), &[package]),
        );
        return Err(ExitCode::FAILURE);
    }
    Ok(())
}

fn source(camera: Option<&str>) -> Source {
    match camera {
        None | Some(TEST) => Source::Test,
        Some(device) => Source::Camera(device.into()),
    }
}

/// A call for tests and scripts: the guest is taken at once, nothing is shown or played.
fn without_window(options: &Options, signal: &AtomicUsize, log: &debuglog::Log) -> ExitCode {
    let camera = options.camera.as_deref().filter(|c| *c != TEST);
    let listener = open_report();
    if options.exchange {
        // There is no window which could say it.
        note(&gettext("Both sides exchange technical reports of this call; --no-reports turns that off."));
    }
    if let Some(found) = options.firewall.filter(|found| !found.assumed) {
        note(&firewall::warning(found));
    }
    // Before GStreamer starts a thread, which would keep the rights it was born with.
    let restricted = sandbox::files(&sandbox::Needs {
        settings: None,
        cameras: camera.map(PathBuf::from).into_iter().collect(),
        translations: locale_dir(),
        window: false,
        log: log.folder(),
        records: records_folder().filter(|_| options.exchange),
    });
    report::serve(listener, options.timeline.clone());
    log.write_from_now_on();
    if let Err(status) = gstreamer_ready() {
        return status;
    }
    let settings = options.settings(source(options.camera.as_deref()), false);
    let desktop = Desktop { software: options.software, restricted, ..Default::default() };
    let mut printer = options.printer();
    let outcome = mailbox().and_then(|mail| platform::run(&settings, desktop, mail, signal, &mut printer));
    match outcome {
        Ok(outcome) => {
            printer.ended(&outcome);
            status(signal)
        }
        Err(e) => {
            printer.failed(&e);
            ExitCode::FAILURE
        }
    }
}

impl Options {
    fn settings(&self, source: Source, ask: bool) -> call::Settings {
        call::Settings {
            join: None,
            page: self.page.clone(),
            addresses: self.addresses.clone(),
            port: self.port,
            scout: RefCell::new(self.scout.take()),
            meet: RefCell::new(self.meet.take()),
            size: self.size,
            source,
            contacts: RefCell::new(self.contacts.take()),
            ask,
            remove_noise: true,
            timeline: self.timeline.clone(),
            records: records_folder(),
            exchange: self.exchange,
            version: env!("CARGO_PKG_VERSION").into(),
        }
    }

    fn printer(&self) -> Printer {
        Printer {
            json: self.json,
            stats: self.stats,
            bell: self.bell.take(),
            heard: None,
            theirs: Devices::default(),
            shape: None,
        }
    }
}

fn main() -> ExitCode {
    translations();
    no_core_dump();
    // The processes which send for the program (post.rs) and speak for its window (a11y.rs); for
    // people these are no commands.
    let mut words = std::env::args_os().skip(1);
    let word = words.next().filter(|_| words.next().is_none() && !std::io::stdin().is_terminal());
    match word.as_ref().and_then(|word| word.to_str()) {
        Some(post::COMMAND) => return post::run(),
        Some(meeting::COMMAND) => return meeting::run(),
        Some(a11y::COMMAND) => return a11y::bridge(),
        _ => {}
    }
    let mut options = match arguments(std::env::args_os().skip(1)) {
        Ok(Task::Call(options)) => *options,
        Ok(Task::Report) => return print_report(),
        Ok(Task::Records(records)) => return recordcmd::run(&records),
        Ok(Task::Help) => {
            help();
            return ExitCode::SUCCESS;
        }
        Ok(Task::Log(options)) => return logcmd::run(options),
        Ok(Task::Contact(action)) => return contactcmd::run(action),
        Ok(Task::Relay(action)) => return relaycmd::run(action),
        Ok(Task::Firewall(action)) => return firewall::run(action),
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
    // Before the default takes its place, for the window of the contacts.
    options.named_page = options.page.clone();
    // What was chosen once, or what this version does by itself; --no-reports is for one call.
    options.exchange &= page::reports(|name| std::env::var_os(name))
        .unwrap_or_else(|| records::default_on(env!("CARGO_PKG_VERSION")));
    // The phone of a contact opens the page it was added with.
    if options.contact.is_none() {
        if options.window {
            options.page_file = page::changeable(&options.page, |name| std::env::var_os(name));
        }
        match page::choose(&options.page, |name| std::env::var_os(name)) {
            Ok(page) => options.page = page,
            Err(wrong) => {
                let (what, help) = page_refused(&wrong);
                complain(&what, &help);
                return ExitCode::from(2);
            }
        }
    }

    let signal = Arc::new(AtomicUsize::new(0));
    for sig in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        let _ = signal_hook::flag::register_usize(sig, signal.clone(), sig as usize);
    }
    // Before the program gives up the right to use TCP and to start others.
    let (mut plan, said) = relaycmd::plan(&relaycmd::Servers::load(), &relaycmd::Desktop);
    said.iter().for_each(|text| note(text));
    options.told = said;
    plan.relays.splice(0..0, options.relay.clone());
    // Whoever names addresses has opened the port.
    plan.router = options.addresses.is_empty();
    if !plan.router {
        plan.public.clear();
    }
    if let Some(name) = &options.contact {
        match contactcmd::Bell::new(name) {
            Ok(bell) => {
                if options.page.is_empty() {
                    options.page = bell.page().into();
                }
                options.bell.replace(Some(bell));
            }
            Err((what, help)) => {
                complain(&what, &help);
                return ExitCode::FAILURE;
            }
        }
    }
    let known = contactcmd::known();
    known.said.iter().for_each(|text| note(text));
    options.contacts.replace(known.standing);
    if options.port == 0 {
        options.port = known.port;
    }
    // The meeting place is made of public servers as well. Without it the other ways go on.
    if !plan.public.is_empty() {
        options.meet.replace(meeting::start().ok());
    }
    options.scout.replace(Some(Scout::start(plan)));
    let log = start_log(&options);
    options.firewall = firewall::in_the_way(options.port);
    let code = if options.window {
        window::run(options, signal.clone(), &log)
    } else {
        without_window(&options, &signal, &log)
    };
    log.close(signal.load(Relaxed));
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Task, String> {
        arguments(args.iter().map(|a| a.into()))
    }

    #[test]
    fn of_the_troubles_which_stop_a_call_only_a_refused_guest_is_told() {
        let mut told_ones = Vec::new();
        for rule in amsel_core::trouble::rules().iter().filter(|rule| rule.level == Level::Stop) {
            assert_eq!(told(rule, Step::Over { helped: None, told: true }), None, "{}", rule.id);
            if let Some(words) = told(rule, Step::Advise) {
                assert!(!words.contains("Ask for a new link"), "the host makes the link: {words}");
                told_ones.push(rule.id.as_str());
            }
        }
        assert_eq!(told_ones, ["keys-refused"]);
        let hint = amsel_core::trouble::rule("loss").unwrap();
        assert!(told(hint, Step::Advise).is_some(), "advice in a call is told as before");
    }

    #[test]
    fn options_are_understood() {
        // As the window for contacts calls, also with a name which looks like an option.
        let Ok(Task::Call(o)) = parse(&["call", "--", "-Anna"]) else { panic!("a contact can be called") };
        assert_eq!(o.contact.as_deref(), Some("-Anna"));
        let Ok(Task::Call(o)) = parse(&[
            "call",
            "--page=http://localhost:8080/",
            "-a",
            "192.0.2.1",
            "--address=2001:db8::1",
            "--port=40000",
            "--relay=relay.example.org:3478",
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
        assert_eq!(o.relay.as_deref(), Some("relay.example.org:3478"));
        assert!(o.window);
        assert!(matches!(source(Some("test")), Source::Test));
        assert!(matches!(parse(&[]), Ok(Task::Nothing)));
        assert!(matches!(parse(&["call", "-h"]), Ok(Task::Help)));
        assert!(matches!(parse(&["report"]), Ok(Task::Report)));
        assert!(parse(&["report", "--json"]).unwrap_err().contains("“--json”"));
    }

    #[test]
    fn wrong_options_are_refused() {
        let page = "--page=https://example.org/";
        let Ok(Task::Call(o)) = parse(&["call"]) else { panic!("a call needs no option") };
        assert!(o.page.is_empty(), "the page is chosen afterwards, see page.rs");
        for args in [
            &["call", page, "--size=600"][..],
            &["call", "--page=ftp://x"],
            &["call", "--page=https://example.org/#a"],
            &["call", page, "--port=80"],
            &["call", page, "--address=nowhere"],
            &["call", page, "--address=0.0.0.0"],
            &["call", page, "--relay="],
            &["call", page, "--relay=https://relay.example.org/"],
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
            &["call", "--relay", LINK],
        ] {
            let message = parse(args).unwrap_err();
            assert!(!message.contains("SECRETSECRET"), "{args:?}: {message}");
        }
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
}
