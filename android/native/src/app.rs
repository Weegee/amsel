// SPDX-License-Identifier: GPL-3.0-or-later
//! The functions of `de.wg.amsel.Core`, and one call as the app sees it.
//!
//! An event is a word and its values, separated by tabs. A link is only in the event `link`, which
//! the app shows and shares and never logs.

use std::cell::RefCell;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver as Inlet, Sender as Outlet, channel};
use std::sync::{Arc, Mutex, OnceLock};

use amsel_core::Trouble;
use amsel_core::call::{self, Cause, Command, Commands, Event, Front, Mail, Message, Outcome, Settings};
use amsel_core::link::{Invite, Link, PAGE, Refusal, Unreadable, VERSION, page_ok};
use amsel_core::media::{Audio, Deliver, Hear, Platform, Source, Voice};
use amsel_core::meet::Line;
use amsel_core::net::mailbox;
use amsel_core::servers::{Kind, Server, cloudflare};
use amsel_core::trouble::{Step, Timeline};
use amsel_core::ways::{self, Check, Scout};
use anyhow::{Context, Result, ensure};
use jni::JNIEnv;
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jstring};
use ndk::native_window::NativeWindow;

use crate::codec::held;
use crate::contacts;
use crate::outside::{plan, server, told};
use crate::receiving::{Receiver, Screen};
use crate::sending::{Own, Sender};
use crate::sound::Devices;

/// The shorter side of the pictures sent when the network has room.
const SIZE: i32 = 720;

/// The surfaces of the app. They outlive a call, and may be there before it.
struct Windows {
    screen: Arc<Screen>,
    own: Arc<Own>,
}

fn windows() -> Option<&'static Windows> {
    static WINDOWS: OnceLock<Option<Windows>> = OnceLock::new();
    let make = || Some(Windows { screen: Arc::new(Screen::new().ok()?), own: Arc::default() });
    WINDOWS.get_or_init(make).as_ref()
}

/// The call the app has prepared.
struct Current {
    commands: Commands,
    /// Until the call takes it.
    mail: Mutex<Option<Mail>>,
    teller: Mutex<Option<Outlet<String>>>,
    events: Mutex<Inlet<String>>,
    /// The last minutes of the call, for a report. It stays until the next call is prepared.
    timeline: Arc<Mutex<Timeline>>,
}

static CURRENT: Mutex<Option<Arc<Current>>> = Mutex::new(None);

fn current() -> Option<Arc<Current>> {
    held(&CURRENT).clone()
}

struct Phone {
    windows: &'static Windows,
    devices: Devices,
    teller: Outlet<String>,
}

impl Platform for Phone {
    type Sender = Sender;
    type Receiver = Receiver;

    fn receiver(&mut self, hear: Option<Hear>) -> Result<Receiver> {
        let teller = Mutex::new(self.teller.clone());
        let sized = Arc::new(move |width: i32, height: i32| {
            let _ = held(&teller).send(format!("size\t{width}\t{height}"));
        });
        Receiver::new(self.windows.screen.clone(), hear, sized)
    }

    fn sender(&mut self, source: &Source, _: Voice, height: i32, deliver: Deliver) -> Result<Sender> {
        Sender::new(source, height, self.windows.own.clone(), deliver)
    }

    fn audio(&self) -> Option<&dyn Audio> {
        Some(&self.devices)
    }

    /// An app has only the rights the person gave it, and may open its camera again at any time.
    fn restrict(&mut self) -> &'static str {
        "android"
    }
}

struct Teller {
    to: Outlet<String>,
    /// A server of the person gives no access now, so nobody asks it.
    without: bool,
}

