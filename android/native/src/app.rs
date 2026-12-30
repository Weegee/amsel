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
use amsel_core::call::{self, Command, Commands, Event, Front, Mail, Message, Outcome, Settings};
use amsel_core::link::{Invite, Link, PAGE, Refusal, Unreadable, VERSION, page_ok};
use amsel_core::media::{Audio, Deliver, Hear, Platform, Source, Voice};
use amsel_core::net::mailbox;
use amsel_core::servers::{self, Kind, Server, cloudflare};
use amsel_core::trouble::Step;
use amsel_core::turn::Access;
use amsel_core::ways::{self, Check, Plan, Reach, Scout};
use anyhow::{Context, Result, ensure};
use jni::JNIEnv;
use jni::objects::{JObject, JString};
use jni::sys::{jboolean, jint, jstring};
use ndk::native_window::NativeWindow;

use crate::codec::held;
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

/// Troubles the app has a sentence for.
const ADVICE: [&str; 5] = ["vpn-closed", "vpn-unheard", "nobody-heard", "link-outdated", "network-changed"];

/// What the ways from outside came to, without any address: whether a server of the person helps
/// (“silent” and “lost” if one does not, with another way left or without), what the router did,
/// who has seen the address of this device, and whether the TURN server is spoken to over DTLS.
fn told(reach: &Reach, without: bool) -> String {
    let silent = without || reach.relay == Some(false) || reach.turn == Some(false);
    let own = match (silent, reach.outside()) {
        (true, true) => "silent",
        (true, false) => "lost",
        _ => "",
    };
    let seen = match (reach.own, reach.public) {
        (false, false) => "guest",
        (true, false) => "own",
        (false, true) => "public",
        (true, true) => "both",
    };
    let covered = reach.covered.map_or("", |c| if c { "dtls" } else { "bare" });
    format!("{own}\t{}\t{seen}\t{covered}", reach.router.unwrap_or(""))
}