impl Front for Teller {
    fn event(&mut self, event: Event<'_>) {
        // Ahead of `stats` and on its own, so that the places of the values there stay.
        if let Event::Stats(s) = &event {
            let loss = s.quality.loss_out.map_or(-1.0, |v| v * 100.0);
            let _ = self.to.send(format!("health\t{loss}\t{}", s.cause != Cause::None));
        }
        let text = match event {
            Event::Link { url, reach, .. } => format!("link\t{url}\t{}", told(&reach, self.without)),
            Event::Trouble { rule, step } => {
                let (name, attempt) = step.words();
                let told = matches!(step, Step::Over { told: true, .. });
                format!("trouble\t{}\t{name}\t{}\t{told}", rule.id, attempt.unwrap_or(""))
            }
            Event::GuestReport => "report".into(),
            Event::Theirs(devices) => format!("theirs\t{}\t{}", devices.microphone, devices.camera),
            Event::ReportArrived => "report-sent".into(),
            Event::ReportMissed => "report-unsent".into(),
            Event::Refused(_) => return,
            Event::Connected { code, first, reach, .. } => {
                format!("connected\t{code}\t{first}\t{}", reach.seen_by())
            }
            Event::Ready => "ready".into(),
            Event::Ringing { caller } => format!("ringing\t{}", caller.unwrap_or("")),
            Event::Accepted => "accepted".into(),
            Event::FirstFrame { .. } => "picture".into(),
            Event::Interrupted => "interrupted".into(),
            Event::Resumed => "resumed".into(),
            Event::CameraFailed(_) => "camera-failed".into(),
            Event::Expired => "expired".into(),
            Event::Stats(s) => format!(
                "stats\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                s.height_in,
                s.fps_in,
                s.kbit_in,
                s.height_out,
                s.fps_out,
                s.kbit_out,
                s.quality.rtt_ms.map_or(-1, |v| v as i64),
                s.quality.loss_in.map_or(-1.0, |v| v * 100.0),
                s.quality.path.unwrap_or(""),
                s.quality.opened,
                s.quality.refused,
                s.quality.transport.map_or("", |t| t.version),
                s.quality.transport.map_or("", |t| t.group),
                s.quality.transport.map_or("", |t| t.cipher),
                s.quality.why.map_or(String::new(), |(kind, step)| format!("{kind:?}: {step}")),
            ),
        };
        let _ = self.to.send(text);
    }
}

fn ended(outcome: &Outcome) -> String {
    match &outcome.summary {
        None => format!("ended\t{}", if outcome.end.is_some() { "guest" } else { "hangup" }),
        Some(s) => format!(
            "ended\t{}\t{:.1}\t{}\t{}\t{}\t{}\t{}\t{}",
            s.reason, s.seconds, s.sent, s.decoded, s.width, s.height, s.audio_ms, s.audio_peak
        ),
    }
}

/// Why it failed, as one word the app has a sentence for.
fn failure(error: &anyhow::Error) -> &'static str {
    match error.downcast_ref::<Trouble>() {
        Some(Trouble::NoAddress) => "network",
        Some(Trouble::PortInUse | Trouble::Port) => "port",
        Some(Trouble::Camera(_)) => "camera",
        Some(Trouble::Expired) => "expired",
        Some(Trouble::LeftEarly) => "left",
        Some(Trouble::NoAnswer) => "no-answer",
        Some(Trouble::NoAnswerVpn) => "no-answer-vpn",
        Some(Trouble::Unconfirmed) => "unconfirmed",
        Some(Trouble::Decoder(_)) => "decoder",
        None => "other",
    }
}

/// What the app asks for: the texts are empty where there is nothing to say.
struct Wish {
    link: String,
    page: String,
    camera: String,
    /// Test tone, and without a camera the test picture, on this port.
    test: bool,
    port: u16,
    /// How a guest from outside may get in, see `outside::plan`.
    ways: String,
    /// One line per contact: name, tab, what `contact::Saved::text` gave.
    contacts: String,
    /// Where the reports of both sides are kept, and whether they are exchanged.
    records: String,
    exchange: bool,
    /// The version of the app, which its reports name; the native crate has none.
    version: String,
}

fn run(wish: &Wish) -> Result<String> {
    let current = current().context("no call was prepared")?;
    let mail = held(&current.mail).take().context("this call has begun already")?;
    let teller = held(&current.teller).take().context("this call has begun already")?;
    let join = match wish.link.as_str() {
        "" => None,
        link => Some(Link::read(link).map_err(|_| anyhow::anyhow!("not a link"))?),
    };
    let source = match wish.camera.as_str() {
        "" if wish.test => Source::Test,
        "" => Source::Black,
        id => Source::Camera(id.into()),
    };
    // A guest needs only the servers its link names.
    let (plan, without) = plan(&wish.ways);
    let meet = if plan.public.is_empty() { None } else { Line::threads().ok() };
    let scout = join.is_none().then(|| Scout::start(plan));
    let (callers, port, blocked) = contacts::waiting(&wish.contacts, wish.port);
    if blocked {
        let _ = teller.send("contacts-blocked".into());
    }
    let settings = Settings {
        page: wish.page.clone(),
        addresses: Vec::new(),
        port,
        size: SIZE,
        source,
        join,
        ask: true,
        remove_noise: true,
        scout: RefCell::new(scout),
        meet: RefCell::new(meet),
        contacts: RefCell::new(callers),
        timeline: current.timeline.clone(),
        records: (!wish.records.is_empty()).then(|| wish.records.clone().into()),
        exchange: wish.exchange,
        version: wish.version.clone(),
    };
    let mut phone = Phone {
        windows: windows().context("no surface")?,
        devices: Devices::new(wish.test),
        teller: teller.clone(),
    };
    let mail = (current.commands.clone(), mail);
    let result =
        call::run(&settings, &mut phone, mail, &AtomicUsize::new(0), &mut Teller { to: teller, without });
    result.map(|outcome| ended(&outcome))
}

fn text(env: &mut JNIEnv, string: &JString) -> String {
    env.get_string(string).map(Into::into).unwrap_or_default()
}

/// Makes a link as for a call and throws it away: random numbers, key derivation and the check of
/// a first packet run on the processor of this device.
fn self_test_core() -> Result<()> {
    let invite = Invite::new([0; 32])?;
    let address = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let fragment = invite.fragment(&[(address, 4000).into()], None);
    ensure!(Link::read(&fragment).is_ok_and(|link| link.invite.password() == invite.password()), "link");
    ensure!(invite.check(&[0]) == Err(Refusal::Noise), "noise is taken for a guest");
    Ok(())
}

/// The version of the link format, or -1 if the core does not work.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_selfTest(_: JNIEnv, _: JObject) -> jint {
    if self_test_core().is_ok() { VERSION.into() } else { -1 }
}

/// 0 for a link this version can open, 1 for a part of one or none, 2 for one of another version.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_check(mut env: JNIEnv, _: JObject, link: JString) -> jint {
    match Link::read(&text(&mut env, &link)) {
        Ok(_) => 0,
        Err(Unreadable::Incomplete) => 1,
        Err(Unreadable::OtherVersion) => 2,
    }
}

/// The guest page as long as the person names no other one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_defaultPage(env: JNIEnv, _: JObject) -> jstring {
    env.new_string(PAGE).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// Whether this address can be the guest page of a link.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_checkPage(
    mut env: JNIEnv,
    _: JObject,
    page: JString,
) -> jboolean {
    page_ok(&text(&mut env, &page)).into()
}

/// Whether a server of this kind can have this name.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_serverOk(
    mut env: JNIEnv,
    _: JObject,
    kind: JString,
    name: JString,
) -> jboolean {
    let (kind, name) = (text(&mut env, &kind), text(&mut env, &name));
    Kind::parse(&kind).and_then(|kind| Server::new(kind, &name)).is_some().into()
}

/// Asks one server, given as in a line of `plan`, and says in one word what came of it.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_askServer(
    mut env: JNIEnv,
    _: JObject,
    line: JString,
) -> jstring {
    let check = match server(&text(&mut env, &line)) {
        Some((server, Ok(access))) => server.check(access),
        Some((_, Err(why))) => why,
        None => Check::Unknown,
    };
    let word = match check {
        Check::Works => "works",
        Check::Bare => "bare",
        Check::Silent => "silent",
        Check::Refused => "refused",
        Check::Forbidden => "forbidden",
        Check::Unknown => "unknown",
    };
    env.new_string(word).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// Where the app asks Cloudflare for access with this key, and what it sends there: two lines.
/// Null if the key cannot be one.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_cloudflare(
    mut env: JNIEnv,
    _: JObject,
    id: JString,
    token: JString,
) -> jstring {
    let (id, token) = (text(&mut env, &id), text(&mut env, &token));
    if !cloudflare::clean(&id) || !cloudflare::clean(&token) {
        return std::ptr::null_mut();
    }
    let question = format!("{}{}\n{}", cloudflare::HOST, cloudflare::path(&id), cloudflare::body());
    env.new_string(question).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// The public servers which may be asked, for the person to read.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_publicServer(env: JNIEnv, _: JObject) -> jstring {
    env.new_string(ways::public_servers()).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// Prepares a call, so that commands and events of it have a place. False if the system refuses.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_prepare(_: JNIEnv, _: JObject) -> jboolean {
    let Ok((commands, mail)) = mailbox() else { return 0 };
    let (teller, events) = channel();
    *held(&CURRENT) = Some(Arc::new(Current {
        commands,
        mail: Mutex::new(Some(mail)),
        teller: Mutex::new(Some(teller)),
        events: Mutex::new(events),
        timeline: Default::default(),
    }));
    1
}