impl Front for Teller {
    fn event(&mut self, event: Event<'_>) {
        let text = match event {
            Event::Link { url, reach, .. } => format!("link\t{url}\t{}", told(&reach, self.without)),
            // Only these: the app has no place for the other troubles and for reports yet.
            Event::Trouble { rule, step } if ADVICE.contains(&rule.id.as_str()) => match step {
                Step::Advise => format!("advice\t{}", rule.id),
                Step::Over { told: true, .. } => "advice\t".into(),
                _ => return,
            },
            Event::Refused(_) | Event::Trouble { .. } | Event::GuestReport => return,
            Event::Connected { code, first, .. } => format!("connected\t{code}\t{first}"),
            Event::Ready => "ready".into(),
            Event::Ringing { .. } => "ringing".into(),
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
    /// How a guest from outside may get in, see `plan`.
    ways: String,
}

/// One server as the app hands it over: kind, name and what is secret, separated by tabs. For
/// Cloudflare that is what it answered: the status, a space and the text.
fn server(line: &str) -> Option<(Server, Result<Option<Access>, Check>)> {
    let mut parts = line.splitn(3, '\t');
    let (kind, name, secret) = (Kind::parse(parts.next()?)?, parts.next()?, parts.next().unwrap_or(""));
    let server = Server::new(kind, name)?;
    let access = match kind {
        Kind::Relay | Kind::Stun => Ok(None),
        _ if secret.is_empty() => Err(Check::Refused),
        Kind::Turn => Ok(Some(servers::turn(name, secret))),
        Kind::Cloudflare => {
            let (status, body) = secret.split_once(' ').unwrap_or((secret, ""));
            cloudflare::access(status.parse().unwrap_or(0), body).map(Some)
        }
    };
    Some((server, access))
}

/// Who may help, a line each: “router” with an address and the number of its network interface,
/// “public”, or a server of the person. Also whether one of these can give no access now.
fn plan(ways: &str) -> (Plan, bool) {
    let (mut plan, mut without) = (Plan::default(), false);
    for line in ways.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        match parts[..] {
            ["public"] => plan.public = ways::PUBLIC.iter().map(|name| name.to_string()).collect(),
            ["router", ip, interface] => {
                if let (Ok(ip), Ok(interface)) = (ip.parse(), interface.parse()) {
                    plan.router = true;
                    plan.gateways.push(ways::router_at(ip, interface));
                }
            }
            _ => match server(line) {
                Some((server, Ok(access))) => server.join(&mut plan, access),
                Some((_, Err(_))) => without = true,
                None => {}
            },
        }
    }
    (plan, without)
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
    let scout = join.is_none().then(|| Scout::start(plan));
    let settings = Settings {
        page: wish.page.clone(),
        addresses: Vec::new(),
        port: wish.port,
        size: SIZE,
        source,
        join,
        ask: true,
        remove_noise: true,
        scout: RefCell::new(scout),
        contacts: Default::default(),
        timeline: Default::default(),
    };
    let mut phone = Phone {
        windows: windows().context("no surface")?,
        devices: Devices::new(wish.test),
        teller: teller.clone(),
    };
    let mail = (current.commands.clone(), mail);
    let result = call::run(&settings, &mut phone, mail, &AtomicUsize::new(0), &mut Teller { to: teller, without });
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

/// The first public server which may be asked, for the person to read.
#[unsafe(no_mangle)]
pub extern "system" fn Java_de_wg_amsel_Core_publicServer(env: JNIEnv, _: JObject) -> jstring {
    let name = ways::PUBLIC[0].rsplit_once(':').map_or(ways::PUBLIC[0], |(name, _)| name);
    env.new_string(name).map_or(std::ptr::null_mut(), JString::into_raw)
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
) -> jstring {
    let wish = Wish {
        link: text(&mut env, &link),
        page: text(&mut env, &page),
        camera: text(&mut env, &camera),
        test: test != 0,
        port: u16::try_from(port).unwrap_or(0),
        ways: text(&mut env, &ways),
    };
    let last = run(&wish).unwrap_or_else(|e| {
        // The cause is for the tests alone: it may name an address, so the app neither shows nor logs it.
        format!("failed\t{}\t{}", failure(&e), format!("{e:#}").replace(['\t', '\n'], " "))
    });
    env.new_string(last).map_or(std::ptr::null_mut(), JString::into_raw)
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
        ("microphone", on) => Command::Microphone(on == "on"),
        ("camera", on) => Command::Camera(on == "on"),
        ("choose-camera", id) => Command::ChooseCamera(id.into()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ways_of_the_app_become_a_plan() {
        let cloud = r#"cloudflare	0a1b	201 {"iceServers":[{"urls":["turn:turn.example.org:3478?transport=udp"],"username":"a","credential":"b"}]}"#;
        let text = format!("public\nrouter\tfe80::1\t3\nturn\t192.0.2.7\tnorth\nstun\t192.0.2.8\t\n{cloud}\nodd");
        let (told, without) = plan(&text);
        assert!(told.router && !without && told.relays.is_empty());
        assert_eq!((told.gateways[0].to_string().as_str(), told.public.len()), ("[fe80::1%3]:5351", 2));
        assert_eq!((told.turn[1].server.as_str(), told.stun[0].as_str()), ("turn.example.org:3478", "192.0.2.8"));
        assert!(!told.turn[0].password.contains("north"));
        // A key the keystore does not give out, and one Cloudflare refuses.
        let (told, without) = plan("turn\t192.0.2.7\t\ncloudflare\t0a1b\t401 ");
        assert!(without && told.turn.is_empty() && !told.router && told.public.is_empty());
    }

    #[test]
    fn a_server_which_does_not_help_is_told() {
        let reach = |turn| Reach { turn: Some(turn), own: true, covered: turn.then_some(true), ..Default::default() };
        assert_eq!(told(&reach(true), false), "\t\town\tdtls");
        assert_eq!(told(&reach(false), false), "lost\t\town\t");
        assert_eq!(told(&Reach { router: Some("pcp"), ..reach(false) }, false), "silent\tpcp\town\t");
    }
}