/// Runs the prepared call on this thread until it is over, and gives the last event.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_run(
    mut env: JNIEnv,
    _: JObject,
    link: JString,
    page: JString,
    camera: JString,
    test: jboolean,
    port: jint,
    ways: JString,
    contacts: JString,
    records: JString,
    exchange: jboolean,
    version: JString,
) -> jstring {
    let wish = Wish {
        link: text(&mut env, &link),
        page: text(&mut env, &page),
        camera: text(&mut env, &camera),
        test: test != 0,
        port: u16::try_from(port).unwrap_or(0),
        ways: text(&mut env, &ways),
        contacts: text(&mut env, &contacts),
        records: text(&mut env, &records),
        exchange: exchange != 0,
        version: text(&mut env, &version),
    };
    let last = run(&wish).unwrap_or_else(|e| {
        // The cause is for the tests alone: it may name an address, so the app neither shows nor logs it.
        format!("failed\t{}\t{}", failure(&e), format!("{e:#}").replace(['\t', '\n'], " "))
    });
    env.new_string(last).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// The report of this call, or of the last one: numbers, flags and words of the list in
/// core/troubles.json, never a link, key, address or name. Null before the first call.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_report(
    mut env: JNIEnv,
    _: JObject,
    version: JString,
) -> jstring {
    let version = text(&mut env, &version);
    let report = current().map(|current| held(&current.timeline).report(&version).to_string());
    report.and_then(|report| env.new_string(report).ok()).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// Waits for the next event of the call; null once there will be none.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_next(env: JNIEnv, _: JObject) -> jstring {
    let event = current().and_then(|current| held(&current.events).recv().ok());
    event.and_then(|event| env.new_string(event).ok()).map_or(std::ptr::null_mut(), JString::into_raw)
}

/// What the person wants: a word, and for the camera its id.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_command(mut env: JNIEnv, _: JObject, command: JString) {
    let said = text(&mut env, &command);
    let command = match said.split_once('\t').unwrap_or((&said, "")) {
        ("accept", _) => Command::Accept,
        ("hang-up", _) => Command::HangUp,
        ("exchange", on) => Command::Exchange(on == "on"),
        ("microphone", on) => Command::Microphone(on == "on"),
        ("camera", on) => Command::Camera(on == "on"),
        ("choose-camera", id) => Command::ChooseCamera(id.into()),
        ("report", text) if !text.is_empty() => Command::Report(text.as_bytes().to_vec()),
        _ => return,
    };
    if let Some(current) = current() {
        current.commands.send(Message::Command(command));
    }
}

/// Shows the picture of the other side, or the own one, on this surface; null takes it away. The
/// old surface is free when this returns.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_show(env: JNIEnv, _: JObject, own: jboolean, surface: JObject) {
    let window = if surface.is_null() {
        None
    } else {
        // SAFETY: both come from the virtual machine for this very call.
        unsafe { NativeWindow::from_surface(env.get_raw().cast(), surface.as_raw().cast()) }
    };
    let Some(windows) = windows() else { return };
    if own != 0 { windows.own.show(window) } else { windows.screen.show(window) }
}

/// How far the screen is turned, in degrees.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_turn(_: JNIEnv, _: JObject, degrees: jint) {
    if let Some(windows) = windows() {
        windows.own.screen.store(degrees, Relaxed);
    }
}
